use std::{
    collections::HashSet,
    fs,
    mem::DropGuard,
    sync::{Arc, Mutex},
    thread,
};

use crate::{
    ArchiveStatus, MainWindow,
    command::Command,
    platform::bing_history::{self, Entry},
    ui_events::UiSink,
};

use super::{Worker, WorkerHandle, WorkerResult};

#[derive(Clone)]
pub(crate) struct HistoryJob {
    worker: Worker,
    state: Arc<Mutex<State>>,
    ui: UiSink,
}

#[derive(Default)]
struct State {
    phase: Phase,
    plan: Vec<Entry>,
    total: i32,
    processed: i32,
    added: i32,
    failed: i32,
    unavailable: i32,
    limited: i32,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Ready,
    Running,
    Stopping,
    Stopped,
    Done,
    Error,
}

impl Phase {
    fn code(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Done => "done",
            Self::Error => "error",
        }
    }
}

impl HistoryJob {
    pub(crate) fn new(worker: Worker, ui: UiSink) -> Self {
        Self {
            worker,
            ui,
            state: Default::default(),
        }
    }

    pub(crate) fn show(&self, app: &MainWindow) {
        let s = self.state.lock().unwrap();
        app.set_archive_status(ArchiveStatus {
            phase: s.phase.code().into(),
            total: s.total,
            processed: s.processed,
            added: s.added,
            failed: s.failed,
            unavailable: s.unavailable,
            limited: s.limited,
        });
    }

    fn notify(&self) {
        if let Some(ui) = self.ui.current() {
            let job = self.clone();
            let _ = ui.upgrade_in_event_loop(move |app| job.show(&app));
        }
    }

    pub(crate) fn cancel(&self) {
        let mut s = self.state.lock().unwrap();
        match s.phase {
            Phase::Running => s.phase = Phase::Stopping,
            Phase::Stopping | Phase::Checking => return,
            _ => *s = State::default(),
        }
        drop(s);
        self.notify();
    }

    pub(crate) fn request(&self, days: u16, download: bool, handle: WorkerHandle) {
        let mut s = self.state.lock().unwrap();
        let plan = if download && s.phase == Phase::Ready {
            s.phase = Phase::Running;
            std::mem::take(&mut s.plan)
        } else if !download
            && !matches!(
                s.phase,
                Phase::Checking | Phase::Ready | Phase::Running | Phase::Stopping
            )
        {
            *s = State {
                phase: Phase::Checking,
                ..Default::default()
            };
            Vec::new()
        } else {
            return;
        };
        drop(s);
        self.notify();
        let job = self.clone();
        let spawn = thread::Builder::new()
            .name("bing-history".into())
            .spawn(move || {
                let result = if download {
                    job.download(plan)
                } else {
                    job.check(days)
                };
                if let Err(error) = result {
                    tracing::warn!(%error, "manual Bing history request failed");
                    job.state.lock().unwrap().phase = Phase::Error;
                }
                if download {
                    let _ = handle.dispatch(Command::LoadSnapshot);
                }
                job.notify();
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "failed to start Bing history worker");
            self.state.lock().unwrap().phase = Phase::Error;
            self.notify();
        }
    }

    fn check(&self, days: u16) -> WorkerResult<()> {
        let inventory = bing_history::inventory(days)?;
        let (plan, limited) = self.worker.inspect_core(|core| {
            let known = core.known_bing_slugs();
            let mut seen = HashSet::new();
            let mut plan: Vec<_> = inventory
                .entries
                .into_iter()
                .filter(|e| !known.contains(e.slug()) && seen.insert(e.slug().to_owned()))
                .collect();
            let limited = plan.len().saturating_sub(core.history_slots());
            plan.truncate(plan.len() - limited);
            Ok((plan, limited))
        })?;
        let mut s = self.state.lock().unwrap();
        s.unavailable = inventory.unavailable as i32;
        s.limited = limited as i32;
        s.total = plan.len() as i32;
        s.phase = if plan.is_empty() {
            Phase::Done
        } else {
            Phase::Ready
        };
        s.plan = plan;
        Ok(())
    }

    fn download(&self, entries: Vec<Entry>) -> WorkerResult<()> {
        let (dir, quality) = self.worker.inspect_core(|core| {
            Ok((
                core.paths().data_dir.join("bing-history"),
                core.config().bing_quality,
            ))
        })?;
        fs::create_dir_all(&dir).map_err(super::WorkerError::operation)?;
        let quality = bing_history::DownloadQuality::from(quality);
        let path = dir.join("incoming.jpg");
        let _cleanup = DropGuard::new(&path, |path| {
            let _ = fs::remove_file(path);
        });
        for entry in entries {
            if self.state.lock().unwrap().phase == Phase::Stopping {
                break;
            }
            let result = (|| -> WorkerResult<bool> {
                if !self.worker.inspect_core(|core| {
                    Ok(core.history_slots() > 0 && !core.known_bing_slugs().contains(entry.slug()))
                })? {
                    return Ok(false);
                }
                entry.download(&path, quality)?;
                if self.state.lock().unwrap().phase == Phase::Stopping {
                    return Ok(false);
                }
                let time = jiff::tz::TimeZone::UTC
                    .to_timestamp(entry.date.at(0, 0, 0, 0))
                    .map_err(super::WorkerError::operation)?;
                self.worker
                    .with_core(|core| Ok(core.import_bing_history(&path, entry.metadata, time)?))
            })();
            // Windows does not replace an existing destination on rename in every environment.
            let _ = fs::remove_file(&path);
            let mut s = self.state.lock().unwrap();
            s.processed += 1;
            match result {
                Ok(added) => s.added += i32::from(added),
                Err(error) => {
                    tracing::warn!(%error, "historical wallpaper was not imported");
                    s.failed += 1;
                }
            }
            drop(s);
            self.notify();
        }
        let mut s = self.state.lock().unwrap();
        s.phase = if s.phase == Phase::Stopping {
            Phase::Stopped
        } else {
            Phase::Done
        };
        Ok(())
    }
}
