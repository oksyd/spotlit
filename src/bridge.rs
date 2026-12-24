use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::Arc,
};

use crate::core::{
    AppConfig, AppliedWallpaper, ChangeMode, LanguageMode, Provider, ThemeMode, Wallpaper,
    bing_information,
};
use jiff::{Timestamp, tz::TimeZone};
use slint::{ComponentHandle, Image, Model, ModelExt, ModelRc, SharedString, VecModel};

use crate::{
    MainWindow, WallpaperItem, image_cache,
    platform::{
        LockScreenBlurMode, LockScreenDisplayMode, LockScreenIntegration,
        LockScreenIntegrationState, SystemTheme,
    },
    worker::{FeedStatus, SettingsSnapshot, Snapshot},
    worker_event::FeedStatuses,
};

#[derive(Clone)]
pub(crate) struct PreparedSnapshot {
    pub(crate) feeds: FeedStatuses,
    pub(crate) current: Option<PreparedWallpaperItem>,
    pub(crate) current_is_daily: bool,
    pub(crate) last_applied: Option<AppliedWallpaper>,
    pub(crate) wallpapers: Arc<[PreparedWallpaperItem]>,
    pub(crate) config: AppConfig,
    pub(crate) system_theme: SystemTheme,
    pub(crate) lock_screen_integration: LockScreenIntegration,
    pub(crate) ui_signature: u64,
}

#[derive(Clone, Hash)]
pub(crate) struct PreparedWallpaperItem {
    pub(crate) provider: Provider,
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
            feeds: settings.feeds.clone(),
            current: None,
            current_is_daily: false,
            last_applied: None,
            wallpapers: Vec::new().into(),
            config: settings.config.clone(),
            system_theme: settings.system_theme,
            lock_screen_integration: settings.lock_screen_integration,
            ui_signature: prepared_snapshot_signature(
                (None, None, false),
                &[],
                (&settings.config, &settings.feeds),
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
            (&settings.config, &settings.feeds),
            settings.system_theme,
            settings.lock_screen_integration,
        );

        Self {
            feeds: settings.feeds.clone(),
            current: self.current.clone(),
            current_is_daily: self.current_is_daily,
            last_applied: self.last_applied.clone(),
            wallpapers: Arc::clone(&self.wallpapers),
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
        (&snapshot.config, &snapshot.feeds),
        snapshot.system_theme,
        snapshot.lock_screen_integration,
    );

    PreparedSnapshot {
        feeds: snapshot.feeds,
        current,
        current_is_daily: snapshot.current_is_daily,
        last_applied: snapshot.last_applied,
        wallpapers,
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
    let mut current = current.unwrap_or_default();
    restore_cached_thumbnails(std::slice::from_mut(&mut current));
    if !same_wallpaper_item(&app.get_current_wallpaper(), &current) {
        app.set_current_wallpaper(current);
    }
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
    let anchor = app.invoke_library_anchor();
    reconcile_selection(app, &items);
    apply_library_sources(app, &snapshot.wallpapers);
    apply_wallpaper_model(app, items);
    app.invoke_restore_library_anchor(anchor);

    apply_config(
        app,
        &snapshot.config,
        &snapshot.feeds,
        snapshot.system_theme,
        snapshot.lock_screen_integration,
    );
}

pub fn apply_settings(app: &MainWindow, settings: SettingsSnapshot) {
    crate::i18n::select_language(settings.config.language);
    apply_config(
        app,
        &settings.config,
        &settings.feeds,
        settings.system_theme,
        settings.lock_screen_integration,
    );
}

pub(crate) fn apply_favorite_optimistic(app: &MainWindow, id: &str, favorite: bool) {
    app.set_pending_clean_cache(false);
    if id.is_empty() {
        return;
    }

    update_preview_items(app, |item| {
        if item.id != id || item.favorite == favorite {
            return false;
        }
        item.favorite = favorite;
        true
    });
    update_model_favorite(&app.get_wallpapers(), id, favorite);
}

pub(crate) fn release_window_images(app: &MainWindow) {
    app.set_preview_frame(Default::default());
    release_list_thumbnails(app);
}

pub(crate) fn release_list_thumbnails(app: &MainWindow) {
    update_preview_items(app, |item| {
        if !item.thumbnail_ready {
            return false;
        }
        item.thumbnail = Image::default();
        item.thumbnail_ready = false;
        true
    });
    clear_model_thumbnails(&app.get_wallpapers());
}

pub(crate) fn update_preview_items(app: &MainWindow, update: impl Fn(&mut WallpaperItem) -> bool) {
    let mut current = app.get_current_wallpaper();
    if update(&mut current) {
        app.set_current_wallpaper(current);
    }
    let mut selected = app.get_selected_wallpaper();
    if update(&mut selected) {
        app.set_selected_wallpaper(selected);
    }
}

fn update_model_favorite(model: &ModelRc<WallpaperItem>, id: &str, favorite: bool) {
    if let Some((row, mut item)) = model.iter().enumerate().find(|(_, item)| item.id == id)
        && item.favorite != favorite
    {
        item.favorite = favorite;
        model.set_row_data(row, item);
    }
}

fn apply_config(
    app: &MainWindow,
    config: &AppConfig,
    feeds: &FeedStatuses,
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
    app.set_change_mode(match config.change_mode {
        ChangeMode::CurrentDesktop => crate::WallpaperPolicy::Desktop,
        ChangeMode::Daily => crate::WallpaperPolicy::Daily,
        ChangeMode::RandomLibrary => crate::WallpaperPolicy::Library,
        ChangeMode::RandomFavorites => crate::WallpaperPolicy::Favorites,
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
    app.set_history_days(i32::from(config.history_days));
    app.set_image_quality(config.image_quality.code().into());
    apply_provider_options(app, config, feeds);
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

fn apply_provider_options(app: &MainWindow, config: &AppConfig, feeds: &FeedStatuses) {
    let options = Provider::available()
        .map(|source| crate::ProviderOption {
            code: source.code().into(),
            sync: config.sync_providers.contains(&source),
            rotate: config.rotation_providers.contains(&source),
            proxy: config.proxy_providers.contains(&source),
            status: match feeds.get(&source) {
                Some(FeedStatus::Syncing) => crate::SourceStatus::Syncing,
                Some(FeedStatus::NoMatch) => crate::SourceStatus::NoMatch,
                Some(FeedStatus::TimedOut) => crate::SourceStatus::Timeout,
                Some(FeedStatus::Failed) => crate::SourceStatus::Failed,
                Some(FeedStatus::Ready) => crate::SourceStatus::Ready,
                None => crate::SourceStatus::Idle,
            },
        })
        .collect::<Vec<_>>();
    app.set_sources_syncing(
        options
            .iter()
            .any(|row| row.sync && row.status == crate::SourceStatus::Syncing),
    );
    app.set_rotation_available(options.iter().any(|row| row.rotate));
    app.set_source_proxy_required(!config.proxy_providers.is_empty());
    if app
        .get_provider_options()
        .iter()
        .ne(options.iter().cloned())
    {
        app.set_provider_options(ModelRc::new(VecModel::from(options)));
    }
    let labels = config
        .online_providers()
        .map(|source| {
            app.global::<crate::I18n>()
                .invoke_provider_name(source.code().into())
        })
        .collect::<Vec<_>>();
    if app.get_daily_options().iter().ne(labels.iter().cloned()) {
        app.set_daily_options(ModelRc::new(VecModel::from(labels)));
    }
    let index = config
        .online_providers()
        .position(|p| p == config.daily_provider);
    app.set_daily_index(index.map_or(-1, |i| i as i32));
}

fn apply_library_sources(app: &MainWindow, items: &[PreparedWallpaperItem]) {
    let providers: std::collections::BTreeSet<_> = items.iter().map(|item| item.provider).collect();
    let codes: Vec<SharedString> = std::iter::once(SharedString::default())
        .chain(providers.into_iter().map(|p| p.code().into()))
        .collect();
    let labels: Vec<_> = codes
        .iter()
        .map(|code| {
            app.global::<crate::I18n>()
                .invoke_short_provider_name(code.clone())
        })
        .collect();
    let old = app.get_library_sources();
    if old.codes.iter().eq(codes.iter().cloned()) && old.labels.iter().eq(labels.iter().cloned()) {
        return;
    }
    // The menu order can change after a sync. Keep the source, not its old index.
    let selected = app.get_library_provider();
    let index = if codes.len() > 2 {
        codes.iter().position(|code| *code == selected).unwrap_or(0)
    } else {
        0
    };
    app.set_library_sources(crate::LibrarySources {
        codes: ModelRc::new(VecModel::from(codes)),
        labels: ModelRc::new(VecModel::from(labels)),
    });
    app.set_library_source_index(index as i32);
}

fn favorite_view(items: ModelRc<WallpaperItem>) -> ModelRc<WallpaperItem> {
    ModelRc::new(items.filter(|item| item.favorite))
}

fn apply_wallpaper_model(app: &MainWindow, items: Vec<WallpaperItem>) {
    if !update_model_rows(&app.get_wallpapers(), &items) {
        let model = ModelRc::new(VecModel::from(items));
        app.set_favorite_wallpapers(favorite_view(model.clone()));
        app.set_wallpapers(model);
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
        && current.provider == next.provider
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

fn reconcile_selection(app: &MainWindow, items: &[WallpaperItem]) {
    let selected = app.get_selected_wallpaper();
    if selected.id.is_empty() {
        return;
    }
    match items.iter().find(|item| item.id == selected.id) {
        Some(item) if !same_wallpaper_item(&selected, item) => {
            app.set_selected_wallpaper(item.clone())
        }
        None => app.set_selected_wallpaper(WallpaperItem::default()),
        _ => {}
    }
}

fn prepare_wallpaper_item(wallpaper: &Wallpaper, zone: &TimeZone) -> PreparedWallpaperItem {
    let preview_path_text = wallpaper
        .thumbnail_path
        .as_deref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let id = wallpaper.id.to_string();

    let metadata = &wallpaper.spotlight;
    let (title, scene, description, credit, info_url) = match wallpaper.provider {
        Provider::Commons | Provider::NasaEarth | Provider::NasaApod => (
            wallpaper.display_title().to_owned(),
            None,
            metadata.caption.as_deref(),
            metadata.copyright.as_deref(),
            metadata.info_url.as_deref(),
        ),
        _ => {
            // Microsoft's byline can be embedded in either the scene or the caption.
            let (scene, credit) =
                bing_information(metadata.copyright.as_deref().unwrap_or_default());
            let (description, inline_credit) =
                bing_information(metadata.caption.as_deref().unwrap_or_default());
            (
                ui_wallpaper_title(wallpaper, description),
                english_visible_text(scene),
                english_visible_text(description),
                credit.or(inline_credit),
                english_info_url(metadata.info_url.as_deref()),
            )
        }
    };
    let distinct = |value: &&str| !value.eq_ignore_ascii_case(&title);
    let description = description.filter(distinct);
    let caption = scene.filter(distinct).or(description).unwrap_or_default();
    let credit = credit.filter(distinct).unwrap_or_default();
    let description = description
        .filter(|text| !text.eq_ignore_ascii_case(caption))
        .unwrap_or_default();
    // NASA publishes calendar dates stored as UTC midnight, not local download times.
    let (date, detail_date) = match wallpaper.provider {
        Provider::NasaEarth | Provider::NasaApod => {
            let date = TimeZone::UTC
                .to_datetime(wallpaper.discovered_at)
                .date()
                .to_string();
            (date.clone(), date)
        }
        _ => {
            let seen = zone.to_datetime(wallpaper.seen_at());
            (
                seen.date().to_string(),
                seen.strftime("%Y-%m-%d %H:%M").to_string(),
            )
        }
    };
    let search_text = [
        Some(title.as_str()),
        Some(caption),
        Some(date.as_str()),
        Some(match wallpaper.provider {
            Provider::Bing => "Bing",
            Provider::Commons => "Wikimedia Commons",
            Provider::NasaEarth => "NASA Earth Observatory",
            Provider::NasaApod => "NASA APOD Astronomy Picture of the Day",
            Provider::Spotlight => "Windows Spotlight",
            Provider::Local => "Local",
        }),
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
        provider: wallpaper.provider,
        search_text,
        id,
        title,
        list_subtitle: format!("{}×{} · {date}", wallpaper.width, wallpaper.height),
        caption: caption.to_owned(),
        credit: credit.to_owned(),
        description: description.to_owned(),
        details: format!("{} x {} | {detail_date}", wallpaper.width, wallpaper.height),
        sync_timestamp: wallpaper
            .last_synced_at
            .map(|t| format_timestamp(t, zone.clone())),
        image_path: wallpaper.best_image_path().to_string_lossy().into_owned(),
        info_url: info_url.unwrap_or_default().to_string(),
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
        provider: wallpaper.provider.code().into(),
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

fn image_has_pixels(image: &Image) -> bool {
    let size = image.size();
    size.width > 0 && size.height > 0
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
    (config, feeds): (&AppConfig, &FeedStatuses),
    system_theme: SystemTheme,
    lock_screen_integration: LockScreenIntegration,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_config(config, &mut hasher);
    feeds.hash(&mut hasher);
    hash_system_theme(system_theme, &mut hasher);
    lock_screen_integration.hash(&mut hasher);
    current.hash(&mut hasher);
    wallpapers.hash(&mut hasher);
    hasher.finish()
}

fn hash_config(config: &AppConfig, hasher: &mut DefaultHasher) {
    config.auto_sync_lock_screen.hash(hasher);
    config.caption_language.hash(hasher);
    config.history_days.hash(hasher);
    config.image_quality.hash(hasher);
    config.sync_providers.hash(hasher);
    config.rotation_providers.hash(hasher);
    config.proxy_providers.hash(hasher);
    config.daily_provider.hash(hasher);
    hash_change_mode(config.change_mode, hasher);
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

fn hash_change_mode(source: ChangeMode, hasher: &mut DefaultHasher) {
    match source {
        ChangeMode::Daily => 3,
        ChangeMode::CurrentDesktop => 0_u8,
        ChangeMode::RandomLibrary => 1,
        ChangeMode::RandomFavorites => 2,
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
        WallpaperItem, favorite_view, format_timestamp, prepare_wallpaper_item,
        restore_cached_thumbnails, same_wallpaper_item, update_model_favorite,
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
            provider: crate::core::Provider::Bing,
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
    fn commons_keeps_original_text_and_credits_separate_from_the_searchable_source() {
        let mut wallpaper = wallpaper_with_metadata(SpotlightMetadata {
            title: Some("湖光山色".into()),
            caption: Some("日出时的湖面".into()),
            copyright: Some("A. Example · CC BY 4.0".into()),
            info_url: Some("https://commons.wikimedia.org/wiki/File:湖光山色.jpg".into()),
            ..Default::default()
        });
        wallpaper.provider = crate::core::Provider::Commons;
        let item = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert_eq!(item.title, "湖光山色");
        assert_eq!(item.caption, "日出时的湖面");
        assert_eq!(item.credit, "A. Example · CC BY 4.0");
        assert!(item.info_url.ends_with("湖光山色.jpg"));
        assert!(item.search_text.contains("wikimedia commons"));
        wallpaper.provider = crate::core::Provider::NasaApod;
        let item = prepare_wallpaper_item(&wallpaper, &TimeZone::UTC);
        assert!(item.search_text.contains("nasa apod"));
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
    fn nasa_fallback_displays_its_publication_day_in_any_time_zone() {
        let mut wallpaper = wallpaper_with_metadata(Default::default());
        wallpaper.last_seen_at = Some("2026-12-24T01:00:00Z".parse().unwrap());
        for provider in [
            crate::core::Provider::NasaEarth,
            crate::core::Provider::NasaApod,
        ] {
            wallpaper.provider = provider;
            for zone in ["America/Los_Angeles", "Asia/Shanghai"] {
                let item = prepare_wallpaper_item(&wallpaper, &TimeZone::get(zone).unwrap());
                assert_eq!(item.list_subtitle, "1920×1080 · 2026-12-01");
                assert_eq!(item.details, "1920 x 1080 | 2026-12-01");
                assert!(item.search_text.contains("2026-12-01"));
            }
        }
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
            provider: crate::core::Provider::Bing,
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
    fn favorite_view_follows_insert_remove_and_reordering_in_place() {
        let mut first = wallpaper_item("first");
        first.favorite = true;
        let middle = wallpaper_item("middle");
        let mut last = wallpaper_item("last");
        last.favorite = true;
        let model = ModelRc::new(VecModel::from(vec![first, middle, last]));
        let favorites = favorite_view(model.clone());
        assert_eq!(model_ids(&favorites), ["first", "last"]);
        update_model_favorite(&model, "middle", true);
        assert_eq!(model_ids(&favorites), ["first", "middle", "last"]);
        update_model_favorite(&model, "middle", false);
        assert_eq!(model_ids(&favorites), ["first", "last"]);
        super::update_model_rows(
            &model,
            &[
                model.row_data(2).unwrap(),
                model.row_data(1).unwrap(),
                model.row_data(0).unwrap(),
            ],
        );
        assert_eq!(model_ids(&favorites), ["last", "first"]);
    }

    #[test]
    fn favorite_thumbnail_writes_through_to_the_library() {
        let mut favorite = wallpaper_item("second");
        favorite.favorite = true;
        let model = ModelRc::new(VecModel::from(vec![wallpaper_item("first"), favorite]));
        let favorites = favorite_view(model.clone());
        let mut updated = favorites.row_data(0).unwrap();
        updated.thumbnail = test_image();
        updated.thumbnail_ready = true;
        favorites.set_row_data(0, updated);
        assert!(model.row_data(1).unwrap().thumbnail_ready);
        assert!(!model.row_data(0).unwrap().thumbnail_ready);
    }

    fn wallpaper_item(id: &str) -> WallpaperItem {
        wallpaper_item_with_paths("image.jpg", "preview.jpg").with_id(id)
    }

    fn wallpaper_item_with_paths(image_path: &str, preview_path: &str) -> WallpaperItem {
        WallpaperItem {
            id: "id".into(),
            provider: "bing".into(),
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
