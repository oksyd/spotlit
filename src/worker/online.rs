use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    mem::DropGuard,
    sync::{Weak, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use super::{FeedStatus, Worker, WorkerError, WorkerResult};
use crate::{
    command::Command,
    core::{AppConfig, CaptionLanguage, ImageQuality, Provider, UpdateProxy},
    http::SourceHttp,
    platform::{daily_bing, feeds},
};

#[derive(Clone, PartialEq)]
struct Options {
    quality: ImageQuality,
    lookback: u16,
    proxy: UpdateProxy,
    language: CaptionLanguage,
}

impl Options {
    fn for_source(config: &AppConfig, provider: Provider) -> Self {
        Self {
            quality: config.image_quality,
            lookback: match provider {
                Provider::NasaApod | Provider::NasaEarth => config.history_days,
                _ => 1,
            },
            proxy: config.source_proxy(provider),
            language: if provider == Provider::Bing {
                config.caption_language
            } else {
                CaptionLanguage::Original
            },
        }
    }

    fn active(&self, config: &AppConfig, provider: Provider) -> bool {
        config.sync_providers.contains(&provider) && &Self::for_source(config, provider) == self
    }
}

pub(super) struct Refresh {
    pub status: FeedStatus,
    options: Options,
    checked: Instant,
    rejected: BTreeSet<String>,
}

impl Refresh {
    fn due(&self, options: &Options) -> bool {
        let cooldown = if matches!(self.status, FeedStatus::Failed | FeedStatus::TimedOut) {
            60
        } else {
            55 * 60
        };
        options != &self.options || self.checked.elapsed() >= Duration::from_secs(cooldown)
    }
}

pub(super) type Refreshes = BTreeMap<Provider, Refresh>;

impl Worker {
    pub(crate) fn refresh_online(
        &self,
        commands: &Weak<Sender<Command>>,
        enabled_provider: Option<Provider>,
    ) {
        let Ok(config) = self.inspect_core(|core| Ok(core.config().clone())) else {
            return;
        };
        let mut jobs = self.feeds.lock().unwrap();
        jobs.retain(|provider, job| {
            config.sync_providers.contains(provider) || job.status == FeedStatus::Syncing
        });
        let mut changed = false;
        for provider in config.online_providers() {
            let options = Options::for_source(&config, provider);
            let mut rejected = BTreeSet::new();
            if let Some(job) = jobs.get_mut(&provider) {
                if job.status == FeedStatus::Syncing {
                    // A quality change replaces the pending request, never the in-flight file.
                    job.options = options;
                    continue;
                }
                if enabled_provider != Some(provider) && !job.due(&options) {
                    continue;
                }
                if job.options.quality == options.quality && job.options.proxy == options.proxy {
                    rejected = std::mem::take(&mut job.rejected);
                }
            }
            jobs.insert(
                provider,
                Refresh {
                    options: options.clone(),
                    status: FeedStatus::Syncing,
                    checked: Instant::now(),
                    rejected: BTreeSet::new(),
                },
            );
            changed = true;
            let worker = self.clone();
            let notify = commands.clone();
            let result = thread::Builder::new()
                .name(format!("sync-{}", provider.code()))
                .spawn(move || {
                    crate::platform::enter_background_thread_mode();
                    worker.run_refresh(provider, options, rejected);
                    if let Some(sender) = notify.upgrade() {
                        let _ = sender.send(Command::LoadSnapshot);
                    }
                });
            if let Err(error) = result {
                tracing::warn!(%error, ?provider, "failed to start source refresh");
                jobs.get_mut(&provider).unwrap().status = FeedStatus::Failed;
            }
        }
        drop(jobs);
        if changed && let Some(sender) = commands.upgrade() {
            let _ = sender.send(Command::LoadSnapshot);
        }
    }

    fn run_refresh(
        &self,
        provider: Provider,
        mut options: Options,
        mut rejected: BTreeSet<String>,
    ) {
        loop {
            let status = self
                .refresh_provider(provider, &options, &mut rejected)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, ?provider, "wallpaper source refresh failed");
                    match error {
                        WorkerError::NetworkTimeout(_) => FeedStatus::TimedOut,
                        _ => FeedStatus::Failed,
                    }
                });
            let mut jobs = self.feeds.lock().unwrap();
            let job = jobs.get_mut(&provider).expect("active refresh is retained");
            if job.options == options {
                job.status = status;
                job.checked = Instant::now();
                job.rejected = rejected;
                break;
            }
            options = job.options.clone();
            rejected.clear();
        }
    }

    fn refresh_provider(
        &self,
        provider: Provider,
        options: &Options,
        rejected: &mut BTreeSet<String>,
    ) -> WorkerResult<FeedStatus> {
        let active = |current: &AppConfig| options.active(current, provider);
        if !self.inspect_core(|core| Ok(active(core.config())))? {
            return Ok(FeedStatus::Ready);
        }
        let http = SourceHttp::new(options.proxy.clone());
        if provider == Provider::Bing {
            let dir = self.inspect_core(|core| Ok(daily_bing::bing_wallpaper_dir(core.paths())))?;
            let images = daily_bing::refresh_bing_wallpapers(&http, &dir, options.quality)?;
            if images.is_empty() {
                return Ok(FeedStatus::Failed);
            }
            #[cfg(target_os = "linux")]
            let captions = if self.inspect_core(|core| Ok(active(core.config())))? {
                daily_bing::localized_captions(&http, &dir, options.language).unwrap_or_else(
                    |error| {
                        tracing::warn!(%error, "localized Bing captions unavailable");
                        Default::default()
                    },
                )
            } else {
                Default::default()
            };
            return self.with_core(|core| {
                if active(core.config()) {
                    self.import_desktop_spotlight_creatives(core, provider, &images);
                    #[cfg(target_os = "linux")]
                    if core.config().caption_language == options.language {
                        core.refresh_lock_screen_captions(&captions)?;
                    }
                }
                Ok(FeedStatus::Ready)
            });
        }
        let quality = options.quality.into();
        self.select_daily(
            provider,
            options,
            rejected,
            feeds::inventory_pages(&http, provider, options.lookback, quality),
            |entry, path| entry.download(&http, path, quality),
        )
    }

    fn select_daily(
        &self,
        provider: Provider,
        options: &Options,
        rejected: &mut BTreeSet<String>,
        mut pages: impl Iterator<Item = crate::core::Result<Vec<feeds::Entry>>>,
        mut download: impl FnMut(&feeds::Entry, &std::path::Path) -> crate::core::Result<bool>,
    ) -> WorkerResult<FeedStatus> {
        enum Candidate {
            Stop,
            Skip,
            Download,
        }

        let path = self.inspect_core(|core| {
            Ok(core
                .paths()
                .data_dir
                .join(format!("{}.incoming", provider.code())))
        })?;
        let _cleanup = DropGuard::new(&path, |file| {
            let _ = fs::remove_file(file);
        });
        // Carry only rejected URLs encountered again within this lookback window.
        let previous = std::mem::take(rejected);
        let mut seen = BTreeSet::new();
        while self.inspect_core(|core| Ok(options.active(core.config(), provider)))? {
            let Some(page) = pages.next() else {
                return self.with_core(|core| {
                    if options.active(core.config(), provider) {
                        core.clear_daily_wallpaper(provider)?;
                    }
                    Ok(FeedStatus::NoMatch)
                });
            };
            for entry in page? {
                if !seen.insert(entry.image_key().to_owned()) {
                    continue;
                }
                let action = self.with_core(|core| {
                    if !options.active(core.config(), provider) {
                        return Ok(Candidate::Stop);
                    }
                    if core.dismissed(&entry.metadata) {
                        return Ok(Candidate::Skip);
                    }
                    if let Some(id) = core.known_image(&entry.metadata) {
                        core.set_daily_wallpaper(provider, id)?;
                        return Ok(Candidate::Stop);
                    }
                    Ok(Candidate::Download)
                })?;
                match action {
                    Candidate::Stop => return Ok(FeedStatus::Ready),
                    Candidate::Skip => continue,
                    Candidate::Download => {}
                }
                if previous.contains(entry.image_key()) || !download(&entry, &path)? {
                    rejected.insert(entry.image_key().to_owned());
                    continue;
                }
                let date = jiff::tz::TimeZone::UTC
                    .to_timestamp(entry.date.at(0, 0, 0, 0))
                    .map_err(WorkerError::operation)?;
                let selected = self.with_core(|core| {
                    if !options.active(core.config(), provider) {
                        return Ok(true);
                    }
                    let added =
                        core.import_online(&path, provider, entry.metadata.clone(), date, true)?;
                    Ok(added || core.known_image(&entry.metadata).is_some())
                })?;
                if selected {
                    return Ok(FeedStatus::Ready);
                }
            }
        }
        Ok(FeedStatus::Ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::{ChangeMode, SpotlitError},
        worker_tests::{WorkerFixture, test_worker},
    };
    use jiff::civil::Date;

    fn fixture(provider: Provider) -> (WorkerFixture, Options) {
        let fixture = test_worker("daily-fallback").unwrap();
        let options = fixture
            .worker
            .with_core(|core| {
                let mut config = core.config().clone();
                config.sync_providers.insert(provider);
                config.change_mode = ChangeMode::Daily;
                config.daily_provider = provider;
                config.history_days = 30;
                core.update_config(config)?;
                Ok(Options::for_source(core.config(), provider))
            })
            .unwrap();
        (fixture, options)
    }

    fn entry(provider: Provider, day: i8) -> feeds::Entry {
        feeds::Entry::sample(provider, Date::constant(2026, 12, day))
    }

    #[test]
    fn only_nasa_uses_the_configured_lookback_for_automatic_sync() {
        for history_days in [7, 30, 100] {
            let config = AppConfig {
                history_days,
                ..Default::default()
            };
            for provider in [Provider::NasaApod, Provider::NasaEarth] {
                assert_eq!(
                    Options::for_source(&config, provider).lookback,
                    history_days
                );
            }
            assert_eq!(Options::for_source(&config, Provider::Commons).lookback, 1);
        }
    }

    #[test]
    fn daily_search_stops_on_first_match_skips_duplicates_and_reuses_the_cache() {
        let provider = Provider::NasaApod;
        let (fixture, options) = fixture(provider);
        let worker = &fixture.worker;
        let pages = || {
            [
                Ok(vec![entry(provider, 24), entry(provider, 24)]),
                Ok(vec![entry(provider, 23), entry(provider, 22)]),
            ]
            .into_iter()
            .chain(std::iter::once_with(|| panic!("unnecessary older page")))
        };
        let mut attempts = Vec::new();
        let mut rejected = BTreeSet::new();
        let result = worker
            .select_daily(provider, &options, &mut rejected, pages(), |item, path| {
                attempts.push(item.date.day());
                if item.date.day() == 24 {
                    return Ok(false);
                }
                let mut image = image::GrayImage::new(1920, 1080);
                fastrand::Rng::with_seed(1).fill(&mut image.as_mut()[..100_000]);
                image
                    .save_with_format(path, image::ImageFormat::Png)
                    .unwrap();
                Ok(true)
            })
            .unwrap();
        assert_eq!(result, FeedStatus::Ready);
        assert_eq!(attempts, [24, 23]);
        assert_eq!(
            worker
                .select_daily(provider, &options, &mut rejected, pages(), |_, _| panic!(
                    "already checked or cached"
                ))
                .unwrap(),
            FeedStatus::Ready
        );
        let selected = worker
            .inspect_core(|core| {
                assert_eq!(core.list_wallpapers().len(), 1);
                assert!(core.last_applied().is_none());
                Ok(core.daily_wallpaper().unwrap().id)
            })
            .unwrap();

        let timeout = worker.select_daily(
            provider,
            &options,
            &mut rejected,
            std::iter::once(Ok(vec![entry(provider, 25)])),
            |_, _| Err(SpotlitError::NetworkTimeout("timeout".into())),
        );
        assert!(matches!(timeout, Err(WorkerError::NetworkTimeout(_))));
        worker
            .with_core(|core| {
                assert_eq!(core.daily_wallpaper().unwrap().id, selected);
                core.remove_wallpaper(&selected)?;
                Ok(())
            })
            .unwrap();

        let mut checked = Vec::new();
        let status = worker
            .select_daily(
                provider,
                &options,
                &mut rejected,
                std::iter::once(Ok(vec![entry(provider, 23), entry(provider, 22)])),
                |item, _| {
                    checked.push(item.date.day());
                    Ok(false)
                },
            )
            .unwrap();
        assert_eq!(checked, [22], "never re-download a cleared image");
        assert_eq!(status, FeedStatus::NoMatch);
    }

    #[test]
    fn changing_the_lookback_stops_an_in_flight_search() {
        let provider = Provider::NasaEarth;
        let (fixture, options) = fixture(provider);
        let worker = &fixture.worker;
        let pages = std::iter::once(Ok(vec![entry(provider, 18), entry(provider, 17)]))
            .chain(std::iter::once_with(|| panic!("stale search continued")));
        worker
            .select_daily(
                provider,
                &options,
                &mut BTreeSet::new(),
                pages,
                |entry, _| {
                    assert_eq!(entry.date.day(), 18);
                    worker.handle(Command::SetHistoryDays(7));
                    Ok(false)
                },
            )
            .unwrap();
    }
}
