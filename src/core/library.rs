use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroU16,
    path::{Path, PathBuf},
};

use jiff::Timestamp;

use crate::core::{
    ChangeMode, ImageQuality, Provider, Result, SpotlitError,
    config::{backup_invalid_json, write_json_file},
    fs_utils::remove_file_if_exists,
    model::{
        AppliedWallpaper, LibraryMaintenanceReport, LibraryState, SpotlightMetadata, Wallpaper,
        WallpaperId,
    },
    retention::history_removal_candidates,
    spotlight::ScannedWallpaper,
};

#[derive(Debug, Clone)]
pub struct WallpaperLibrary {
    path: PathBuf,
    state: LibraryState,
}

impl WallpaperLibrary {
    pub fn load(path: PathBuf) -> Result<Self> {
        if !path.exists() {
            let library = Self {
                path,
                state: LibraryState::default(),
            };
            library.save()?;
            return Ok(library);
        }

        let contents =
            fs::read_to_string(&path).map_err(|source| SpotlitError::io(&path, source))?;
        let mut needs_save = false;
        let state = match serde_json::from_str(&contents) {
            Ok(state) => state,
            Err(source) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %source,
                    "library file is invalid; backing it up and creating an empty library"
                );
                backup_invalid_json(&path)?;
                needs_save = true;
                LibraryState::default()
            }
        };

        let mut library = Self { path, state };
        if library.state.last_applied.is_none() {
            library.state.last_applied = library
                .state
                .wallpapers
                .values()
                .filter_map(|wallpaper| {
                    wallpaper.last_synced_at.map(|applied_at| AppliedWallpaper {
                        id: wallpaper.id.clone(),
                        title: wallpaper.display_title().to_string(),
                        applied_at,
                    })
                })
                .max_by_key(|applied| applied.applied_at);
            needs_save |= library.state.last_applied.is_some();
        }
        needs_save |= library.normalize_loaded_wallpapers() > 0;
        if let Some(id) = library.state.legacy_daily.take() {
            let provider = library
                .state
                .wallpapers
                .get(&id)
                .map(|w| w.provider)
                .filter(|p| *p != Provider::Local)
                .unwrap_or(Provider::NATIVE);
            library
                .state
                .daily_by_provider
                .entry(provider)
                .or_insert(id);
            needs_save = true;
        }
        let maintenance = library.prune_missing_files();
        needs_save |= maintenance.has_changes();

        if needs_save || library.state.wallpapers.is_empty() {
            library.save()?;
        }
        Ok(library)
    }

    pub fn save(&self) -> Result<()> {
        write_json_file(&self.path, &self.state)
    }

    pub fn upsert_many(
        &mut self,
        scanned: Vec<ScannedWallpaper>,
        provider: Provider,
    ) -> Result<crate::core::ScanReport> {
        let mut inserted = 0;
        let mut updated = 0;

        for item in scanned {
            let now = Timestamp::now();
            if let Some(existing) = self.state.wallpapers.get_mut(&item.id) {
                if existing.provider == Provider::Local {
                    existing.provider = provider;
                }
                let preserve_named_cache =
                    existing.sha256 == item.sha256 && existing.cached_path.exists();
                let scanned_cached_path = item.cached_path;
                let scanned_thumbnail_path = item.thumbnail_path;

                existing.source_path = item.source_path;
                existing.width = item.width;
                existing.height = item.height;
                existing.sha256 = item.sha256;
                existing.last_seen_at = Some(now);

                if preserve_named_cache {
                    remove_distinct_file_if_exists(&scanned_cached_path, &existing.cached_path)?;
                    if existing
                        .thumbnail_path
                        .as_ref()
                        .is_some_and(|path| path.exists())
                    {
                        if let Some(scanned_thumbnail_path) = scanned_thumbnail_path {
                            remove_distinct_file_if_exists(
                                &scanned_thumbnail_path,
                                existing
                                    .thumbnail_path
                                    .as_ref()
                                    .expect("thumbnail path exists"),
                            )?;
                        }
                    } else {
                        existing.thumbnail_path = scanned_thumbnail_path;
                    }
                } else {
                    existing.cached_path = scanned_cached_path;
                    existing.thumbnail_path = scanned_thumbnail_path;
                }

                updated += 1;
            } else {
                self.insert_scanned(item, provider, SpotlightMetadata::default(), now, now);
                inserted += 1;
            }
        }

        Ok(crate::core::ScanReport { inserted, updated })
    }

    pub fn update_spotlight_metadata(
        &mut self,
        id: &WallpaperId,
        metadata: SpotlightMetadata,
    ) -> Result<Wallpaper> {
        let wallpaper = self
            .state
            .wallpapers
            .get_mut(id)
            .ok_or_else(|| SpotlitError::WallpaperNotFound(id.to_string()))?;

        wallpaper.spotlight = metadata.normalized();
        Ok(wallpaper.clone())
    }

    pub fn backfill_spotlight_metadata(
        &mut self,
        id: &WallpaperId,
        metadata: SpotlightMetadata,
    ) -> Result<Option<Wallpaper>> {
        let wallpaper = self
            .state
            .wallpapers
            .get_mut(id)
            .ok_or_else(|| SpotlitError::WallpaperNotFound(id.to_string()))?;

        let updated = wallpaper.spotlight.merge_missing(metadata);
        let selected = wallpaper.clone();
        let mut filled_variant = false;
        // HD and UHD have different file hashes but share Bing's archive ID.
        if let Some(content_id) = selected.spotlight.content_id.as_deref()
            && content_id.starts_with("/th?id=OHR.")
            && let Some(line) = &selected.spotlight.copyright
        {
            for other in self.state.wallpapers.values_mut().filter(|other| {
                other.spotlight.copyright.is_none()
                    && other.spotlight.content_id.as_deref() == Some(content_id)
            }) {
                other.spotlight.copyright = Some(line.clone());
                filled_variant = true;
            }
        }
        Ok((updated || filled_variant).then_some(selected))
    }

    pub fn update_wallpaper_paths(
        &mut self,
        id: &WallpaperId,
        cached_path: PathBuf,
        thumbnail_path: Option<PathBuf>,
        favorite_path: Option<PathBuf>,
    ) -> Result<Wallpaper> {
        let wallpaper = self
            .state
            .wallpapers
            .get_mut(id)
            .ok_or_else(|| SpotlitError::WallpaperNotFound(id.to_string()))?;

        if wallpaper.source_path == wallpaper.cached_path {
            wallpaper.source_path = cached_path.clone();
        }
        wallpaper.cached_path = cached_path;
        wallpaper.thumbnail_path = thumbnail_path;
        wallpaper.favorite_path = favorite_path;
        Ok(wallpaper.clone())
    }

    pub fn prune_missing_files(&mut self) -> LibraryMaintenanceReport {
        let mut report = LibraryMaintenanceReport::default();

        self.state.wallpapers.retain(|_, wallpaper| {
            let keep = wallpaper.cached_path.exists();
            if !keep {
                report.removed_missing_wallpapers += 1;
            }
            keep
        });

        for wallpaper in self.state.wallpapers.values_mut() {
            if wallpaper
                .thumbnail_path
                .as_ref()
                .is_some_and(|path| !path.exists())
            {
                wallpaper.thumbnail_path = None;
                report.cleared_missing_thumbnails += 1;
            }

            if wallpaper
                .favorite_path
                .as_ref()
                .is_some_and(|path| !path.exists())
            {
                wallpaper.favorite_path = None;
                wallpaper.favorited_at = None;
                report.cleared_missing_favorites += 1;
            }
        }

        report
    }

    fn normalize_loaded_wallpapers(&mut self) -> usize {
        let mut normalized = 0;
        for wallpaper in self.state.wallpapers.values_mut() {
            if wallpaper.provider == Provider::Local {
                let metadata = &wallpaper.spotlight;
                let parent = wallpaper.source_path.parent().and_then(Path::file_name);
                if metadata
                    .content_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("/th?id=OHR."))
                    || (parent == Some("bing".as_ref()) && metadata.spotlight_id.is_some())
                {
                    wallpaper.provider = Provider::Bing;
                    normalized += 1;
                } else if metadata.spotlight_id.is_some()
                    || wallpaper.source_path.components().any(|part| {
                        part.as_os_str().to_str().is_some_and(|name| {
                            name.starts_with("Microsoft.Windows.ContentDeliveryManager_")
                        })
                    })
                {
                    wallpaper.provider = Provider::Spotlight;
                    normalized += 1;
                }
            }
            if wallpaper.last_seen_at.is_none() {
                wallpaper.last_seen_at = Some(wallpaper.discovered_at);
                normalized += 1;
            }
        }
        normalized
    }

    pub(crate) fn unretained_ids(&self, retain_id: &WallpaperId) -> Vec<WallpaperId> {
        self.state
            .wallpapers
            .iter()
            .filter(|(id, wallpaper)| *id != retain_id && !wallpaper.is_favorite())
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn remove_unretained_cache(&mut self, retain_id: &WallpaperId) -> Result<usize> {
        let mut removed = 0;
        for id in self.unretained_ids(retain_id) {
            let Some(wallpaper) = self.state.wallpapers.get(&id) else {
                continue;
            };

            remove_file_if_exists(&wallpaper.cached_path)?;
            if let Some(thumbnail_path) = &wallpaper.thumbnail_path {
                remove_file_if_exists(thumbnail_path)?;
            }
            self.remove(&id);
            removed += 1;
        }

        Ok(removed)
    }

    pub(crate) fn history_removals(
        &self,
        retain_id: Option<&WallpaperId>,
        limit: Option<NonZeroU16>,
    ) -> Vec<WallpaperId> {
        history_removal_candidates(self.state.wallpapers.iter(), retain_id, limit)
    }

    pub fn enforce_history_limit(
        &mut self,
        retain_id: Option<&WallpaperId>,
        max_history_wallpapers: Option<NonZeroU16>,
    ) -> Result<usize> {
        let removable_ids = self.history_removals(retain_id, max_history_wallpapers);

        let mut removed = 0;
        for id in removable_ids {
            let Some(wallpaper) = self.state.wallpapers.remove(&id) else {
                continue;
            };

            remove_file_if_exists(&wallpaper.cached_path)?;
            if let Some(thumbnail_path) = wallpaper.thumbnail_path {
                remove_file_if_exists(&thumbnail_path)?;
            }
            removed += 1;
        }

        Ok(removed)
    }

    pub fn list(&self) -> Vec<Wallpaper> {
        let mut wallpapers: Vec<_> = self.state.wallpapers.values().cloned().collect();
        wallpapers.sort_by_key(|wallpaper| {
            std::cmp::Reverse((wallpaper.seen_at(), wallpaper.discovered_at))
        });
        wallpapers
    }

    pub fn list_favorites(&self) -> Vec<Wallpaper> {
        self.list()
            .into_iter()
            .filter(Wallpaper::is_favorite)
            .collect()
    }

    pub fn rotation_candidate(
        &self,
        favorites_only: bool,
        providers: &BTreeSet<Provider>,
    ) -> Option<Wallpaper> {
        let started = if favorites_only {
            self.state.favorites_started_at
        } else {
            self.state.rotation_started_at
        };
        let last = self.last_applied().map(|applied| &applied.id);
        let mut groups = BTreeMap::<Provider, Vec<&Wallpaper>>::new();
        let mut unplayed = 0;
        for wallpaper in self.state.wallpapers.values() {
            let eligible = if favorites_only {
                wallpaper.is_favorite()
            } else {
                providers.contains(&wallpaper.provider)
            };
            if !eligible || !wallpaper.cached_path.is_file() {
                continue;
            }
            // A round starts only after a successful application. Failed attempts consume nothing.
            let fresh = wallpaper.last_synced_at.is_none() || wallpaper.last_synced_at < started;
            if fresh {
                if unplayed == 0 {
                    groups.clear();
                }
                unplayed += 1;
            } else if unplayed > 0 {
                continue;
            }
            groups
                .entry(wallpaper.provider)
                .or_default()
                .push(wallpaper);
        }
        // Give each remaining source a chance, independent of the size of its archive.
        if let Some(last) = last.and_then(|id| self.state.wallpapers.get(id)) {
            if groups.len() > 1 {
                groups.remove(&last.provider);
            } else if let Some(group) = groups.get_mut(&last.provider)
                && group.len() > 1
            {
                group.retain(|w| w.id != last.id);
            }
        }
        let group = fastrand::choice(groups.values())?;
        fastrand::choice(group.iter().copied()).cloned()
    }

    pub fn latest_rotation_sync_at(&self, favorites_only: bool) -> Option<Timestamp> {
        self.state
            .wallpapers
            .values()
            .filter(|wallpaper| !favorites_only || wallpaper.is_favorite())
            .filter_map(|wallpaper| wallpaper.last_synced_at)
            .max()
    }

    pub fn most_recent(&self) -> Option<Wallpaper> {
        self.list().into_iter().next()
    }

    pub fn daily_wallpaper(&self, provider: Provider) -> Option<Wallpaper> {
        self.state
            .daily_by_provider
            .get(&provider)
            .and_then(|id| self.get(id))
    }

    pub fn set_daily_wallpaper(&mut self, provider: Provider, id: WallpaperId) -> bool {
        if self.state.daily_by_provider.get(&provider) == Some(&id) {
            return false;
        }
        self.state.daily_by_provider.insert(provider, id);
        true
    }

    pub fn clear_daily_wallpaper(&mut self, provider: Provider) -> bool {
        self.state.daily_by_provider.remove(&provider).is_some()
    }

    pub fn last_applied(&self) -> Option<&AppliedWallpaper> {
        self.state.last_applied.as_ref()
    }

    pub fn get(&self, id: &WallpaperId) -> Option<Wallpaper> {
        self.state.wallpapers.get(id).cloned()
    }

    pub fn remove(&mut self, id: &WallpaperId) -> Option<Wallpaper> {
        let removed = self.state.wallpapers.remove(id)?;
        self.state.daily_by_provider.retain(|_, daily| daily != id);
        self.state
            .dismissed
            .insert(id.clone(), provider_key(&removed.spotlight));
        Some(removed)
    }

    pub fn known_bing_slugs(&self, quality: ImageQuality) -> std::collections::HashSet<&str> {
        self.state
            .wallpapers
            .values()
            .filter(|w| w.matches_quality(quality))
            .filter_map(|w| w.spotlight.content_id.as_deref())
            .chain(
                self.state
                    .dismissed
                    .values()
                    .flatten()
                    .filter_map(|key| key.strip_prefix("content:")),
            )
            .filter_map(crate::core::bing_identity)
            .map(|(slug, _)| slug)
            .collect()
    }

    pub fn new_history_hash(&self, id: &WallpaperId) -> bool {
        !self.state.wallpapers.contains_key(id) && !self.state.dismissed.contains_key(id)
    }

    pub fn insert_scanned(
        &mut self,
        item: ScannedWallpaper,
        provider: Provider,
        metadata: SpotlightMetadata,
        date: Timestamp,
        seen_at: Timestamp,
    ) {
        self.state.wallpapers.insert(
            item.id.clone(),
            Wallpaper {
                id: item.id,
                provider,
                source_path: item.source_path,
                cached_path: item.cached_path,
                thumbnail_path: item.thumbnail_path,
                favorite_path: None,
                spotlight: metadata.normalized(),
                width: item.width,
                height: item.height,
                sha256: item.sha256,
                bing_captions: Default::default(),
                discovered_at: date,
                last_seen_at: Some(seen_at),
                favorited_at: None,
                last_synced_at: None,
            },
        );
    }

    pub fn discovery_filter<'a>(
        &'a self,
        metadata: Option<&SpotlightMetadata>,
    ) -> impl Fn(&WallpaperId) -> bool + use<'a> {
        let dismissed_source = metadata.is_some_and(|m| self.dismissed(m));
        move |id| {
            self.state.wallpapers.contains_key(id)
                || (!dismissed_source && !self.state.dismissed.contains_key(id))
        }
    }

    pub fn dismissed(&self, metadata: &SpotlightMetadata) -> bool {
        provider_key(metadata).is_some_and(|key| {
            let requested_slug = provider_bing_slug(&key);
            self.state.dismissed.values().flatten().any(|value| {
                value == &key
                    || (requested_slug.is_some() && provider_bing_slug(value) == requested_slug)
            })
        })
    }

    pub fn known_image(&self, content_id: &str, quality: ImageQuality) -> Option<WallpaperId> {
        self.state
            .wallpapers
            .values()
            .filter(|w| {
                w.spotlight.content_id.as_deref() == Some(content_id)
                    && w.matches_quality(quality)
                    && w.cached_path.is_file()
            })
            .max_by_key(|w| u64::from(w.width) * u64::from(w.height))
            .map(|w| w.id.clone())
    }

    pub fn allow_import(&mut self, id: &WallpaperId) {
        self.state.dismissed.remove(id);
    }

    pub fn wallpapers_mut(&mut self) -> impl Iterator<Item = &mut Wallpaper> {
        self.state.wallpapers.values_mut()
    }

    pub fn set_favorite(
        &mut self,
        id: &WallpaperId,
        favorite: bool,
        favorite_path: Option<PathBuf>,
    ) -> Result<crate::core::FavoriteUpdate> {
        let wallpaper = self
            .state
            .wallpapers
            .get_mut(id)
            .ok_or_else(|| SpotlitError::WallpaperNotFound(id.to_string()))?;

        wallpaper.favorited_at = favorite.then(Timestamp::now);
        wallpaper.favorite_path = favorite.then_some(favorite_path).flatten();

        Ok(crate::core::FavoriteUpdate {
            id: id.clone(),
            favorite,
        })
    }

    pub fn mark_synced(
        &mut self,
        id: &WallpaperId,
        mode: ChangeMode,
    ) -> Result<crate::core::SyncReport> {
        let wallpaper = self
            .state
            .wallpapers
            .get_mut(id)
            .ok_or_else(|| SpotlitError::WallpaperNotFound(id.to_string()))?;

        let synced_at = Timestamp::now();
        let started = match mode {
            ChangeMode::RandomLibrary => Some(&mut self.state.rotation_started_at),
            ChangeMode::RandomFavorites => Some(&mut self.state.favorites_started_at),
            _ => None,
        };
        if let Some(started) = started
            && wallpaper.last_synced_at.is_some()
            && wallpaper.last_synced_at >= *started
        {
            *started = Some(synced_at);
        }
        wallpaper.last_synced_at = Some(synced_at);
        self.state.last_applied = Some(AppliedWallpaper {
            id: id.clone(),
            title: wallpaper.display_title().to_string(),
            applied_at: synced_at,
        });

        Ok(crate::core::SyncReport {
            id: id.clone(),
            image_path: wallpaper.cached_path.clone(),
            synced_at,
        })
    }
}

fn provider_bing_slug(key: &str) -> Option<&str> {
    key.strip_prefix("content:")
        .and_then(crate::core::bing_identity)
        .map(|(slug, _)| slug)
}

fn provider_key(metadata: &SpotlightMetadata) -> Option<String> {
    metadata
        .content_id
        .as_ref()
        .map(|id| format!("content:{id}"))
        .or_else(|| {
            metadata
                .spotlight_id
                .as_ref()
                .map(|id| format!("spotlight:{id}"))
        })
}

fn remove_distinct_file_if_exists(path: &Path, retained_path: &Path) -> Result<()> {
    if path != retained_path {
        remove_file_if_exists(path)?;
    }
    Ok(())
}
