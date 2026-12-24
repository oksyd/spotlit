use crate::core::{AppConfig, AppliedWallpaper, FavoriteUpdate, Provider, SyncReport, Wallpaper};

use crate::{
    command::Command,
    platform::{LockScreenIntegration, SystemTheme},
};

pub type FeedStatuses = std::collections::BTreeMap<Provider, FeedStatus>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FeedStatus {
    Syncing,
    Ready,
    NoMatch,
    TimedOut,
    Failed,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub feeds: FeedStatuses,
    pub current: Option<Wallpaper>,
    pub current_is_daily: bool,
    pub last_applied: Option<AppliedWallpaper>,
    pub wallpapers: Vec<Wallpaper>,
    pub config: AppConfig,
    pub system_theme: SystemTheme,
    pub lock_screen_integration: LockScreenIntegration,
}

#[derive(Debug, Clone)]
pub struct SettingsSnapshot {
    pub feeds: FeedStatuses,
    pub config: AppConfig,
    pub system_theme: SystemTheme,
    pub lock_screen_integration: LockScreenIntegration,
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    AutoSyncIdle,
    ConfirmHistoryLimit { limit: u16, count: usize },
    ConfigUpdated(String, SettingsSnapshot),
    OpenedPath(String),
    Snapshot(Snapshot),
    Synced(SyncReport, Snapshot),
    FavoriteUpdated(FavoriteUpdate, Snapshot),
    SettingsUpdated(String, Snapshot),
    Failed(CommandFailure),
}

#[derive(Debug, Clone)]
pub struct CommandFailure {
    pub command: Command,
    pub message: String,
}
