mod thumbnail_loader;
use thumbnail_loader::ListThumbnailLoader;

use std::{
    ops::Range,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use slint::{ComponentHandle, Weak};
use slint::{Model, ModelRc};

use crate::{
    MainWindow, WallpaperItem,
    bridge::{PreparedSnapshot, prepare_snapshot},
    command::Command,
    diagnostics::{self, Metric},
    image_cache,
    preview_image::{DecodedPreviewImage, decode_display_image},
    worker::{CommandFailure, SettingsSnapshot, WorkerEvent},
};

const IMAGE_THREAD_STACK_SIZE: usize = 512 * 1024;
const IMAGE_RESULT_RETRY_DELAY: Duration = Duration::from_millis(32);
const IMAGE_RESULT_RETRIES: u8 = 8;
const WORKER_EVENT_APPLY_RETRY_DELAY: Duration = Duration::from_millis(32);
const WORKER_EVENT_APPLY_RETRIES: u8 = 16;
const ACTION_FEEDBACK_DURATION: Duration = Duration::from_millis(2400);

static CURRENT_PREVIEW_LOADER: OnceLock<CurrentPreviewLoader> = OnceLock::new();
static LIST_THUMBNAIL_LOADER: OnceLock<ListThumbnailLoader> = OnceLock::new();
static WINDOW_ACCEPTS_IMAGE_WORK: AtomicBool = AtomicBool::new(true);
static ACTION_FEEDBACK_GENERATION: AtomicU64 = AtomicU64::new(0);
static SETTINGS_FEEDBACK_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default)]
pub(crate) struct UiSink {
    current: Arc<Mutex<Option<Weak<MainWindow>>>>,
}

impl UiSink {
    pub(crate) fn set_current(&self, app: &MainWindow) {
        match self.current.lock() {
            Ok(mut current) => {
                *current = Some(app.as_weak());
            }
            Err(error) => {
                tracing::warn!(%error, "ui sink was poisoned while setting current window");
            }
        }
    }

    pub(crate) fn clear_current(&self) {
        match self.current.lock() {
            Ok(mut current) => {
                *current = None;
            }
            Err(error) => {
                tracing::warn!(%error, "ui sink was poisoned while clearing current window");
            }
        }
    }

    pub(crate) fn current(&self) -> Option<Weak<MainWindow>> {
        self.current.lock().ok().and_then(|current| current.clone())
    }
}

#[derive(Clone)]
struct ImageLoadRequest {
    id: String,
    path: PathBuf,
    path_text: String,
    row: Option<usize>,
}

#[derive(Clone)]
struct CurrentPreviewLoader {
    state: Arc<CurrentPreviewLoaderState>,
}

struct CurrentPreviewLoaderState {
    pending: Mutex<Option<CurrentPreviewLoad>>,
    active_request: Mutex<Option<CurrentPreviewRequestKey>>,
    changed: Condvar,
    generation: AtomicU64,
}

struct CurrentPreviewLoad {
    ui: Weak<MainWindow>,
    request: ImageLoadRequest,
    key: CurrentPreviewRequestKey,
    generation: u64,
}

#[derive(Clone, Eq, PartialEq)]
struct CurrentPreviewRequestKey {
    id: String,
    path_text: String,
}

struct ReadyThumbnail {
    id: String,
    preview_path: String,
    row: Option<usize>,
    image: slint::Image,
}

struct ReadyCurrentPreview {
    image: DecodedPreviewImage,
    thumbnail: Option<DecodedPreviewImage>,
}

struct ThumbnailWork {
    ready: Vec<ReadyThumbnail>,
    requests: Vec<ImageLoadRequest>,
}

pub(crate) enum PreparedWorkerEvent {
    AutoSyncIdle,
    ConfirmHistoryLimit { limit: u16, count: usize },
    ConfigUpdated(String, SettingsSnapshot),
    OpenedPath(String),
    Snapshot(Arc<PreparedSnapshot>),
    SnapshotUnchanged,
    Synced(crate::core::SyncReport, Arc<PreparedSnapshot>),
    FavoriteUpdated(crate::core::FavoriteUpdate, Arc<PreparedSnapshot>),
    SettingsUpdated(String, Arc<PreparedSnapshot>),
    Failed(CommandFailure),
}

impl PreparedWorkerEvent {
    pub(crate) fn has_snapshot(&self) -> bool {
        matches!(
            self,
            Self::Snapshot(_)
                | Self::Synced(_, _)
                | Self::FavoriteUpdated(_, _)
                | Self::SettingsUpdated(_, _)
        )
    }

    fn language(&self) -> Option<crate::core::LanguageMode> {
        match self {
            Self::ConfigUpdated(_, settings) => Some(settings.config.language),
            Self::Snapshot(snapshot)
            | Self::Synced(_, snapshot)
            | Self::FavoriteUpdated(_, snapshot)
            | Self::SettingsUpdated(_, snapshot) => Some(snapshot.config.language),
            Self::AutoSyncIdle
            | Self::ConfirmHistoryLimit { .. }
            | Self::OpenedPath(_)
            | Self::SnapshotUnchanged
            | Self::Failed(_) => None,
        }
    }
}

impl CurrentPreviewLoader {
    fn start() -> Self {
        let state = Arc::new(CurrentPreviewLoaderState {
            pending: Mutex::new(None),
            active_request: Mutex::new(None),
            changed: Condvar::new(),
            generation: AtomicU64::new(0),
        });

        let loader_state = Arc::clone(&state);
        if let Err(error) = thread::Builder::new()
            .name("spotlit-current-preview-loader".to_string())
            .stack_size(IMAGE_THREAD_STACK_SIZE)
            .spawn(move || {
                run_current_preview_loader(loader_state);
            })
        {
            tracing::warn!(%error, "failed to spawn current preview loader");
        }

        Self { state }
    }

    fn queue(&self, ui: Weak<MainWindow>, request: ImageLoadRequest) {
        let key = CurrentPreviewRequestKey::from_request(&request);
        if self.remember_request(key.clone()) {
            return;
        }

        let generation = self.state.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let load = CurrentPreviewLoad {
            ui,
            request,
            key,
            generation,
        };

        match self.state.pending.lock() {
            Ok(mut pending) => {
                *pending = Some(load);
                self.state.changed.notify_one();
            }
            Err(error) => {
                tracing::warn!(%error, "current preview loader queue was poisoned");
            }
        }
    }

    fn remember_request(&self, key: CurrentPreviewRequestKey) -> bool {
        match self.state.active_request.lock() {
            Ok(mut active_request) => {
                if active_request.as_ref() == Some(&key) {
                    return true;
                }

                *active_request = Some(key);
                false
            }
            Err(error) => {
                tracing::warn!(%error, "current preview request cache was poisoned");
                false
            }
        }
    }

    fn cancel_pending(&self) {
        self.state.generation.fetch_add(1, Ordering::AcqRel);

        match self.state.pending.lock() {
            Ok(mut pending) => {
                *pending = None;
            }
            Err(error) => {
                tracing::warn!(%error, "current preview loader queue was poisoned");
            }
        }

        match self.state.active_request.lock() {
            Ok(mut active_request) => {
                *active_request = None;
            }
            Err(error) => {
                tracing::warn!(%error, "current preview request cache was poisoned");
            }
        }

        self.state.changed.notify_all();
    }
}

impl CurrentPreviewRequestKey {
    fn from_request(request: &ImageLoadRequest) -> Self {
        Self {
            id: request.id.clone(),
            path_text: request.path_text.clone(),
        }
    }
}

pub(crate) fn prepare_worker_event(event: WorkerEvent) -> PreparedWorkerEvent {
    match event {
        WorkerEvent::AutoSyncIdle => PreparedWorkerEvent::AutoSyncIdle,
        WorkerEvent::ConfirmHistoryLimit { limit, count } => {
            PreparedWorkerEvent::ConfirmHistoryLimit { limit, count }
        }
        WorkerEvent::ConfigUpdated(message, settings) => {
            PreparedWorkerEvent::ConfigUpdated(message, settings)
        }
        WorkerEvent::OpenedPath(message) => PreparedWorkerEvent::OpenedPath(message),
        WorkerEvent::Snapshot(snapshot) => {
            PreparedWorkerEvent::Snapshot(Arc::new(prepare_snapshot(snapshot)))
        }
        WorkerEvent::Synced(report, snapshot) => {
            PreparedWorkerEvent::Synced(report, Arc::new(prepare_snapshot(snapshot)))
        }
        WorkerEvent::FavoriteUpdated(update, snapshot) => {
            PreparedWorkerEvent::FavoriteUpdated(update, Arc::new(prepare_snapshot(snapshot)))
        }
        WorkerEvent::SettingsUpdated(message, snapshot) => {
            PreparedWorkerEvent::SettingsUpdated(message, Arc::new(prepare_snapshot(snapshot)))
        }
        WorkerEvent::Failed(failure) => PreparedWorkerEvent::Failed(failure),
    }
}

pub(crate) fn post_prepared_worker_event(ui: UiSink, event: PreparedWorkerEvent) {
    post_worker_event_with_retry(ui, event, WORKER_EVENT_APPLY_RETRIES);
}

fn post_worker_event_with_retry(ui: UiSink, event: PreparedWorkerEvent, retries: u8) {
    if let Err(error) = slint::invoke_from_event_loop(move || {
        if let Some(language) = event.language() {
            crate::i18n::select_language(language);
        }

        let Some(app) = ui.current().and_then(|ui| ui.upgrade()) else {
            return;
        };

        if should_defer_worker_event(&app, &event, retries) {
            if retries > 0 {
                slint::Timer::single_shot(WORKER_EVENT_APPLY_RETRY_DELAY, move || {
                    post_worker_event_with_retry(ui, event, retries - 1);
                });
            }
            return;
        }

        apply_worker_event(&app, event);
    }) {
        tracing::warn!(%error, "failed to queue worker event on UI event loop");
    }
}

fn should_defer_worker_event(app: &MainWindow, event: &PreparedWorkerEvent, retries: u8) -> bool {
    should_defer_snapshot_event(
        event.has_snapshot(),
        window_accepts_image_work(app),
        retries,
    )
}

fn should_defer_snapshot_event(
    has_snapshot: bool,
    window_accepts_image_work: bool,
    retries: u8,
) -> bool {
    has_snapshot && !window_accepts_image_work && retries > 0
}

fn apply_worker_event(app: &MainWindow, event: PreparedWorkerEvent) {
    let has_snapshot = event.has_snapshot();
    match event {
        PreparedWorkerEvent::AutoSyncIdle => {}
        PreparedWorkerEvent::ConfirmHistoryLimit { limit, count } => {
            app.set_settings_save_pending(false);
            app.invoke_settings_feedback_cleared();
            app.set_history_change(crate::HistoryLimitChange {
                limit: limit.into(),
                count: i32::try_from(count).unwrap_or(i32::MAX),
            });
        }
        PreparedWorkerEvent::ConfigUpdated(message, settings) => {
            tracing::debug!(%message, "worker updated configuration");
            crate::bridge::apply_settings(app, settings);
            app.set_settings_save_pending(false);
            show_config_updated_feedback(app, message);
        }
        PreparedWorkerEvent::OpenedPath(message) => {
            tracing::debug!(%message, "worker opened path");
            clear_import_pending_after_opened_path(app, &message);
            clear_external_action_after_opened_path(app, &message);
            if should_show_opened_path_feedback(&message) {
                show_opened_path_feedback(app, message);
            }
        }
        PreparedWorkerEvent::Failed(failure) => {
            tracing::warn!(
                command = failure.command.name(),
                message = %failure.message,
                "worker command failed"
            );
            apply_command_failure(app, failure);
        }
        PreparedWorkerEvent::Snapshot(snapshot) => {
            let refresh_pending = app.get_refresh_pending();
            crate::bridge::apply_prepared_snapshot(app, &snapshot);
            app.set_refresh_pending(false);
            if refresh_pending {
                show_action_feedback(app, "Library refreshed");
            }
        }
        PreparedWorkerEvent::SnapshotUnchanged => {
            if app.get_refresh_pending() {
                app.set_refresh_pending(false);
                show_action_feedback(app, "Library up to date");
            }
        }
        PreparedWorkerEvent::Synced(report, snapshot) => {
            tracing::debug!(
                id = %report.id,
                image_path = %report.image_path.display(),
                synced_at = %report.synced_at,
                "worker applied wallpaper"
            );
            crate::bridge::apply_prepared_snapshot(app, &snapshot);
            app.set_sync_pending(false);
            app.set_sync_pending_id("".into());
            show_action_feedback(app, "Wallpaper applied");
        }
        PreparedWorkerEvent::FavoriteUpdated(update, snapshot) => {
            let feedback = favorite_feedback(update.favorite);
            tracing::debug!(
                id = %update.id,
                favorite = update.favorite,
                "worker updated favorite"
            );
            crate::bridge::apply_prepared_snapshot(app, &snapshot);
            clear_favorite_pending(app, update.id.as_str());
            show_action_feedback(app, feedback);
        }
        PreparedWorkerEvent::SettingsUpdated(message, snapshot) => {
            tracing::debug!(%message, "worker updated settings");
            crate::bridge::apply_prepared_snapshot(app, &snapshot);
            let message = message
                .strip_prefix("Imported ")
                .and_then(|id| snapshot.wallpapers.iter().find(|item| item.id == id))
                .map_or(message, |item| format!("Imported {}", item.title));
            clear_import_pending_after_settings_update(app, &message);
            clear_clean_cache_pending_after_settings_update(app, &message);
            clear_removing_wallpaper_after_settings_update(app, &message);
            clear_settings_save_pending_after_settings_update(app, &message);
            show_settings_update_feedback(app, &message);
        }
    }

    if has_snapshot {
        diagnostics::mark_since_start(Metric::FirstSnapshot);
    }

    if has_snapshot && window_accepts_image_work(app) {
        request_snapshot_images(app);
        request_list_thumbnails(app);
    }

    diagnostics::apply_to_ui(app);
}

pub(crate) fn show_action_feedback(app: &MainWindow, message: impl Into<slint::SharedString>) {
    let message = message.into();
    let message = crate::i18n::message(app, message.as_str());
    let generation = ACTION_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    app.set_action_feedback_text(message.clone());

    let ui = app.as_weak();
    slint::Timer::single_shot(ACTION_FEEDBACK_DURATION, move || {
        if ACTION_FEEDBACK_GENERATION.load(Ordering::Acquire) != generation {
            return;
        }

        let Some(app) = ui.upgrade() else {
            return;
        };

        if app.get_action_feedback_text() == message {
            app.set_action_feedback_text("".into());
        }
    });
}

pub(crate) fn set_action_feedback_status(
    app: &MainWindow,
    message: impl Into<slint::SharedString>,
) {
    ACTION_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel);
    let message = message.into();
    app.set_action_feedback_text(crate::i18n::message(app, message.as_str()));
}

pub(crate) fn clear_action_feedback(app: &MainWindow) {
    ACTION_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel);
    app.set_action_feedback_text("".into());
}

pub(crate) fn show_settings_feedback(app: &MainWindow, message: impl Into<slint::SharedString>) {
    if !app.get_show_settings() {
        return;
    }

    let message = message.into();
    let message = crate::i18n::message(app, message.as_str());
    let generation = SETTINGS_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    app.set_settings_feedback_text(message.clone());

    let ui = app.as_weak();
    slint::Timer::single_shot(ACTION_FEEDBACK_DURATION, move || {
        if SETTINGS_FEEDBACK_GENERATION.load(Ordering::Acquire) != generation {
            return;
        }

        let Some(app) = ui.upgrade() else {
            return;
        };

        if app.get_settings_feedback_text() == message {
            app.set_settings_feedback_text("".into());
        }
    });
}

pub(crate) fn set_settings_feedback_status(
    app: &MainWindow,
    message: impl Into<slint::SharedString>,
) {
    SETTINGS_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel);
    let message = message.into();
    app.set_settings_feedback_text(crate::i18n::message(app, message.as_str()));
}

pub(crate) fn clear_settings_feedback(app: &MainWindow) {
    SETTINGS_FEEDBACK_GENERATION.fetch_add(1, Ordering::AcqRel);
    app.set_settings_feedback_text("".into());
}

fn show_settings_update_feedback(app: &MainWindow, message: &str) {
    if is_quiet_settings_update(message) {
        return;
    }

    if app.get_show_settings() && is_settings_context_update(message) {
        show_settings_feedback(app, message.to_string());
        return;
    }

    clear_hidden_settings_feedback(app);
    show_action_feedback(app, message.to_string());
    show_settings_feedback(app, message.to_string());
}

fn show_config_updated_feedback(app: &MainWindow, message: String) {
    show_settings_operation_feedback(app, message);
}

fn show_opened_path_feedback(app: &MainWindow, message: String) {
    if is_settings_opened_path_message(&message) {
        show_settings_operation_feedback(app, message);
    } else {
        show_action_feedback(app, message);
    }
}

pub(crate) fn show_settings_operation_feedback(
    app: &MainWindow,
    message: impl Into<slint::SharedString>,
) {
    let message = message.into();
    if app.get_show_settings() {
        show_settings_feedback(app, message);
    } else {
        clear_hidden_settings_feedback(app);
        show_action_feedback(app, message);
    }
}

fn is_quiet_settings_update(message: &str) -> bool {
    message == "Preview cache updated"
}

fn clear_hidden_settings_feedback(app: &MainWindow) {
    if !app.get_show_settings() {
        clear_settings_feedback(app);
    }
}

fn is_settings_context_update(message: &str) -> bool {
    is_cleanup_result(message) || message.starts_with("History limit saved")
}

fn is_cleanup_result(message: &str) -> bool {
    message.starts_with("Cache cleaned:") || message == "Library changed. Review cleanup again."
}

fn clear_import_pending_after_opened_path(app: &MainWindow, message: &str) {
    if message == "Import canceled" {
        app.set_import_pending(false);
        clear_matching_action_feedback(app, "Opening import dialog");
    }
}

fn clear_external_action_after_opened_path(app: &MainWindow, message: &str) {
    app.set_external_action_pending(false);
    app.set_external_action_key("".into());
    app.set_external_action_id("".into());

    if message == "Export canceled" {
        clear_matching_action_feedback(app, "Opening export dialog");
    }
}

fn should_show_opened_path_feedback(message: &str) -> bool {
    message != "Import canceled" && message != "Export canceled"
}

fn is_settings_opened_path_message(message: &str) -> bool {
    matches!(
        message,
        "Opened data folder"
            | "Opened favorites folder"
            | "Opened logs folder"
            | "Opened Spotlit release page"
    )
}

fn clear_import_pending_after_settings_update(app: &MainWindow, message: &str) {
    if is_import_result_message(message) {
        app.set_import_pending(false);
    }
}

fn clear_clean_cache_pending_after_settings_update(app: &MainWindow, message: &str) {
    if is_cleanup_result(message) {
        app.set_clean_cache_pending(false);
    }
}

fn clear_removing_wallpaper_after_settings_update(app: &MainWindow, message: &str) {
    let Some(id) = message.strip_prefix("Removed ") else {
        return;
    };

    clear_removing_wallpaper(app, id);
}

fn clear_settings_save_pending_after_settings_update(app: &MainWindow, message: &str) {
    if is_settings_save_result_message(message) {
        app.set_settings_save_pending(false);
    }
}

fn is_import_result_message(message: &str) -> bool {
    message.starts_with("Imported ")
        || message == "Selected file is not a supported landscape wallpaper"
}

fn is_settings_save_result_message(message: &str) -> bool {
    matches!(
        message,
        "Settings saved"
            | "Wallpaper source saved"
            | "Sync interval saved"
            | "Startup setting saved"
            | "Background setting saved"
            | "Update setting saved"
            | "Update proxy saved"
            | "Language setting saved"
            | "Theme setting saved"
            | "Auto sync enabled and synced"
            | "GNOME extension installed"
            | "GNOME extension updated"
            | "GNOME extension update requires signing out"
            | "GNOME extension update pending"
            | "GNOME extension updated without signing out"
            | "GNOME extension enabled"
            | "GNOME extension disabled"
            | "Lock screen blur saved"
            | "Lock screen display saved"
            | "Wallpaper information setting saved"
    ) || message.starts_with("History limit saved")
}

fn apply_command_failure(app: &MainWindow, failure: CommandFailure) {
    match &failure.command {
        Command::ImportImage => app.set_import_pending(false),
        Command::InstallLockScreenIntegration
        | Command::SetLockScreenBlurMode(_)
        | Command::SetLockScreenDisplayMode(_)
        | Command::SetLockScreenWallpaperInfo(_)
        | Command::SetLockScreenIntegrationEnabled(_) => app.set_settings_save_pending(false),
        Command::Scan => app.set_refresh_pending(false),
        Command::SyncCurrent | Command::SyncWallpaper { .. } => {
            app.set_sync_pending(false);
            app.set_sync_pending_id("".into());
        }
        Command::CleanCache { .. } => app.set_clean_cache_pending(false),
        Command::SetFavorite { id, favorite } => {
            clear_favorite_pending(app, id);
            crate::bridge::apply_favorite_optimistic(app, id, !*favorite);
        }
        Command::RemoveWallpaper { id } => clear_removing_wallpaper(app, id),
        Command::ExportWallpaper { .. }
        | Command::OpenDataFolder
        | Command::OpenFavoritesFolder
        | Command::OpenLogsFolder
        | Command::OpenReleasePage
        | Command::OpenWallpaperInfo { .. }
        | Command::RevealCurrentImage
        | Command::RevealWallpaper { .. } => {
            app.set_external_action_pending(false);
            app.set_external_action_key("".into());
            app.set_external_action_id("".into());
        }
        Command::SetAutoSync(_)
        | Command::SetAutomaticUpdateChecks(_)
        | Command::SetUpdateProxy { .. }
        | Command::SetHistoryLimit { .. }
        | Command::SetKeepRunningInBackground(_)
        | Command::SetLanguage(_)
        | Command::SetCaptionLanguage(_)
        | Command::SetBingHistoryDays(_)
        | Command::SetBingQuality(_)
        | Command::SetWallpaperSource(_)
        | Command::SetStartAtLogin(_)
        | Command::SetSyncInterval(_)
        | Command::SetTheme(_) => app.set_settings_save_pending(false),
        Command::AutoSyncTick
        | Command::RefreshSources
        | Command::LoadSnapshot
        | Command::WarmThumbnails => {}
    }

    show_command_failure_feedback(app, &failure.command, &failure.message);
}

fn clear_matching_action_feedback(app: &MainWindow, message: &str) {
    if app.get_action_feedback_text() == crate::i18n::message(app, message) {
        clear_action_feedback(app);
    }
}

fn clear_removing_wallpaper(app: &MainWindow, id: &str) {
    if app.get_removing_wallpaper_id().as_str() == id {
        app.set_removing_wallpaper_id("".into());
    }
}

fn clear_favorite_pending(app: &MainWindow, id: &str) {
    if app.get_favorite_pending_id().as_str() == id {
        app.set_favorite_pending_id("".into());
    }
}

fn failure_feedback(message: &str) -> String {
    format!("Failed: {message}")
}

fn show_command_failure_feedback(app: &MainWindow, command: &Command, message: &str) {
    let feedback = failure_feedback(message);
    if app.get_show_settings() && command_belongs_to_settings_context(command) {
        show_settings_feedback(app, feedback);
        return;
    }

    clear_hidden_settings_feedback(app);
    show_action_feedback(app, feedback.clone());
    show_settings_feedback(app, feedback);
}

fn command_belongs_to_settings_context(command: &Command) -> bool {
    matches!(
        command,
        Command::CleanCache { .. }
            | Command::OpenDataFolder
            | Command::OpenFavoritesFolder
            | Command::OpenLogsFolder
            | Command::OpenReleasePage
            | Command::SetAutoSync(_)
            | Command::SetAutomaticUpdateChecks(_)
            | Command::SetUpdateProxy { .. }
            | Command::InstallLockScreenIntegration
            | Command::SetHistoryLimit { .. }
            | Command::SetKeepRunningInBackground(_)
            | Command::SetLanguage(_)
            | Command::SetLockScreenBlurMode(_)
            | Command::SetLockScreenDisplayMode(_)
            | Command::SetLockScreenWallpaperInfo(_)
            | Command::SetLockScreenIntegrationEnabled(_)
            | Command::SetCaptionLanguage(_)
            | Command::SetBingHistoryDays(_)
            | Command::SetBingQuality(_)
            | Command::SetWallpaperSource(_)
            | Command::SetStartAtLogin(_)
            | Command::SetSyncInterval(_)
            | Command::SetTheme(_)
    )
}

fn favorite_feedback(favorite: bool) -> &'static str {
    if favorite {
        "Added to favorites"
    } else {
        "Removed from favorites"
    }
}

pub(crate) fn request_visible_images(app: &MainWindow) {
    if !window_accepts_image_work(app) {
        return;
    }

    request_snapshot_images(app);
    request_list_thumbnails(app);
}

fn request_snapshot_images(app: &MainWindow) {
    if !app.get_current_preview_failed()
        && let Some(request) = current_preview_request_from_ui(app)
        && app.get_current_preview_path().as_str() != request.path_text
    {
        spawn_current_preview_loader(app.as_weak(), request);
    }
    if app.get_has_selection()
        && app.get_selected_preview_path().is_empty()
        && !app.get_selected_preview_failed()
    {
        app.invoke_preview_load_requested();
    }
}

pub(crate) fn retry_current_preview(app: &MainWindow) {
    if app.get_current_preview_failed()
        && let Some(request) = current_preview_request_from_ui(app)
    {
        app.set_current_preview_failed(false);
        spawn_current_preview_loader(app.as_weak(), request);
    }
}

pub(crate) fn set_window_accepts_image_work(accepts: bool) {
    WINDOW_ACCEPTS_IMAGE_WORK.store(accepts, Ordering::Release);
}

pub(crate) fn suspend_image_work() {
    set_window_accepts_image_work(false);
    if let Some(loader) = CURRENT_PREVIEW_LOADER.get() {
        loader.cancel_pending();
    }
    if let Some(loader) = LIST_THUMBNAIL_LOADER.get() {
        loader.cancel_pending();
    }
    image_cache::release_decoded_images();
}

pub(crate) fn window_accepts_image_work(app: &MainWindow) -> bool {
    WINDOW_ACCEPTS_IMAGE_WORK.load(Ordering::Acquire)
        && app.window().is_visible()
        && !app.window().is_minimized()
}

fn current_preview_request_from_ui(app: &MainWindow) -> Option<ImageLoadRequest> {
    if !app.get_has_current() {
        return None;
    }

    image_load_request_from_text(
        app.get_current_id().to_string(),
        app.get_current_preview_source_path().as_str(),
    )
}

fn image_load_request_from_text(id: String, path: &str) -> Option<ImageLoadRequest> {
    if id.is_empty() || path.is_empty() {
        return None;
    }

    Some(ImageLoadRequest {
        id,
        path: PathBuf::from(path),
        path_text: path.to_string(),
        row: None,
    })
}

fn spawn_current_preview_loader(ui: Weak<MainWindow>, request: ImageLoadRequest) {
    current_preview_loader().queue(ui, request);
}

fn current_preview_loader() -> &'static CurrentPreviewLoader {
    CURRENT_PREVIEW_LOADER.get_or_init(CurrentPreviewLoader::start)
}

pub(crate) fn thumbnail_viewport_changed(app: &MainWindow, previous: &crate::LibraryViewport) {
    if !window_accepts_image_work(app) {
        return;
    }
    request_list_thumbnails_in_direction(app, app.get_library_viewport().first < previous.first);
}

fn request_list_thumbnails(app: &MainWindow) {
    request_list_thumbnails_in_direction(app, false);
}

fn request_list_thumbnails_in_direction(app: &MainWindow, upwards: bool) {
    let model = app.get_library_items();
    let viewport = app.get_library_viewport();
    let len = model.row_count();
    image_cache::pin_visible_thumbnails(
        viewport
            .visible_rows(len)
            .filter_map(|row| {
                let item = model.row_data(row)?;
                (!item.preview_path.is_empty()).then(|| item.preview_path.to_string())
            })
            .collect(),
    );
    let work = list_thumbnail_work(&model, viewport.thumbnail_rows(len, upwards));
    apply_ready_thumbnail_batch(app, work.ready);
    if !work.requests.is_empty() {
        list_thumbnail_loader().queue(app.as_weak(), work.requests);
    } else if let Some(loader) = LIST_THUMBNAIL_LOADER.get() {
        loader.queue(app.as_weak(), Vec::new());
    }
}

fn list_thumbnail_loader() -> &'static ListThumbnailLoader {
    LIST_THUMBNAIL_LOADER.get_or_init(ListThumbnailLoader::start)
}

fn list_thumbnail_work(
    model: &ModelRc<WallpaperItem>,
    rows: impl IntoIterator<Item = usize>,
) -> ThumbnailWork {
    let mut ready = Vec::new();
    let mut requests = Vec::new();

    for row in rows {
        let Some(item) = model.row_data(row) else {
            continue;
        };

        if item.preview_path.is_empty() {
            continue;
        }
        if let Some(image) = image_cache::list_thumbnail(item.preview_path.as_str()) {
            if item.thumbnail_ready {
                continue;
            }
            ready.push(ReadyThumbnail {
                id: item.id.to_string(),
                preview_path: item.preview_path.to_string(),
                row: Some(row),
                image,
            });
            continue;
        }

        requests.push(image_load_request_from_item(&item, row));
    }

    ThumbnailWork { ready, requests }
}

fn image_load_request_from_item(item: &WallpaperItem, row: usize) -> ImageLoadRequest {
    ImageLoadRequest {
        id: item.id.to_string(),
        path: PathBuf::from(item.preview_path.as_str()),
        path_text: item.preview_path.to_string(),
        row: Some(row),
    }
}

fn run_current_preview_loader(state: Arc<CurrentPreviewLoaderState>) {
    loop {
        let mut pending = match state.pending.lock() {
            Ok(pending) => pending,
            Err(error) => {
                tracing::warn!(%error, "current preview loader queue was poisoned");
                return;
            }
        };

        while pending.is_none() {
            pending = match state.changed.wait(pending) {
                Ok(pending) => pending,
                Err(error) => {
                    tracing::warn!(%error, "current preview loader wait failed");
                    return;
                }
            };
        }

        let Some(load) = pending.take() else {
            continue;
        };
        drop(pending);

        if state.generation.load(Ordering::Acquire) != load.generation {
            clear_current_preview_request(&state, &load.key);
            continue;
        }

        let started_at = Instant::now();
        let ready = decode_display_image(&load.request.path).map(|image| {
            let thumbnail = image.thumbnail_copy();
            diagnostics::record(Metric::CurrentPreview, started_at.elapsed());
            ReadyCurrentPreview { image, thumbnail }
        });
        if ready.is_none() {
            tracing::warn!(
                id = %load.request.id,
                path = %load.request.path.display(),
                "failed to decode current preview"
            );
        }
        if state.generation.load(Ordering::Acquire) != load.generation {
            clear_current_preview_request(&state, &load.key);
            continue;
        }
        post_current_preview(
            Arc::clone(&state),
            load.ui,
            load.generation,
            load.key,
            ready,
            IMAGE_RESULT_RETRIES,
        );
    }
}

fn post_current_preview(
    loader_state: Arc<CurrentPreviewLoaderState>,
    ui: Weak<MainWindow>,
    generation: u64,
    key: CurrentPreviewRequestKey,
    ready: Option<ReadyCurrentPreview>,
    retries: u8,
) {
    if let Err(error) = slint::invoke_from_event_loop(move || {
        if loader_state.generation.load(Ordering::Acquire) != generation {
            clear_current_preview_request(&loader_state, &key);
            return;
        }

        let Some(app) = ui.upgrade() else {
            clear_current_preview_request(&loader_state, &key);
            return;
        };
        if !app.window().is_visible() || app.window().is_minimized() {
            clear_current_preview_request(&loader_state, &key);
            return;
        }
        if !window_accepts_image_work(&app) {
            if retries > 0 {
                slint::Timer::single_shot(IMAGE_RESULT_RETRY_DELAY, move || {
                    post_current_preview(loader_state, ui, generation, key, ready, retries - 1);
                });
            } else {
                clear_current_preview_request(&loader_state, &key);
            }
            return;
        }

        clear_current_preview_request(&loader_state, &key);
        apply_current_preview_result(&app, key, ready);
    }) {
        tracing::warn!(%error, "failed to queue current preview on UI event loop");
    }
}

fn apply_current_preview_result(
    app: &MainWindow,
    key: CurrentPreviewRequestKey,
    ready: Option<ReadyCurrentPreview>,
) {
    if !app.get_has_current()
        || app.get_current_id().as_str() != key.id
        || app.get_current_preview_source_path().as_str() != key.path_text
    {
        return;
    }
    let selected = app.get_selected_wallpaper();
    let also_selected = app.get_has_selection()
        && selected.id.as_str() == key.id
        && crate::bridge::display_preview_source_path(&selected).as_str() == key.path_text;
    let Some(ReadyCurrentPreview { image, thumbnail }) = ready else {
        app.set_current_preview_failed(true);
        if also_selected {
            app.set_selected_preview_failed(true);
        }
        return;
    };

    let image = image.into_slint_image();
    image_cache::remember_display_preview(&key.id, &key.path_text, &image);
    crate::bridge::apply_current_preview(app, image.clone(), key.path_text.as_str().into());
    if also_selected {
        crate::bridge::apply_selected_preview(app, image, key.path_text.as_str().into());
    }

    if let Some(thumbnail) = thumbnail {
        let (thumbnail, evicted) =
            image_cache::remember_list_thumbnail(&key.path_text, thumbnail.into_slint_image());
        apply_ready_thumbnail(
            app,
            ReadyThumbnail {
                id: key.id,
                preview_path: key.path_text,
                row: None,
                image: thumbnail,
            },
        );
        release_evicted_thumbnails(app, &evicted);
    }

    diagnostics::apply_to_ui(app);
}

fn clear_current_preview_request(
    state: &CurrentPreviewLoaderState,
    key: &CurrentPreviewRequestKey,
) {
    match state.active_request.lock() {
        Ok(mut active_request) => {
            if active_request.as_ref() == Some(key) {
                *active_request = None;
            }
        }
        Err(error) => {
            tracing::warn!(%error, "current preview request cache was poisoned");
        }
    }
}

fn apply_decoded_thumbnails(
    app: &MainWindow,
    decoded: Vec<(Vec<ImageLoadRequest>, DecodedPreviewImage)>,
) {
    let mut evicted = Vec::new();
    for (requests, decoded) in decoded {
        let Some(first) = requests.first() else {
            continue;
        };
        let (image, dropped) =
            image_cache::remember_list_thumbnail(&first.path_text, decoded.into_slint_image());
        evicted.extend(dropped);
        for request in requests {
            apply_ready_thumbnail(
                app,
                ReadyThumbnail {
                    id: request.id,
                    preview_path: request.path_text,
                    row: request.row,
                    image: image.clone(),
                },
            );
        }
    }
    release_evicted_thumbnails(app, &evicted);
}

fn release_evicted_thumbnails(app: &MainWindow, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let removed: std::collections::HashSet<_> = paths
        .iter()
        .map(String::as_str)
        .filter(|p| image_cache::peek_list_thumbnail(p).is_none())
        .collect();
    let clear = |item: &mut WallpaperItem| {
        if item.thumbnail_ready && removed.contains(item.preview_path.as_str()) {
            item.thumbnail = Default::default();
            item.thumbnail_ready = false;
            true
        } else {
            false
        }
    };
    for model in [app.get_wallpapers(), app.get_favorite_wallpapers()] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row)
                && clear(&mut item)
            {
                model.set_row_data(row, item);
            }
        }
    }
    let mut selected = app.get_selected_wallpaper();
    if clear(&mut selected) {
        app.set_selected_wallpaper(selected);
    }
}

fn apply_ready_thumbnail_batch(app: &MainWindow, thumbnails: Vec<ReadyThumbnail>) {
    for thumbnail in thumbnails {
        apply_ready_thumbnail(app, thumbnail);
    }
}

fn apply_ready_thumbnail(app: &MainWindow, thumbnail: ReadyThumbnail) {
    let ReadyThumbnail {
        id,
        preview_path,
        row,
        image,
    } = thumbnail;
    let thumbnail = LoadedThumbnailRef {
        id: &id,
        preview_path: &preview_path,
        row,
    };
    let visible_model = app.get_library_items();
    let rows = app
        .get_library_viewport()
        .visible_rows(visible_model.row_count());
    update_visible_model_thumbnail(&visible_model, rows, thumbnail, &image);
    update_selected_thumbnail(app, thumbnail, &image);
    update_current_thumbnail_placeholder(app, thumbnail, &image);
}

#[derive(Clone, Copy)]
struct LoadedThumbnailRef<'a> {
    id: &'a str,
    preview_path: &'a str,
    row: Option<usize>,
}

fn update_visible_model_thumbnail(
    model: &ModelRc<WallpaperItem>,
    rows: Range<usize>,
    thumbnail: LoadedThumbnailRef<'_>,
    image: &slint::Image,
) {
    if let Some(row) = thumbnail.row
        && update_model_thumbnail_row(model, row, thumbnail, image)
    {
        return;
    }

    for row in rows {
        if update_model_thumbnail_row(model, row, thumbnail, image) {
            return;
        }
    }
}

fn update_model_thumbnail_row(
    model: &ModelRc<WallpaperItem>,
    row: usize,
    thumbnail: LoadedThumbnailRef<'_>,
    image: &slint::Image,
) -> bool {
    let Some(mut item) = model.row_data(row) else {
        return false;
    };

    if update_item_thumbnail(&mut item, thumbnail, image) {
        model.set_row_data(row, item);
        return true;
    }

    false
}

fn update_selected_thumbnail(
    app: &MainWindow,
    thumbnail: LoadedThumbnailRef<'_>,
    image: &slint::Image,
) {
    if !app.get_has_selection() {
        return;
    }

    let mut selected = app.get_selected_wallpaper();
    if update_item_thumbnail(&mut selected, thumbnail, image) {
        app.set_selected_wallpaper(selected);
    }
}

fn update_current_thumbnail_placeholder(
    app: &MainWindow,
    thumbnail: LoadedThumbnailRef<'_>,
    image: &slint::Image,
) {
    if !app.get_has_current()
        || app.get_current_id().as_str() != thumbnail.id
        || thumbnail.preview_path.is_empty()
    {
        return;
    }

    if !app.get_current_preview_ready()
        && app.get_current_preview_source_path().as_str() == thumbnail.preview_path
    {
        crate::bridge::apply_current_thumbnail(app, image.clone());
        request_snapshot_images(app);
    }
}

fn update_item_thumbnail(
    item: &mut WallpaperItem,
    thumbnail: LoadedThumbnailRef<'_>,
    image: &slint::Image,
) -> bool {
    if item.id.as_str() != thumbnail.id || item.preview_path.as_str() != thumbnail.preview_path {
        return false;
    }

    if item.thumbnail_ready && image_has_pixels(&item.thumbnail) {
        return false;
    }

    item.thumbnail = image.clone();
    item.thumbnail_ready = true;
    true
}

fn image_has_pixels(image: &slint::Image) -> bool {
    let size = image.size();
    size.width > 0 && size.height > 0
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::{Arc, Condvar, Mutex, atomic::AtomicU64},
    };

    use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

    use crate::core::AppConfig;

    use crate::{
        image_cache,
        platform::{LockScreenIntegration, SystemTheme},
        worker::{Snapshot, WorkerEvent},
    };

    use super::{
        CurrentPreviewLoader, CurrentPreviewLoaderState, ImageLoadRequest, LoadedThumbnailRef,
        PreparedWorkerEvent, WallpaperItem, clear_current_preview_request,
        is_settings_save_result_message, list_thumbnail_work, prepare_worker_event,
        should_defer_snapshot_event, update_item_thumbnail, update_visible_model_thumbnail,
    };

    #[test]
    fn thumbnail_update_fills_missing_thumbnail() {
        let mut item = wallpaper_item("id");
        let image = test_image();

        let updated = update_item_thumbnail(
            &mut item,
            LoadedThumbnailRef {
                id: "id",
                preview_path: "preview.jpg",
                row: None,
            },
            &image,
        );

        assert!(updated);
        assert!(item.thumbnail_ready);
        assert!(item.thumbnail.size().width > 0);
    }

    #[test]
    fn thumbnail_update_skips_existing_thumbnail() {
        let image = test_image();
        let mut item = wallpaper_item("id");
        item.thumbnail = image.clone();
        item.thumbnail_ready = true;

        let updated = update_item_thumbnail(
            &mut item,
            LoadedThumbnailRef {
                id: "id",
                preview_path: "preview.jpg",
                row: None,
            },
            &image,
        );

        assert!(!updated);
    }

    #[test]
    fn visible_thumbnail_update_prefers_requested_row() {
        let image = test_image();
        let model = ModelRc::new(VecModel::from(vec![
            wallpaper_item_with_preview("id", "preview.jpg"),
            wallpaper_item_with_preview("id", "preview.jpg"),
        ]));

        update_visible_model_thumbnail(
            &model,
            0..2,
            LoadedThumbnailRef {
                id: "id",
                preview_path: "preview.jpg",
                row: Some(1),
            },
            &image,
        );

        assert!(!model.row_data(0).unwrap().thumbnail_ready);
        assert!(model.row_data(1).unwrap().thumbnail_ready);
    }

    #[test]
    fn all_settings_save_messages_clear_pending_state() {
        for message in [
            "Settings saved",
            "Wallpaper source saved",
            "Sync interval saved",
            "Startup setting saved",
            "Background setting saved",
            "Update setting saved",
            "Update proxy saved",
            "Language setting saved",
            "Theme setting saved",
            "Auto sync enabled and synced",
            "GNOME extension updated",
            "GNOME extension update requires signing out",
            "GNOME extension update pending",
            "GNOME extension updated without signing out",
            "History limit saved",
            "History limit saved: 1 wallpapers removed",
        ] {
            assert!(
                is_settings_save_result_message(message),
                "{message} should clear settings-save-pending"
            );
        }
    }

    #[test]
    fn cached_thumbnail_is_returned_without_decode_request() {
        let image = test_image();
        image_cache::remember_list_thumbnail("cached-preview.jpg", image);
        let item = wallpaper_item_with_preview("cached-id", "cached-preview.jpg");
        let model = ModelRc::new(VecModel::from(vec![item]));

        let work = list_thumbnail_work(&model, 0..1);

        assert_eq!(work.ready.len(), 1);
        assert!(work.requests.is_empty());
    }

    #[test]
    fn missing_thumbnail_is_queued_for_decode() {
        let item = wallpaper_item_with_preview("missing-id", "missing-preview.jpg");
        let model = ModelRc::new(VecModel::from(vec![item]));

        let work = list_thumbnail_work(&model, 0..1);

        assert!(work.ready.is_empty());
        assert_eq!(work.requests.len(), 1);
    }

    #[test]
    fn a_scrolled_thumbnail_request_loads_only_nearby_rows() {
        let model = ModelRc::new(VecModel::from(
            (0..100)
                .map(|i| wallpaper_item_with_preview(&format!("scroll-{i}"), &format!("{i}.jpg")))
                .collect::<Vec<_>>(),
        ));
        let rows = crate::LibraryViewport {
            first: 67,
            count: 6,
        }
        .thumbnail_rows(model.row_count(), false);
        let work = list_thumbnail_work(&model, rows);
        assert_eq!(
            work.requests
                .iter()
                .filter_map(|r| r.row)
                .collect::<Vec<_>>(),
            (67..79).collect::<Vec<_>>()
        );
        let upwards = crate::LibraryViewport {
            first: 67,
            count: 6,
        }
        .thumbnail_rows(model.row_count(), true)
        .collect::<Vec<_>>();
        assert_eq!(upwards, [67, 68, 69, 70, 71, 72, 66, 65, 64, 63, 62, 61]);
    }

    #[test]
    fn revisiting_a_hundred_wallpapers_and_switching_to_favorites_needs_no_decoding() {
        image_cache::release_decoded_images();
        let items = (0..100)
            .map(|i| wallpaper_item_with_preview(&format!("trip-{i}"), &format!("trip-{i}.jpg")))
            .collect::<Vec<_>>();
        let favorites = ModelRc::new(VecModel::from(
            items.iter().step_by(4).cloned().collect::<Vec<_>>(),
        ));
        let library = ModelRc::new(VecModel::from(items));
        let visit = |model: &ModelRc<WallpaperItem>, first, upwards| {
            let viewport = crate::LibraryViewport { first, count: 8 };
            let work =
                list_thumbnail_work(model, viewport.thumbnail_rows(model.row_count(), upwards));
            let misses = work.requests.len();
            for request in work.requests {
                let image = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(176, 104));
                let (image, evicted) =
                    image_cache::remember_list_thumbnail(&request.path_text, image);
                assert!(evicted.is_empty());
                update_visible_model_thumbnail(
                    model,
                    viewport.visible_rows(model.row_count()),
                    LoadedThumbnailRef {
                        id: &request.id,
                        preview_path: &request.path_text,
                        row: request.row,
                    },
                    &image,
                );
            }
            for hit in work.ready {
                update_visible_model_thumbnail(
                    model,
                    viewport.visible_rows(model.row_count()),
                    LoadedThumbnailRef {
                        id: &hit.id,
                        preview_path: &hit.preview_path,
                        row: hit.row,
                    },
                    &hit.image,
                );
            }
            misses
        };
        assert_eq!(
            (0..100).map(|i| visit(&library, i, false)).sum::<usize>(),
            100
        );
        assert!(library.iter().all(|item| item.thumbnail_ready));
        for i in (0..100).rev() {
            assert_eq!(visit(&library, i, true), 0);
        }
        for i in 0..25 {
            assert_eq!(visit(&favorites, i, false), 0);
        }
        assert!(favorites.iter().all(|item| item.thumbnail_ready));
        image_cache::release_decoded_images();
        assert!(!list_thumbnail_work(&library, 0..8).requests.is_empty());
    }

    #[test]
    fn duplicate_current_preview_request_is_suppressed_while_active() {
        let loader = test_current_preview_loader();
        let key = current_preview_request_key("id", "preview.jpg");

        assert!(!loader.remember_request(key.clone()));
        assert!(loader.remember_request(key));
    }

    #[test]
    fn clearing_current_preview_request_allows_same_request_again() {
        let loader = test_current_preview_loader();
        let key = current_preview_request_key("id", "preview.jpg");

        assert!(!loader.remember_request(key.clone()));
        clear_current_preview_request(&loader.state, &key);

        assert!(!loader.remember_request(key));
    }

    #[test]
    fn preview_failure_respects_the_source_and_keeps_the_thumbnail_retryable() {
        let _runtime = slint_snapshot::SnapshotRuntime::builder().build().unwrap();
        let app = crate::MainWindow::new().unwrap();
        app.set_has_current(true);
        app.set_current_id("current".into());
        app.set_current_preview_source_path("preview.jpg".into());
        app.set_has_selection(true);
        app.set_selected_wallpaper(wallpaper_item("other"));
        crate::bridge::apply_current_thumbnail(&app, test_image());
        assert!(app.get_current_preview_ready());
        assert!(app.get_current_preview_path().is_empty());

        for (id, path) in [("old", "preview.jpg"), ("current", "old.jpg")] {
            super::apply_current_preview_result(&app, current_preview_request_key(id, path), None);
            assert!(!app.get_current_preview_failed());
        }
        let key = current_preview_request_key("current", "preview.jpg");
        super::apply_current_preview_result(&app, key, None);
        assert!(app.get_current_preview_failed());
        assert!(!app.get_selected_preview_failed());
        assert!(app.get_current_preview_ready());
        let request = super::current_preview_request_from_ui(&app).unwrap();
        assert_eq!(request.path_text, "preview.jpg");
        crate::bridge::apply_current_preview(&app, test_image(), request.path_text.into());
        assert!(!app.get_current_preview_failed());
        assert_eq!(app.get_current_preview_path(), "preview.jpg");
    }

    #[test]
    fn canceling_current_preview_loader_allows_same_request_again() {
        let loader = test_current_preview_loader();
        let key = current_preview_request_key("id", "preview.jpg");

        assert!(!loader.remember_request(key.clone()));
        loader.cancel_pending();

        assert!(!loader.remember_request(key));
    }

    #[test]
    fn snapshot_event_is_deferred_while_window_is_not_ready() {
        assert!(should_defer_snapshot_event(true, false, 1));
        assert!(!should_defer_snapshot_event(false, false, 1));
        assert!(!should_defer_snapshot_event(true, true, 1));
    }

    #[test]
    fn snapshot_event_is_applied_when_defer_retries_are_exhausted() {
        assert!(!should_defer_snapshot_event(true, false, 0));
    }

    #[test]
    fn worker_snapshot_is_prepared_before_it_reaches_the_ui_loop() {
        let event = prepare_worker_event(WorkerEvent::Snapshot(Snapshot {
            last_applied: None,
            current_is_daily: false,
            current: None,
            wallpapers: Vec::new(),
            config: AppConfig::default(),
            system_theme: SystemTheme::Dark,
            lock_screen_integration: LockScreenIntegration::default(),
        }));

        let PreparedWorkerEvent::Snapshot(snapshot) = event else {
            panic!("snapshot event should remain a snapshot");
        };

        assert_eq!(snapshot.library_count, 0);
        assert_eq!(snapshot.favorite_count, 0);
        assert_eq!(snapshot.system_theme, SystemTheme::Dark);
    }

    fn wallpaper_item(id: &str) -> WallpaperItem {
        wallpaper_item_with_preview(id, "preview.jpg")
    }

    fn wallpaper_item_with_preview(id: &str, preview_path: &str) -> WallpaperItem {
        WallpaperItem {
            id: id.into(),
            title: "Title".into(),
            list_subtitle: "1920×1080 · 2026-12-01".into(),
            search_text: Default::default(),
            details: "Details".into(),
            caption: "".into(),
            credit: Default::default(),
            description: Default::default(),
            image_path: "image.jpg".into(),
            info_url: "".into(),
            preview_path: preview_path.into(),
            thumbnail: Image::default(),
            thumbnail_ready: false,
            favorite: false,
        }
    }

    fn test_current_preview_loader() -> CurrentPreviewLoader {
        CurrentPreviewLoader {
            state: Arc::new(CurrentPreviewLoaderState {
                pending: Mutex::new(None),
                active_request: Mutex::new(None),
                changed: Condvar::new(),
                generation: AtomicU64::new(0),
            }),
        }
    }

    fn current_preview_request_key(id: &str, path: &str) -> super::CurrentPreviewRequestKey {
        super::CurrentPreviewRequestKey::from_request(&ImageLoadRequest {
            id: id.to_string(),
            path: path.into(),
            path_text: path.to_string(),
            row: None,
        })
    }

    pub(super) fn thumbnail_request(id: &str, path: &str, row: usize) -> ImageLoadRequest {
        ImageLoadRequest {
            id: id.to_string(),
            path: PathBuf::from(path),
            path_text: path.to_string(),
            row: Some(row),
        }
    }

    fn test_image() -> Image {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(1, 1);
        buffer
            .make_mut_bytes()
            .copy_from_slice(&[255, 255, 255, 255]);
        Image::from_rgba8(buffer)
    }
}
