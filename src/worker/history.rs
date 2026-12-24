use std::{
    collections::{BTreeMap, HashSet},
    fs,
    mem::DropGuard,
    sync::{Arc, Mutex},
    thread,
};

use crate::{
    ArchivePhase as Phase, ArchiveStatus, MainWindow,
    command::Command,
    core::{Provider, SpotlitCore},
    http::SourceHttp,
    platform::{bing_history, feeds},
    ui_events::UiSink,
};

use super::{Worker, WorkerHandle, WorkerResult};

enum Entry {
    Bing(bing_history::Entry),
    Feed(feeds::Entry),
}

impl Entry {
    fn provider(&self) -> Provider {
        match self {
            Self::Bing(_) => Provider::Bing,
            Self::Feed(item) => item.provider,
        }
    }

    fn date(&self) -> jiff::civil::Date {
        match self {
            Self::Bing(item) => item.date,
            Self::Feed(item) => item.date,
        }
    }

    fn key(&self) -> &str {
        match self {
            Self::Bing(item) => item.slug(),
            Self::Feed(item) => item
                .metadata
                .content_id
                .as_deref()
                .expect("feed entry has a content id"),
        }
    }

    fn missing(&self, core: &SpotlitCore) -> bool {
        core.config().sync_providers.contains(&self.provider())
            && match self {
                Self::Bing(item) => !core.known_bing_slugs().contains(item.slug()),
                Self::Feed(item) => {
                    !core.dismissed(&item.metadata) && core.known_image(&item.metadata).is_none()
                }
            }
    }
}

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

impl State {
    fn cancel(&mut self) {
        match self.phase {
            Phase::Checking | Phase::Running => self.phase = Phase::Stopping,
            Phase::Stopping => {}
            _ => *self = Self::default(),
        }
    }

    fn acknowledge_stop(&mut self) -> bool {
        if self.phase == Phase::Stopping {
            self.phase = Phase::Stopped;
            return true;
        }
        false
    }

    fn finish_check(&mut self, plan: Vec<Entry>, unavailable: usize, limited: usize) {
        if self.acknowledge_stop() {
            return;
        }
        self.unavailable = unavailable as i32;
        self.limited = limited as i32;
        self.total = plan.len() as i32;
        self.phase = if plan.is_empty() {
            Phase::Done
        } else {
            Phase::Ready
        };
        self.plan = plan;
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
            phase: s.phase,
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
        self.state.lock().unwrap().cancel();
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
            .name("wallpaper-history".into())
            .spawn(move || {
                let result = if download {
                    job.download(plan)
                } else {
                    job.check(days)
                };
                if let Err(error) = result {
                    tracing::warn!(%error, "manual wallpaper history request failed");
                    let mut state = job.state.lock().unwrap();
                    state.phase = if state.phase == Phase::Stopping {
                        Phase::Stopped
                    } else {
                        Phase::Error
                    };
                }
                if download {
                    let _ = handle.dispatch(Command::LoadSnapshot);
                }
                job.notify();
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "failed to start wallpaper history worker");
            self.state.lock().unwrap().phase = Phase::Error;
            self.notify();
        }
    }

    fn client(&self, proxy: crate::core::UpdateProxy) -> SourceHttp {
        let state = Arc::clone(&self.state);
        SourceHttp::new(proxy)
            .with_cancel_check(move || state.lock().unwrap().phase == Phase::Stopping)
    }

    fn check(&self, days: u16) -> WorkerResult<()> {
        let config = self.worker.inspect_core(|core| Ok(core.config().clone()))?;
        let quality = config.image_quality.into();
        let mut entries = Vec::new();
        let mut unavailable = 0;
        let mut succeeded = false;
        for provider in config.online_providers() {
            let http = self.client(config.source_proxy(provider));
            let result = match provider {
                Provider::Bing => bing_history::inventory(&http, days).map(|inventory| {
                    unavailable += inventory.unavailable;
                    entries.extend(inventory.entries.into_iter().map(Entry::Bing));
                }),
                _ => feeds::inventory(&http, provider, days, quality).map(|items| {
                    unavailable += usize::from(days).saturating_sub(items.len());
                    entries.extend(items.into_iter().map(Entry::Feed));
                }),
            };
            if self.state.lock().unwrap().acknowledge_stop() {
                return Ok(());
            }
            match result {
                Ok(()) => succeeded = true,
                Err(error) => {
                    tracing::warn!(?provider, %error, "source archive unavailable");
                    unavailable += usize::from(days);
                }
            }
        }
        if !succeeded {
            return Err(super::WorkerError::message(
                "no enabled wallpaper archive was available",
            ));
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.date()));
        let (plan, limited) = self.worker.inspect_core(|core| {
            let mut seen = HashSet::new();
            let mut plan: Vec<_> = entries
                .into_iter()
                .filter(|e| e.missing(core) && seen.insert((e.provider(), e.key().to_owned())))
                .collect();
            let limited = plan.len().saturating_sub(core.history_slots());
            plan.truncate(plan.len() - limited);
            Ok((plan, limited))
        })?;
        self.state
            .lock()
            .unwrap()
            .finish_check(plan, unavailable, limited);
        Ok(())
    }

    fn download(&self, entries: Vec<Entry>) -> WorkerResult<()> {
        let (dir, config) = self.worker.inspect_core(|core| {
            Ok((core.paths().data_dir.join("history"), core.config().clone()))
        })?;
        fs::create_dir_all(&dir).map_err(super::WorkerError::operation)?;
        let quality = bing_history::DownloadQuality::from(config.image_quality);
        let mut clients = BTreeMap::new();
        let path = dir.join("incoming");
        let _cleanup = DropGuard::new(&path, |path| {
            let _ = fs::remove_file(path);
        });
        for entry in entries {
            if self.state.lock().unwrap().phase == Phase::Stopping {
                break;
            }
            let result = (|| -> WorkerResult<bool> {
                if !self
                    .worker
                    .inspect_core(|core| Ok(core.history_slots() > 0 && entry.missing(core)))?
                {
                    return Ok(false);
                }
                let http = clients
                    .entry(entry.provider())
                    .or_insert_with(|| self.client(config.source_proxy(entry.provider())));
                match &entry {
                    Entry::Bing(item) => item.download(http, &path, quality)?,
                    Entry::Feed(item) if !item.download(http, &path, quality)? => {
                        self.state.lock().unwrap().unavailable += 1;
                        return Ok(false);
                    }
                    Entry::Feed(_) => {}
                }
                if self.state.lock().unwrap().phase == Phase::Stopping {
                    return Ok(false);
                }
                let time = jiff::tz::TimeZone::UTC
                    .to_timestamp(entry.date().at(0, 0, 0, 0))
                    .map_err(super::WorkerError::operation)?;
                self.worker.with_core(|core| {
                    if !entry.missing(core) {
                        return Ok(false);
                    }
                    Ok(match entry {
                        Entry::Bing(item) => {
                            core.import_bing_history(&path, item.metadata, time)?
                        }
                        Entry::Feed(item) => {
                            core.import_online(&path, item.provider, item.metadata, time, false)?
                        }
                    })
                })
            })();
            // Windows does not replace an existing destination on rename in every environment.
            let _ = fs::remove_file(&path);
            let mut s = self.state.lock().unwrap();
            if s.phase == Phase::Stopping && !matches!(result, Ok(true)) {
                break;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_discards_a_late_check_and_releases_a_ready_plan() {
        let mut state = State {
            phase: Phase::Checking,
            ..Default::default()
        };
        state.cancel();
        state.cancel();
        assert_eq!(state.phase, Phase::Stopping);
        state.finish_check(Vec::new(), 7, 1);
        assert_eq!(state.phase, Phase::Stopped);
        assert_eq!(state.unavailable, 0);

        state.phase = Phase::Ready;
        state.total = 4;
        state.cancel();
        assert_eq!(state.phase, Phase::Idle);
        assert_eq!(state.total, 0);
    }
}
