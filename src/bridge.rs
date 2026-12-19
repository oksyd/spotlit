use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::Arc,
};

use crate::core::{
    AppConfig, AppliedWallpaper, LanguageMode, ThemeMode, Wallpaper, WallpaperSource,
    bing_information,
};
use jiff::{Timestamp, tz::TimeZone};
use slint::{Image, Model, ModelRc, SharedString, VecModel};

use crate::{
    MainWindow, WallpaperItem, image_cache,
    platform::{
        LockScreenBlurMode, LockScreenDisplayMode, LockScreenIntegration,
        LockScreenIntegrationState, SystemTheme,
    },
    worker::{SettingsSnapshot, Snapshot},
};

#[derive(Clone)]
pub(crate) struct PreparedSnapshot {
    pub(crate) current: Option<PreparedWallpaperItem>,
    pub(crate) current_is_daily: bool,
    pub(crate) last_applied: Option<AppliedWallpaper>,
    pub(crate) wallpapers: Arc<[PreparedWallpaperItem]>,
    pub(crate) library_count: usize,
    pub(crate) favorite_count: usize,
    pub(crate) config: AppConfig,
    pub(crate) system_theme: SystemTheme,
    pub(crate) lock_screen_integration: LockScreenIntegration,
    pub(crate) ui_signature: u64,
}

#[derive(Clone, Hash)]
pub(crate) struct PreparedWallpaperItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) list_subtitle: String,
    pub(crate) search_text: String,
    pub(crate) caption: String,
    pub(crate) credit: String,
    pub(crate) description: String,
    pub(crate) details: String,
    pub(crate) sync_timestamp: Option<String>,
    pub(crate) image_path: String,
    pub(crate) info_url: String,
    pub(crate) preview_path: String,
    pub(crate) favorite: bool,
}

impl PreparedSnapshot {
    pub(crate) fn settings_only(settings: &SettingsSnapshot) -> Self {
        Self {
            current: None,
            current_is_daily: false,
            last_applied: None,
            wallpapers: Vec::new().into(),
            library_count: 0,
            favorite_count: 0,
            config: settings.config.clone(),
            system_theme: settings.system_theme,
            lock_screen_integration: settings.lock_screen_integration,
            ui_signature: prepared_snapshot_signature(
                (None, None, false),
                &[],
                0,
                0,
                &settings.config,
                settings.system_theme,
                settings.lock_screen_integration,
            ),
        }
    }

    pub(crate) fn with_settings(&self, settings: &SettingsSnapshot) -> Self {
        let ui_signature = prepared_snapshot_signature(
            (
                self.current.as_ref(),
                self.last_applied.as_ref(),
                self.current_is_daily,
            ),
            &self.wallpapers,
            self.library_count,
            self.favorite_count,
            &settings.config,
            settings.system_theme,
            settings.lock_screen_integration,
        );

        Self {
            current: self.current.clone(),
            current_is_daily: self.current_is_daily,
            last_applied: self.last_applied.clone(),
            wallpapers: Arc::clone(&self.wallpapers),
            library_count: self.library_count,
            favorite_count: self.favorite_count,
            config: settings.config.clone(),
            system_theme: settings.system_theme,
            lock_screen_integration: settings.lock_screen_integration,
            ui_signature,
        }
    }
}

pub(crate) fn prepare_snapshot(snapshot: Snapshot) -> PreparedSnapshot {
    let zone = TimeZone::system();
    let prepare = |w: &Wallpaper| prepare_wallpaper_item(w, &zone);
    let current = snapshot.current.as_ref().map(prepare);
    let library_count = snapshot.wallpapers.len();
    let favorite_count = snapshot
        .wallpapers
        .iter()
        .filter(|wallpaper| wallpaper.is_favorite())
        .count();
    let wallpapers: Arc<[PreparedWallpaperItem]> = snapshot
        .wallpapers
        .iter()
        .map(prepare)
        .collect::<Vec<_>>()
        .into();

    let ui_signature = prepared_snapshot_signature(
        (
            current.as_ref(),
            snapshot.last_applied.as_ref(),
            snapshot.current_is_daily,
        ),
        &wallpapers,
        library_count,
        favorite_count,
        &snapshot.config,
        snapshot.system_theme,
        snapshot.lock_screen_integration,
    );

    PreparedSnapshot {
        current,
        current_is_daily: snapshot.current_is_daily,
        last_applied: snapshot.last_applied,
        wallpapers,
        library_count,
        favorite_count,
        config: snapshot.config,
        system_theme: snapshot.system_theme,
        lock_screen_integration: snapshot.lock_screen_integration,
        ui_signature,
    }
}

pub(crate) fn apply_prepared_snapshot(app: &MainWindow, snapshot: &PreparedSnapshot) {
    app.set_pending_clean_cache(false);
    crate::i18n::select_language(snapshot.config.language);

    let current = snapshot
        .current
        .as_ref()
        .map(|wallpaper| to_wallpaper_item(app, wallpaper));
    set_current_preview(app, current.as_ref());
    set_current(app, current.as_ref());
    app.set_current_is_daily(snapshot.current_is_daily);
    let (applied_id, applied_time) = match &snapshot.last_applied {
        Some(applied) => (
            applied.id.as_str().into(),
            format_timestamp(applied.applied_at, TimeZone::system()).into(),
        ),
        None => (SharedString::default(), SharedString::default()),
    };
    app.set_last_applied_id(applied_id);
    app.set_last_applied_time(applied_time);

    let mut items: Vec<_> = snapshot
        .wallpapers
        .iter()
        .map(|wallpaper| to_wallpaper_item(app, wallpaper))
        .collect();
    restore_cached_thumbnails(&mut items);
    let favorite_items: Vec<_> = items
        .iter()
        .filter(|wallpaper| wallpaper.favorite)
        .cloned()
        .collect();

    reconcile_selection(app, &items);

    apply_wallpaper_model(app, items);
    apply_favorite_wallpaper_model(app, favorite_items);

    set_shared_string_if_changed(
        app.get_library_summary(),
        crate::i18n::wallpaper_count(app, snapshot.library_count),
        |value| app.set_library_summary(value),
    );
    set_shared_string_if_changed(
        app.get_favorite_summary(),
        crate::i18n::favorite_count(app, snapshot.favorite_count),
        |value| app.set_favorite_summary(value),
    );
    apply_config(
        app,
        &snapshot.config,
        snapshot.system_theme,
        snapshot.lock_screen_integration,
    );
}

pub fn apply_settings(app: &MainWindow, settings: SettingsSnapshot) {
    crate::i18n::select_language(settings.config.language);
    apply_config(
        app,
        &settings.config,
        settings.system_theme,
        settings.lock_screen_integration,
    );
}

pub(crate) fn apply_favorite_optimistic(app: &MainWindow, id: &str, favorite: bool) {
    app.set_pending_clean_cache(false);
    if id.is_empty() {
        return;
    }

    update_current_favorite(app, id, favorite);
    update_selected_favorite(app, id, favorite);
    let updated_item = update_model_favorite(&app.get_wallpapers(), id, favorite);
    if let Some(item) = updated_item.as_ref()
        && apply_favorite_model_update(&app.get_favorite_wallpapers(), &app.get_wallpapers(), item)
    {
        update_favorite_summary(app, app.get_favorite_wallpapers().row_count());
        return;
    }

    rebuild_favorites_from_wallpapers(app);
}

pub(crate) fn apply_selected_preview(app: &MainWindow, image: Image, path: SharedString) {
    app.set_selected_preview_failed(false);
    if should_keep_preview(
        &app.get_selected_preview(),
        &image,
        app.get_selected_preview_path(),
        &path,
        app.get_selected_preview_ready(),
    ) {
        return;
    }

    app.set_selected_preview(image);
    set_shared_string_if_changed(app.get_selected_preview_path(), path, |value| {
        app.set_selected_preview_path(value);
    });
    set_bool_if_changed(app.get_selected_preview_ready(), true, |value| {
        app.set_selected_preview_ready(value);
    });
}

pub(crate) fn clear_selected_preview(app: &MainWindow) {
    app.set_selected_preview_failed(false);
    if !app.get_selected_preview_ready() && app.get_selected_preview_path().is_empty() {
        return;
    }

    app.set_selected_preview(Image::default());
    set_shared_string_if_changed(
        app.get_selected_preview_path(),
        SharedString::default(),
        |value| app.set_selected_preview_path(value),
    );
    set_bool_if_changed(app.get_selected_preview_ready(), false, |value| {
        app.set_selected_preview_ready(value);
    });
}

pub(crate) fn release_window_images(app: &MainWindow) {
    clear_current_preview(app);
    clear_selected_preview(app);
    release_list_thumbnails(app);
}

pub(crate) fn release_list_thumbnails(app: &MainWindow) {
    clear_selected_wallpaper_thumbnail(app);
    clear_model_thumbnails(&app.get_wallpapers());
    clear_model_thumbnails(&app.get_favorite_wallpapers());
}

fn update_current_favorite(app: &MainWindow, id: &str, favorite: bool) {
    if app.get_current_id().as_str() == id && app.get_current_favorite() != favorite {
        app.set_current_favorite(favorite);
    }
}

fn update_selected_favorite(app: &MainWindow, id: &str, favorite: bool) {
    if !app.get_has_selection() {
        return;
    }

    let mut selected = app.get_selected_wallpaper();
    if selected.id.as_str() == id && selected.favorite != favorite {
        selected.favorite = favorite;
        app.set_selected_wallpaper(selected);
    }
}

fn update_model_favorite(
    model: &ModelRc<WallpaperItem>,
    id: &str,
    favorite: bool,
) -> Option<WallpaperItem> {
    for row in 0..model.row_count() {
        let Some(mut item) = model.row_data(row) else {
            continue;
        };

        if item.id.as_str() == id {
            if item.favorite != favorite {
                item.favorite = favorite;
                model.set_row_data(row, item.clone());
            }
            return Some(item);
        }
    }

    None
}

fn apply_config(
    app: &MainWindow,
    config: &AppConfig,
    system_theme: SystemTheme,
    integration: LockScreenIntegration,
) {
    set_bool_if_changed(
        app.get_auto_sync_enabled(),
        config.auto_sync_lock_screen,
        |value| app.set_auto_sync_enabled(value),
    );
    set_bool_if_changed(
        app.get_start_at_login_enabled(),
        config.start_at_login,
        |value| app.set_start_at_login_enabled(value),
    );
    set_bool_if_changed(
        app.get_keep_running_in_background_enabled(),
        config.keep_running_in_background,
        |value| app.set_keep_running_in_background_enabled(value),
    );
    set_bool_if_changed(
        app.get_automatic_update_checks_enabled(),
        config.automatic_update_checks,
        |value| app.set_automatic_update_checks_enabled(value),
    );
    set_shared_string_if_changed(
        app.get_language_code(),
        config.language.code().into(),
        |value| app.set_language_code(value),
    );
    set_shared_string_if_changed(
        app.get_update_proxy_mode(),
        config.update_proxy.mode.code().into(),
        |value| app.set_update_proxy_mode(value),
    );
    set_shared_string_if_changed(
        app.get_update_proxy_url(),
        config.update_proxy.url.as_str().into(),
        |value| app.set_update_proxy_url(value),
    );
    app.set_history_limit(
        config
            .max_history_wallpapers
            .map_or(0, |limit| i32::from(limit.get())),
    );
    app.set_wallpaper_source(match config.wallpaper_source {
        WallpaperSource::CurrentDesktop => crate::WallpaperPolicy::Desktop,
        WallpaperSource::DailyBing => crate::WallpaperPolicy::DailyBing,
        WallpaperSource::RandomLibrary => crate::WallpaperPolicy::Library,
        WallpaperSource::RandomFavorites => crate::WallpaperPolicy::Favorites,
    });
    app.set_sync_interval(config.sync_interval_minutes as i32);
    app.set_theme(match config.theme {
        ThemeMode::System => crate::UiTheme::System,
        ThemeMode::Dark => crate::UiTheme::Dark,
        ThemeMode::Light => crate::UiTheme::Light,
    });
    set_bool_if_changed(
        app.get_dark_theme(),
        theme_is_dark(config.theme, system_theme),
        |value| app.set_dark_theme(value),
    );
    app.set_lock_screen_state(integration.state.into());
    app.set_caption_language(config.caption_language.code().into());
    app.set_bing_history_days(i32::from(config.bing_history_days));
    app.set_bing_quality(config.bing_quality.code().into());
    app.set_daily_bing_available(cfg!(target_os = "linux"));
    app.set_gnome_integration_update_available(integration.update_available);
    app.set_lock_screen_blur(match integration.blur_mode {
        LockScreenBlurMode::System => crate::BlurPolicy::System,
        LockScreenBlurMode::Soft => crate::BlurPolicy::Soft,
        LockScreenBlurMode::Clear => crate::BlurPolicy::Clear,
    });
    app.set_lock_screen_display(integration.display_mode.into());
    set_bool_if_changed(
        app.get_lock_screen_wallpaper_info_enabled(),
        integration.wallpaper_info_enabled,
        |value| app.set_lock_screen_wallpaper_info_enabled(value),
    );
}

fn rebuild_favorites_from_wallpapers(app: &MainWindow) {
    let wallpapers = app.get_wallpapers();
    let favorites = (0..wallpapers.row_count())
        .filter_map(|row| wallpapers.row_data(row))
        .filter(|item| item.favorite)
        .collect::<Vec<_>>();
    let favorite_count = favorites.len();

    apply_favorite_wallpaper_model(app, favorites);
    update_favorite_summary(app, favorite_count);
}

fn apply_favorite_model_update(
    favorites: &ModelRc<WallpaperItem>,
    wallpapers: &ModelRc<WallpaperItem>,
    item: &WallpaperItem,
) -> bool {
    let Some(favorites_vec) = favorites.as_any().downcast_ref::<VecModel<WallpaperItem>>() else {
        return false;
    };

    let existing_row = model_row_by_id(favorites, item.id.as_str());
    if item.favorite {
        if let Some(row) = existing_row {
            favorites_vec.set_row_data(row, item.clone());
        } else {
            let insert_at = favorite_insert_index(wallpapers, item.id.as_str())
                .unwrap_or_else(|| favorites.row_count())
                .min(favorites.row_count());
            favorites_vec.insert(insert_at, item.clone());
        }
    } else if let Some(row) = existing_row {
        favorites_vec.remove(row);
    }

    true
}

fn model_row_by_id(model: &ModelRc<WallpaperItem>, id: &str) -> Option<usize> {
    for row in 0..model.row_count() {
        let Some(item) = model.row_data(row) else {
            continue;
        };

        if item.id.as_str() == id {
            return Some(row);
        }
    }

    None
}

fn favorite_insert_index(model: &ModelRc<WallpaperItem>, id: &str) -> Option<usize> {
    let mut favorite_index = 0usize;

    for row in 0..model.row_count() {
        let Some(item) = model.row_data(row) else {
            continue;
        };

        if item.id.as_str() == id {
            return Some(favorite_index);
        }

        if item.favorite {
            favorite_index += 1;
        }
    }

    None
}

fn update_favorite_summary(app: &MainWindow, favorite_count: usize) {
    set_shared_string_if_changed(
        app.get_favorite_summary(),
        crate::i18n::favorite_count(app, favorite_count),
        |value| app.set_favorite_summary(value),
    );
}

fn apply_wallpaper_model(app: &MainWindow, items: Vec<WallpaperItem>) {
    if !update_model_rows(&app.get_wallpapers(), &items) {
        app.set_wallpapers(ModelRc::new(VecModel::from(items)));
    }
}

fn apply_favorite_wallpaper_model(app: &MainWindow, items: Vec<WallpaperItem>) {
    if !update_model_rows(&app.get_favorite_wallpapers(), &items) {
        app.set_favorite_wallpapers(ModelRc::new(VecModel::from(items)));
    }
}

fn update_model_rows(model: &ModelRc<WallpaperItem>, items: &[WallpaperItem]) -> bool {
    if model.row_count() != items.len() {
        return false;
    }

    for (row, item) in items.iter().enumerate() {
        if model
            .row_data(row)
            .as_ref()
            .is_some_and(|current| same_wallpaper_item(current, item))
        {
            continue;
        }

        model.set_row_data(row, item.clone());
    }

    true
}

fn same_wallpaper_item(current: &WallpaperItem, next: &WallpaperItem) -> bool {
    current.id == next.id
        && current.title == next.title
        && current.list_subtitle == next.list_subtitle
        && current.search_text == next.search_text
        && current.caption == next.caption
        && current.credit == next.credit
        && current.description == next.description
        && current.details == next.details
        && current.image_path == next.image_path
        && current.info_url == next.info_url
        && current.preview_path == next.preview_path
        && current.thumbnail_ready == next.thumbnail_ready
        && current.favorite == next.favorite
        && (!next.thumbnail_ready
            || image_has_pixels(&current.thumbnail) == image_has_pixels(&next.thumbnail))
}

fn restore_cached_thumbnails(items: &mut [WallpaperItem]) {
    for item in items {
        if let Some(image) = image_cache::peek_list_thumbnail(item.preview_path.as_str()) {
            item.thumbnail = image;
            item.thumbnail_ready = true;
        }
    }
}

fn set_current_preview(app: &MainWindow, current: Option<&WallpaperItem>) {
    let Some(current) = current else {
        app.set_current_preview_failed(false);
        clear_current_preview(app);
        return;
    };

    let preview_source_path = display_preview_source_path(current);
    let same_source = app.get_current_id() == current.id
        && app.get_current_image_path() == current.image_path
        && app.get_current_preview_source_path() == preview_source_path;
    if !same_source {
        app.set_current_preview_failed(false);
    }
    let previous_preview = app.get_current_preview();
    if same_source
        && !preview_source_path.is_empty()
        && app.get_current_preview_path() == preview_source_path
        && app.get_current_preview_ready()
        && image_has_pixels(&previous_preview)
    {
        image_cache::remember_display_preview(
            current.id.as_str(),
            preview_source_path.as_str(),
            &previous_preview,
        );
    } else if let Some(preview) =
        image_cache::display_preview(current.id.as_str(), preview_source_path.as_str())
    {
        apply_current_preview(app, preview, preview_source_path);
    } else if let Some(thumbnail) = image_cache::list_thumbnail(current.preview_path.as_str()) {
        apply_current_thumbnail(app, thumbnail);
    } else {
        clear_current_preview(app);
    }
}

pub(crate) fn apply_current_thumbnail(app: &MainWindow, image: Image) {
    // A thumbnail is visible, but must not satisfy a full-size preview request.
    app.set_current_preview(image);
    app.set_current_preview_path(SharedString::default());
    app.set_current_preview_ready(true);
}

pub(crate) fn apply_current_preview(app: &MainWindow, image: Image, path: SharedString) {
    app.set_current_preview_failed(false);
    if should_keep_preview(
        &app.get_current_preview(),
        &image,
        app.get_current_preview_path(),
        &path,
        app.get_current_preview_ready(),
    ) {
        return;
    }

    app.set_current_preview(image);
    set_shared_string_if_changed(app.get_current_preview_path(), path, |value| {
        app.set_current_preview_path(value);
    });
    set_bool_if_changed(app.get_current_preview_ready(), true, |value| {
        app.set_current_preview_ready(value);
    });
}

fn clear_current_preview(app: &MainWindow) {
    if !app.get_current_preview_ready() && app.get_current_preview_path().is_empty() {
        return;
    }

    app.set_current_preview(Image::default());
    set_shared_string_if_changed(
        app.get_current_preview_path(),
        SharedString::default(),
        |value| app.set_current_preview_path(value),
    );
    set_bool_if_changed(app.get_current_preview_ready(), false, |value| {
        app.set_current_preview_ready(value);
    });
}

fn clear_selected_wallpaper_thumbnail(app: &MainWindow) {
    let mut selected = app.get_selected_wallpaper();
    if !selected.thumbnail_ready && !image_has_pixels(&selected.thumbnail) {
        return;
    }

    selected.thumbnail = Image::default();
    selected.thumbnail_ready = false;
    app.set_selected_wallpaper(selected);
}

fn clear_model_thumbnails(model: &ModelRc<WallpaperItem>) {
    for row in 0..model.row_count() {
        let Some(mut item) = model.row_data(row) else {
            continue;
        };

        if !item.thumbnail_ready && !image_has_pixels(&item.thumbnail) {
            continue;
        }

        item.thumbnail = Image::default();
        item.thumbnail_ready = false;
        model.set_row_data(row, item);
    }
}

fn set_current(app: &MainWindow, current: Option<&WallpaperItem>) {
    set_shared_string_if_changed(
        app.get_current_caption(),
        current.map(|item| item.caption.clone()).unwrap_or_default(),
        |value| app.set_current_caption(value),
    );
    set_shared_string_if_changed(
        app.get_current_credit(),
        current.map(|item| item.credit.clone()).unwrap_or_default(),
        |value| app.set_current_credit(value),
    );
    set_shared_string_if_changed(
        app.get_current_description(),
        current
            .map(|item| item.description.clone())
            .unwrap_or_default(),
        |value| app.set_current_description(value),
    );
    let Some(current) = current else {
        set_bool_if_changed(app.get_has_current(), false, |value| {
            app.set_has_current(value);
        });
        set_shared_string_if_changed(app.get_current_id(), SharedString::default(), |value| {
            app.set_current_id(value)
        });
        set_shared_string_if_changed(app.get_current_title(), SharedString::default(), |value| {
            app.set_current_title(value)
        });
        set_shared_string_if_changed(
            app.get_current_details(),
            SharedString::default(),
            |value| app.set_current_details(value),
        );
        set_shared_string_if_changed(
            app.get_current_image_path(),
            SharedString::default(),
            |value| app.set_current_image_path(value),
        );
        set_shared_string_if_changed(
            app.get_current_info_url(),
            SharedString::default(),
            |value| app.set_current_info_url(value),
        );
        set_shared_string_if_changed(
            app.get_current_preview_source_path(),
            SharedString::default(),
            |value| app.set_current_preview_source_path(value),
        );
        set_bool_if_changed(app.get_current_favorite(), false, |value| {
            app.set_current_favorite(value);
        });
        return;
    };

    set_bool_if_changed(app.get_has_current(), true, |value| {
        app.set_has_current(value);
    });
    set_shared_string_if_changed(app.get_current_id(), current.id.clone(), |value| {
        app.set_current_id(value);
    });
    set_shared_string_if_changed(app.get_current_title(), current.title.clone(), |value| {
        app.set_current_title(value);
    });
    set_shared_string_if_changed(
        app.get_current_details(),
        current.details.clone(),
        |value| {
            app.set_current_details(value);
        },
    );
    set_shared_string_if_changed(
        app.get_current_image_path(),
        current.image_path.clone(),
        |value| app.set_current_image_path(value),
    );
    set_shared_string_if_changed(
        app.get_current_info_url(),
        current.info_url.clone(),
        |value| {
            app.set_current_info_url(value);
        },
    );
    set_shared_string_if_changed(
        app.get_current_preview_source_path(),
        display_preview_source_path(current),
        |value| app.set_current_preview_source_path(value),
    );
    set_bool_if_changed(app.get_current_favorite(), current.favorite, |value| {
        app.set_current_favorite(value)
    });
}

fn reconcile_selection(app: &MainWindow, items: &[WallpaperItem]) {
    if !app.get_has_selection() {
        return;
    }

    let selected_id = app.get_selected_wallpaper().id.to_string();
    if let Some(selected) = items.iter().find(|item| item.id == selected_id) {
        let previous_selected = app.get_selected_wallpaper();
        if previous_selected.image_path != selected.image_path
            || previous_selected.preview_path != selected.preview_path
        {
            clear_selected_preview(app);
        }

        if !same_wallpaper_item(&previous_selected, selected) {
            app.set_selected_wallpaper(selected.clone());
        }
    } else {
        set_bool_if_changed(app.get_has_selection(), false, |value| {
            app.set_has_selection(value);
        });
        set_bool_if_changed(app.get_show_current_details(), false, |value| {
            app.set_show_current_details(value);
        });
        clear_selected_preview(app);
    }
}

fn prepare_wallpaper_item(wallpaper: &Wallpaper, zone: &TimeZone) -> PreparedWallpaperItem {
    let preview_path_text = wallpaper
        .thumbnail_path
        .as_deref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let id = wallpaper.id.to_string();

    let seen = zone.to_datetime(wallpaper.seen_at());
    // Bing archives may include a full article in addition to the scene and byline.
    let metadata = &wallpaper.spotlight;
    let (scene, credit) = bing_information(metadata.copyright.as_deref().unwrap_or_default());
    let (description, inline_credit) =
        bing_information(metadata.caption.as_deref().unwrap_or_default());
    let title = ui_wallpaper_title(wallpaper, description);
    let distinct = |value: &&str| !value.eq_ignore_ascii_case(&title);
    let description = english_visible_text(description).filter(distinct);
    let caption = english_visible_text(scene)
        .filter(distinct)
        .or(description)
        .unwrap_or_default();
    let credit = credit
        .or(inline_credit)
        .filter(distinct)
        .unwrap_or_default();
    let description = description
        .filter(|text| !text.eq_ignore_ascii_case(caption))
        .unwrap_or_default();
    let date = seen.date().to_string();
    let search_text = [
        Some(title.as_str()),
        Some(caption),
        Some(date.as_str()),
        wallpaper
            .source_path
            .file_name()
            .and_then(|name| name.to_str()),
        wallpaper.spotlight.title.as_deref(),
        wallpaper.spotlight.caption.as_deref(),
        wallpaper.spotlight.copyright.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(wallpaper.bing_captions.values().map(String::as_str))
    .collect::<Vec<_>>()
    .join("\n")
    .to_lowercase();
    PreparedWallpaperItem {
        search_text,
        id,
        title,
        list_subtitle: format!("{}×{} · {}", wallpaper.width, wallpaper.height, seen.date()),
        caption: caption.to_owned(),
        credit: credit.to_owned(),
        description: description.to_owned(),
        details: format!(
            "{} x {} | {}",
            wallpaper.width,
            wallpaper.height,
            seen.strftime("%Y-%m-%d %H:%M")
        ),
        sync_timestamp: wallpaper
            .last_synced_at
            .map(|t| format_timestamp(t, zone.clone())),
        image_path: wallpaper.best_image_path().to_string_lossy().into_owned(),
        info_url: english_info_url(wallpaper.spotlight.info_url.as_deref())
            .unwrap_or_default()
            .to_string(),
        preview_path: preview_path_text,
        favorite: wallpaper.is_favorite(),
    }
}

fn to_wallpaper_item(app: &MainWindow, wallpaper: &PreparedWallpaperItem) -> WallpaperItem {
    let details = match wallpaper.sync_timestamp.as_deref() {
        Some(timestamp) if wallpaper.details.is_empty() => {
            crate::i18n::sync_time(app, timestamp).to_string()
        }
        Some(timestamp) => format!(
            "{} | {}",
            wallpaper.details,
            crate::i18n::sync_time(app, timestamp)
        ),
        None => wallpaper.details.clone(),
    };

    WallpaperItem {
        id: wallpaper.id.as_str().into(),
        title: wallpaper.title.as_str().into(),
        list_subtitle: wallpaper.list_subtitle.as_str().into(),
        search_text: wallpaper.search_text.as_str().into(),
        caption: wallpaper.caption.as_str().into(),
        credit: wallpaper.credit.as_str().into(),
        description: wallpaper.description.as_str().into(),
        details: details.into(),
        image_path: wallpaper.image_path.as_str().into(),
        info_url: wallpaper.info_url.as_str().into(),
        preview_path: wallpaper.preview_path.as_str().into(),
        thumbnail: Image::default(),
        thumbnail_ready: false,
        favorite: wallpaper.favorite,
    }
}

pub(crate) fn display_preview_source_path(item: &WallpaperItem) -> SharedString {
    if item.preview_path.is_empty() {
        return item.image_path.clone();
    }

    item.preview_path.clone()
}

fn image_has_pixels(image: &Image) -> bool {
    let size = image.size();
    size.width > 0 && size.height > 0
}

fn should_keep_preview(
    current: &Image,
    next: &Image,
    current_path: SharedString,
    next_path: &SharedString,
    current_ready: bool,
) -> bool {
    if !current_ready || current_path != *next_path || !image_has_pixels(current) {
        return false;
    }

    let current_size = current.size();
    let next_size = next.size();
    current_size.width >= next_size.width && current_size.height >= next_size.height
}

fn format_timestamp(timestamp: Timestamp, time_zone: TimeZone) -> String {
    timestamp
        .to_zoned_datetime(time_zone)
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

impl WallpaperItem {
    /// A readable fallback for imports without provider metadata. Never rename the source.
    pub fn local_title(path: &std::path::Path) -> Option<String> {
        let stem = path.file_stem()?.to_str()?.trim();
        let title = stem
            .split(|ch: char| ch == '_' || ch.is_whitespace())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!title.is_empty()).then_some(title)
    }
}

fn ui_wallpaper_title(wallpaper: &Wallpaper, caption: Option<&str>) -> String {
    if wallpaper.spotlight.is_empty()
        && let Some(title) = WallpaperItem::local_title(&wallpaper.source_path)
    {
        return title;
    }
    english_visible_text(wallpaper.spotlight.title.as_deref())
        .or_else(|| english_visible_text(caption))
        .map(ToOwned::to_owned)
        .or_else(|| {
            wallpaper
                .spotlight
                .content_id
                .as_deref()
                .and_then(ohr_slug_title)
        })
        .unwrap_or_else(|| wallpaper.id.to_string())
}

fn english_visible_text(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter(|value| !contains_cjk_text(value))
}

fn english_info_url(value: Option<&str>) -> Option<&str> {
    english_visible_text(value).filter(|value| !has_chinese_locale_marker(value))
}

fn has_chinese_locale_marker(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    value.contains("zh-cn")
        || value.contains("zh-hans")
        || value.contains("zh-hant")
        || value.contains("zh-tw")
        || value.contains("zh-hk")
}

fn contains_cjk_text(value: &str) -> bool {
    value.chars().any(|character| {
        matches!(
            character,
            '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{F900}'..='\u{FAFF}'
        )
    })
}

fn ohr_slug_title(value: &str) -> Option<String> {
    let marker = "OHR.";
    let start = value.find(marker)? + marker.len();
    let slug: String = value[start..]
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric())
        .collect();
    if slug.is_empty() {
        return None;
    }

    Some(camel_slug_to_title(&slug))
}

fn camel_slug_to_title(slug: &str) -> String {
    let mut title = String::with_capacity(slug.len() + 8);
    let mut previous: Option<char> = None;
    let mut next = slug.chars().peekable();

    while let Some(character) = next.next() {
        if let Some(previous) = previous {
            let insert_space = character.is_ascii_uppercase()
                && (previous.is_ascii_lowercase()
                    || next.peek().is_some_and(|next| {
                        next.is_ascii_lowercase() && previous.is_ascii_uppercase()
                    }));
            if insert_space {
                title.push(' ');
            }
        }
        title.push(character);
        previous = Some(character);
    }

    title
}

fn set_bool_if_changed(current: bool, next: bool, setter: impl FnOnce(bool)) {
    if current != next {
        setter(next);
    }
}

fn set_shared_string_if_changed(
    current: SharedString,
    next: SharedString,
    setter: impl FnOnce(SharedString),
) {
    if current != next {
        setter(next);
    }
}

impl From<LockScreenIntegrationState> for crate::LockScreenState {
    fn from(state: LockScreenIntegrationState) -> Self {
        match state {
            LockScreenIntegrationState::Unsupported => Self::Native,
            LockScreenIntegrationState::Unavailable => Self::Unavailable,
            LockScreenIntegrationState::NotInstalled => Self::NotInstalled,
            LockScreenIntegrationState::RestartRequired => Self::SignOutRequired,
            LockScreenIntegrationState::Disabled => Self::Disabled,
            LockScreenIntegrationState::Enabled => Self::Ready,
        }
    }
}

impl From<LockScreenDisplayMode> for crate::DisplayPolicy {
    fn from(mode: LockScreenDisplayMode) -> Self {
        match mode {
            LockScreenDisplayMode::System => Self::System,
            LockScreenDisplayMode::PluggedIn => Self::PluggedIn,
            LockScreenDisplayMode::Always => Self::Always,
        }
    }
}

fn theme_is_dark(theme: ThemeMode, system_theme: SystemTheme) -> bool {
    match theme {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => matches!(system_theme, SystemTheme::Dark),
    }
}

fn prepared_snapshot_signature(
    current: (
        Option<&PreparedWallpaperItem>,
        Option<&AppliedWallpaper>,
        bool,
    ),
    wallpapers: &[PreparedWallpaperItem],
    library_count: usize,
    favorite_count: usize,
    config: &AppConfig,
    system_theme: SystemTheme,
    lock_screen_integration: LockScreenIntegration,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    library_count.hash(&mut hasher);
    favorite_count.hash(&mut hasher);
    hash_config(config, &mut hasher);
    hash_system_theme(system_theme, &mut hasher);
    lock_screen_integration.hash(&mut hasher);
    current.hash(&mut hasher);
    wallpapers.hash(&mut hasher);
    hasher.finish()
}

fn hash_config(config: &AppConfig, hasher: &mut DefaultHasher) {
    config.auto_sync_lock_screen.hash(hasher);
    config.caption_language.hash(hasher);
    config.bing_history_days.hash(hasher);
    config.bing_quality.hash(hasher);
    hash_wallpaper_source(config.wallpaper_source, hasher);
    config.sync_interval_minutes.hash(hasher);
    hash_theme_mode(config.theme, hasher);
    config.start_at_login.hash(hasher);
    config.keep_running_in_background.hash(hasher);
    config.automatic_update_checks.hash(hasher);
    config.update_proxy.hash(hasher);
    hash_language_mode(config.language, hasher);
    config.max_history_wallpapers.hash(hasher);
}

fn hash_language_mode(language: LanguageMode, hasher: &mut DefaultHasher) {
    match language {
        LanguageMode::System => 0_u8,
        LanguageMode::English => 1,
        LanguageMode::SimplifiedChinese => 2,
        LanguageMode::German => 3,
    }
    .hash(hasher);
}

fn hash_wallpaper_source(source: WallpaperSource, hasher: &mut DefaultHasher) {
    match source {
        WallpaperSource::DailyBing => 3,
        WallpaperSource::CurrentDesktop => 0_u8,
        WallpaperSource::RandomLibrary => 1,
        WallpaperSource::RandomFavorites => 2,
    }
    .hash(hasher);
}

fn hash_theme_mode(theme: ThemeMode, hasher: &mut DefaultHasher) {
    match theme {
        ThemeMode::Light => 0_u8,
        ThemeMode::Dark => 1,
        ThemeMode::System => 2,
    }
    .hash(hasher);
}

fn hash_system_theme(theme: SystemTheme, hasher: &mut DefaultHasher) {
    match theme {
        SystemTheme::Light => 0_u8,
        SystemTheme::Dark => 1,
    }
    .hash(hasher);
}

#[cfg(test)]
mod tests {
    use crate::core::{SpotlightMetadata, Wallpaper, WallpaperId};
    use crate::platform::{LockScreenDisplayMode, LockScreenIntegrationState};
    use jiff::{Timestamp, tz::TimeZone};
    use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

    use super::{
        WallpaperItem, apply_favorite_model_update, display_preview_source_path, format_timestamp,
        prepare_wallpaper_item, restore_cached_thumbnails, same_wallpaper_item,
        should_keep_preview,
    };

    #[test]
    fn extension_state_distinguishes_native_support_and_sign_out() {
        assert_eq!(
            crate::LockScreenState::from(LockScreenIntegrationState::RestartRequired),
            crate::LockScreenState::SignOutRequired
        );
        assert_eq!(
            crate::LockScreenState::from(LockScreenIntegrationState::Unsupported),
            crate::LockScreenState::Native
        );
    }

    #[test]
    fn lock_screen_display_reflects_power_policy() {
        assert_eq!(
            crate::DisplayPolicy::from(LockScreenDisplayMode::PluggedIn),
            crate::DisplayPolicy::PluggedIn
        );
        assert_eq!(
            crate::DisplayPolicy::from(LockScreenDisplayMode::Always),
            crate::DisplayPolicy::Always
        );
    }

    #[test]
    fn timestamp_display_uses_the_requested_time_zone() {
        let timestamp: Timestamp = "2026-12-01T23:30:00Z".parse().unwrap();

        for (zone, expected) in [
            ("UTC", "2026-12-01 23:30"),
            ("Asia/Shanghai", "2026-12-02 07:30"),
            ("America/New_York", "2026-12-01 18:30"),
        ] {
            assert_eq!(
                format_timestamp(timestamp, TimeZone::get(zone).unwrap()),
                expected,
                "{zone}"
            );
        }
    }

    #[test]
    fn timestamp_display_observes_daylight_saving_transitions() {
        let time_zone = TimeZone::get("Europe/Berlin").unwrap();

        for (utc, expected) in [
            ("2026-03-29T00:59:00Z", "2026-03-29 01:59"),
            ("2026-03-29T01:00:00Z", "2026-03-29 03:00"),
            ("2026-10-25T00:59:00Z", "2026-10-25 02:59"),
            ("2026-10-25T01:00:00Z", "2026-10-25 02:00"),
        ] {
            assert_eq!(
                format_timestamp(utc.parse().unwrap(), time_zone.clone()),
                expected,
                "{utc}"
            );
        }
    }

    fn wallpaper_with_metadata(spotlight: SpotlightMetadata) -> Wallpaper {
        Wallpaper {
            id: WallpaperId::new("id"),
            source_path: "source.jpg".into(),
            cached_path: "cached.jpg".into(),
            thumbnail_path: None,
            favorite_path: None,
            spotlight,
            width: 1920,
            height: 1080,
            sha256: "sha256".to_string(),
            bing_captions: Default::default(),
            discovered_at: "2026-12-01T00:00:00Z".parse().unwrap(),
            last_seen_at: Some("2026-12-01T23:30:00Z".parse().unwrap()),
            favorited_at: None,
            last_synced_at: Some("2026-12-02T00:30:00Z".parse().unwrap()),
        }
    }

    #[test]
    fn archive_preview_keeps_the_scene_and_credit_ahead_of_the_article() {
        let article = "A description of the harbor and the lighthouse. ".repeat(20);
        let mut wallpaper = wallpaper_with_metadata(SpotlightMetadata {
            title: Some("Morning light".into()),
            caption: Some(article.clone()),
            copyright: Some("Harbor (north shore), Maine (© A. Example / Agency)".into()),
            ..Default::default()
        });
        let item = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert_eq!(item.caption, "Harbor (north shore), Maine");
        assert_eq!(item.credit, "© A. Example / Agency");
        assert_eq!(item.description, article.trim());
        assert!(item.search_text.contains("lighthouse"));
        assert!(item.search_text.contains("a. example"));

        wallpaper.spotlight.caption = wallpaper.spotlight.title.clone();
        wallpaper.spotlight.copyright = Some("Maine（© A. Example）".into());
        let daily = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert_eq!(daily.caption, "Maine");
        assert_eq!(daily.credit, "© A. Example");
        assert!(daily.description.is_empty());

        wallpaper.spotlight.copyright = Some("© A. Example".into());
        let byline = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert!(byline.caption.is_empty());
        assert_eq!(byline.credit, "© A. Example");

        wallpaper.spotlight = SpotlightMetadata {
            caption: Some("Maine (© A. Example)".into()),
            ..Default::default()
        };
        let fallback = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert_eq!(fallback.title, "Maine");
        assert!(fallback.caption.is_empty());
        assert_eq!(fallback.credit, "© A. Example");
    }

    #[test]
    fn wallpaper_details_use_one_time_zone_without_changing_metadata() {
        let wallpaper = wallpaper_with_metadata(SpotlightMetadata {
            title: Some("Original wallpaper title".to_string()),
            caption: Some("Original wallpaper caption".to_string()),
            ..Default::default()
        });
        let zone = TimeZone::get("Asia/Shanghai").unwrap();
        let item = prepare_wallpaper_item(&wallpaper, &zone);
        assert_eq!(item.list_subtitle, "1920×1080 · 2026-12-02");
        assert_eq!(item.caption, "Original wallpaper caption");
        assert_eq!(item.details, "1920 x 1080 | 2026-12-02 07:30");
        assert_eq!(item.sync_timestamp.as_deref(), Some("2026-12-02 08:30"));
        assert_eq!(wallpaper.display_title(), "Original wallpaper title");

        let legacy = Wallpaper {
            last_seen_at: None,
            last_synced_at: None,
            ..wallpaper
        };
        let item = prepare_wallpaper_item(&legacy, &zone);
        assert_eq!(item.list_subtitle, "1920×1080 · 2026-12-01");
        assert!(item.details.ends_with("2026-12-01 08:00"));
        assert!(item.sync_timestamp.is_none());
    }

    #[test]
    fn local_titles_preserve_language_hyphens_and_numbers() {
        for (name, expected) in [
            ("Alpen__am_Morgen-2026.jpg", "Alpen am Morgen-2026"),
            ("山间_日出.png", "山间 日出"),
            ("Lake  View_01.jpeg", "Lake View 01"),
        ] {
            assert_eq!(
                WallpaperItem::local_title(name.as_ref()).as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn identical_wallpaper_items_do_not_need_row_update() {
        let current = wallpaper_item("id");
        let next = wallpaper_item("id");

        assert!(same_wallpaper_item(&current, &next));
    }

    #[test]
    fn favorite_change_needs_row_update() {
        let current = wallpaper_item("id");
        let mut next = wallpaper_item("id");
        next.favorite = true;

        assert!(!same_wallpaper_item(&current, &next));
    }

    #[test]
    fn thumbnail_becoming_available_needs_row_update() {
        let mut current = wallpaper_item("id");
        current.thumbnail_ready = true;
        let mut next = wallpaper_item("id");
        next.thumbnail_ready = true;
        next.thumbnail = test_image();

        assert!(!same_wallpaper_item(&current, &next));
    }

    #[test]
    fn prepared_wallpaper_item_filters_chinese_metadata_for_ui() {
        let wallpaper = Wallpaper {
            id: WallpaperId::new("fallback-id"),
            source_path: "source.jpg".into(),
            cached_path: "cached.jpg".into(),
            thumbnail_path: None,
            favorite_path: None,
            spotlight: SpotlightMetadata {
                spotlight_id: Some("430c1f4847a17f50aecd5df4f069b9b9".to_string()),
                title: Some("逐渐失去立足之地的树木".to_string()),
                caption: Some("逐渐失去立足之地的树木".to_string()),
                copyright: Some("博尼亚德海滩上的漂流木, 亨廷岛, 南卡罗来纳州, 美国".to_string()),
                info_url: Some(
                    "https://www.bing.com/search?q=亨廷岛&form=hpcapt&mkt=zh-cn".to_string(),
                ),
                content_id: Some("/th?id=OHR.BoneyardBeach_ZH-CN5540590570".to_string()),
            },
            width: 1920,
            height: 1080,
            sha256: "sha256".to_string(),
            bing_captions: Default::default(),
            discovered_at: Timestamp::now(),
            last_seen_at: None,
            favorited_at: None,
            last_synced_at: None,
        };

        let item = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);

        assert_eq!(item.title, "Boneyard Beach");
        assert!(item.search_text.contains("博尼亚德"));
        assert!(item.search_text.contains("boneyard beach"));
        assert_eq!(item.info_url, "");
        assert!(!item.details.contains("逐渐"));
        assert!(!item.details.contains("博尼亚德"));
        assert!(item.details.contains("1920 x 1080"));
    }

    #[test]
    fn preview_placeholder_is_replaced_by_larger_image() {
        let current = test_image_size(176, 104);
        let next = test_image_size(960, 540);

        assert!(!should_keep_preview(
            &current,
            &next,
            "preview.jpg".into(),
            &"preview.jpg".into(),
            true,
        ));
    }

    #[test]
    fn same_size_preview_is_kept_for_same_path() {
        let current = test_image_size(960, 540);
        let next = test_image_size(960, 540);

        assert!(should_keep_preview(
            &current,
            &next,
            "preview.jpg".into(),
            &"preview.jpg".into(),
            true,
        ));
    }

    #[test]
    fn display_preview_source_prefers_preview_path() {
        let item = wallpaper_item_with_paths("image.jpg", "thumbnail.jpg");

        assert_eq!(display_preview_source_path(&item), "thumbnail.jpg");
    }

    #[test]
    fn display_preview_source_falls_back_to_image_path() {
        let item = wallpaper_item_with_paths("image.jpg", "");

        assert_eq!(display_preview_source_path(&item), "image.jpg");
    }

    #[test]
    fn snapshot_restores_previously_viewed_thumbnails_even_offscreen() {
        let mut items = (0..100)
            .map(|i| wallpaper_item_with_paths("original.jpg", &format!("thumb-{i}.jpg")))
            .collect::<Vec<_>>();
        for i in [0, 50, 99] {
            crate::image_cache::remember_list_thumbnail(
                items[i].preview_path.as_str(),
                test_image(),
            );
        }
        restore_cached_thumbnails(&mut items);
        for (i, item) in items.iter().enumerate() {
            assert_eq!(item.thumbnail_ready, [0, 50, 99].contains(&i));
        }
    }

    #[test]
    fn favorite_model_update_inserts_without_rebuilding_all_rows() {
        let mut first = wallpaper_item("first");
        first.favorite = true;
        let mut middle = wallpaper_item("middle");
        middle.favorite = true;
        let mut last = wallpaper_item("last");
        last.favorite = true;
        let wallpapers = ModelRc::new(VecModel::from(vec![
            first.clone(),
            middle.clone(),
            last.clone(),
        ]));
        let favorites = ModelRc::new(VecModel::from(vec![first, last]));

        assert!(apply_favorite_model_update(
            &favorites,
            &wallpapers,
            &middle
        ));

        assert_eq!(
            model_ids(&favorites),
            vec![
                "first".to_string(),
                "middle".to_string(),
                "last".to_string()
            ]
        );
    }

    #[test]
    fn favorite_model_update_removes_single_unfavorited_row() {
        let mut first = wallpaper_item("first");
        first.favorite = true;
        let mut middle = wallpaper_item("middle");
        middle.favorite = false;
        let mut last = wallpaper_item("last");
        last.favorite = true;
        let wallpapers = ModelRc::new(VecModel::from(vec![
            first.clone(),
            middle.clone(),
            last.clone(),
        ]));
        let favorites = ModelRc::new(VecModel::from(vec![first, middle.clone(), last]));

        assert!(apply_favorite_model_update(
            &favorites,
            &wallpapers,
            &middle
        ));

        assert_eq!(
            model_ids(&favorites),
            vec!["first".to_string(), "last".to_string()]
        );
    }

    fn wallpaper_item(id: &str) -> WallpaperItem {
        wallpaper_item_with_paths("image.jpg", "preview.jpg").with_id(id)
    }

    fn wallpaper_item_with_paths(image_path: &str, preview_path: &str) -> WallpaperItem {
        WallpaperItem {
            id: "id".into(),
            title: "Title".into(),
            list_subtitle: "1920×1080 · 2026-12-01".into(),
            search_text: Default::default(),
            caption: "".into(),
            credit: Default::default(),
            description: Default::default(),
            details: "Details".into(),
            image_path: image_path.into(),
            info_url: "".into(),
            preview_path: preview_path.into(),
            thumbnail: Image::default(),
            thumbnail_ready: false,
            favorite: false,
        }
    }

    trait WallpaperItemTestExt {
        fn with_id(self, id: &str) -> WallpaperItem;
    }

    impl WallpaperItemTestExt for WallpaperItem {
        fn with_id(mut self, id: &str) -> WallpaperItem {
            self.id = id.into();
            self
        }
    }

    fn model_ids(model: &ModelRc<WallpaperItem>) -> Vec<String> {
        (0..model.row_count())
            .filter_map(|row| model.row_data(row))
            .map(|item| item.id.to_string())
            .collect()
    }

    fn test_image() -> Image {
        test_image_size(1, 1)
    }

    fn test_image_size(width: u32, height: u32) -> Image {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        buffer.make_mut_bytes().fill(255);
        Image::from_rgba8(buffer)
    }
}
