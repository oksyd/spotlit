use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    mem::DropGuard,
    num::NonZeroU16,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::core::{Result, SpotlitError};

pub const DEFAULT_MAX_HISTORY_WALLPAPERS: u16 = 250;
pub const MAX_HISTORY_WALLPAPERS: u16 = 1_000;

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub auto_sync_lock_screen: bool,
    #[serde(alias = "lock_screen_source", alias = "wallpaper_source")]
    pub change_mode: ChangeMode,
    pub daily_provider: Provider,
    pub sync_providers: BTreeSet<Provider>,
    pub rotation_providers: BTreeSet<Provider>,
    pub proxy_providers: BTreeSet<Provider>,
    #[serde(alias = "bing_history_days")]
    pub history_days: u16,
    #[serde(alias = "bing_quality")]
    pub image_quality: ImageQuality,
    pub caption_language: CaptionLanguage,
    pub sync_interval_minutes: u32,
    pub theme: ThemeMode,
    #[serde(alias = "start_with_windows")]
    pub start_at_login: bool,
    pub keep_running_in_background: bool,
    pub automatic_update_checks: bool,
    pub update_proxy: UpdateProxy,
    pub language: LanguageMode,
    #[serde(default = "default_max_history_wallpapers")]
    pub max_history_wallpapers: Option<NonZeroU16>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_sync_lock_screen: false,
            change_mode: ChangeMode::default(),
            daily_provider: Provider::Bing,
            sync_providers: BTreeSet::from([Provider::NATIVE]),
            proxy_providers: BTreeSet::new(),
            rotation_providers: BTreeSet::from([Provider::Bing, Provider::NATIVE, Provider::Local]),
            history_days: 7,
            image_quality: ImageQuality::Auto,
            caption_language: CaptionLanguage::Original,
            sync_interval_minutes: 30,
            theme: ThemeMode::System,
            start_at_login: false,
            keep_running_in_background: true,
            automatic_update_checks: true,
            update_proxy: UpdateProxy::default(),
            language: LanguageMode::System,
            max_history_wallpapers: default_max_history_wallpapers(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSetting {
    Sync,
    Rotation,
    Proxy,
}

impl AppConfig {
    pub fn normalized(mut self) -> Self {
        self.sync_providers.remove(&Provider::Local);
        self.proxy_providers.retain(|p| p.is_online());
        if !cfg!(windows) {
            self.sync_providers.remove(&Provider::Spotlight);
            self.rotation_providers.remove(&Provider::Spotlight);
        }
        if !self.daily_provider.is_online() {
            self.daily_provider = Provider::Bing;
        }
        if !matches!(self.history_days, 7 | 30 | 100) {
            self.history_days = 7;
        }
        self.sync_interval_minutes = match self.sync_interval_minutes {
            0 => Self::default().sync_interval_minutes,
            minutes => minutes.min(1440),
        };
        self.max_history_wallpapers = self
            .max_history_wallpapers
            .map(|limit| normalized_history_limit(limit.get()));
        self
    }

    pub fn online_providers(&self) -> impl Iterator<Item = Provider> {
        Provider::ONLINE
            .into_iter()
            .filter(|p| self.sync_providers.contains(p))
    }

    pub fn source_proxy(&self, provider: Provider) -> UpdateProxy {
        if provider.is_online() && self.proxy_providers.contains(&provider) {
            UpdateProxy {
                mode: UpdateProxyMode::Custom,
                url: self.update_proxy.url.clone(),
            }
        } else {
            UpdateProxy::default()
        }
    }

    pub fn set_provider(&mut self, provider: Provider, setting: ProviderSetting, enabled: bool) {
        let selected = match setting {
            ProviderSetting::Sync => &mut self.sync_providers,
            ProviderSetting::Rotation => &mut self.rotation_providers,
            ProviderSetting::Proxy => &mut self.proxy_providers,
        };
        if enabled {
            selected.insert(provider);
        } else {
            selected.remove(&provider);
        }
        // Never silently switch an active daily lock screen to another feed.
        let first = self.online_providers().next();
        if setting == ProviderSetting::Sync
            && (!self.auto_sync_lock_screen || self.change_mode != ChangeMode::Daily)
            && !self.sync_providers.contains(&self.daily_provider)
            && let Some(first) = first
        {
            self.daily_provider = first;
        }
    }
}

pub fn default_max_history_wallpapers() -> Option<NonZeroU16> {
    NonZeroU16::new(DEFAULT_MAX_HISTORY_WALLPAPERS)
}

pub fn normalized_history_limit(limit: u16) -> NonZeroU16 {
    let limit = limit.clamp(1, MAX_HISTORY_WALLPAPERS);
    NonZeroU16::new(limit).expect("history limit is clamped above zero")
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeMode {
    #[serde(alias = "daily_bing")]
    Daily,
    CurrentDesktop,
    RandomLibrary,
    RandomFavorites,
}

#[derive(
    Debug, Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Bing,
    Commons,
    NasaEarth,
    NasaApod,
    Spotlight,
    #[default]
    Local,
}

impl Provider {
    pub const NATIVE: Self = if cfg!(windows) {
        Self::Spotlight
    } else {
        Self::Bing
    };
    pub const ONLINE: [Self; 4] = [Self::Bing, Self::Commons, Self::NasaEarth, Self::NasaApod];

    pub fn is_online(self) -> bool {
        Self::ONLINE.contains(&self)
    }

    pub fn available() -> impl Iterator<Item = Self> {
        Self::ONLINE
            .into_iter()
            .chain(cfg!(windows).then_some(Self::Spotlight))
            .chain([Self::Local])
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::available().find(|p| p.code() == code)
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Bing => "bing",
            Self::Commons => "commons",
            Self::NasaEarth => "nasa_earth",
            Self::NasaApod => "nasa_apod",
            Self::Spotlight => "spotlight",
            Self::Local => "local",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ImageQuality {
    #[default]
    Auto,
    FullHd,
    Uhd,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq, Hash)]
pub enum CaptionLanguage {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "de")]
    German,
}

impl CaptionLanguage {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Chinese => "zh-CN",
            Self::English => "en",
            Self::German => "de",
        }
    }
    pub const fn bing_market(self) -> Option<&'static str> {
        match self {
            Self::Original => None,
            Self::Chinese => Some("zh-CN"),
            Self::English => Some("en-GB"),
            Self::German => Some("de-DE"),
        }
    }
}
impl ImageQuality {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::FullHd => "full_hd",
            Self::Uhd => "uhd",
        }
    }
}

impl Default for ChangeMode {
    fn default() -> Self {
        if cfg!(target_os = "linux") {
            Self::Daily
        } else {
            Self::CurrentDesktop
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum LanguageMode {
    #[default]
    System,
    English,
    SimplifiedChinese,
    German,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(default)]
pub struct UpdateProxy {
    pub mode: UpdateProxyMode,
    pub url: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum UpdateProxyMode {
    #[default]
    Environment,
    Direct,
    Custom,
}

impl UpdateProxyMode {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Direct => "direct",
            Self::Custom => "custom",
        }
    }
}

impl LanguageMode {
    pub const fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => "en",
            Self::SimplifiedChinese => "zh-CN",
            Self::German => "de",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load_or_default(&self) -> Result<AppConfig> {
        if !self.path.exists() {
            let config = AppConfig::default();
            self.save(&config)?;
            return Ok(config);
        }

        let contents = fs::read_to_string(&self.path)
            .map_err(|source| SpotlitError::io(&self.path, source))?;

        match serde_json::from_str::<AppConfig>(&contents) {
            Ok(config) => {
                let normalized = config.clone().normalized();
                if normalized != config {
                    self.save(&normalized)?;
                }
                Ok(normalized)
            }
            Err(source) => {
                tracing::warn!(
                    path = %self.path.display(),
                    error = %source,
                    "config file is invalid; backing it up and creating defaults"
                );
                backup_invalid_json(&self.path)?;
                let config = AppConfig::default();
                self.save(&config)?;
                Ok(config)
            }
        }
    }

    pub fn save(&self, config: &AppConfig) -> Result<()> {
        write_json_file(&self.path, config)
    }
}

pub(crate) fn write_json_file<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| SpotlitError::io(parent, source))?;
    }

    let tmp_path = path.with_extension("tmp");
    let serialized =
        serde_json::to_vec_pretty(value).map_err(|source| SpotlitError::JsonWrite {
            path: path.to_path_buf(),
            source,
        })?;

    let cleanup = DropGuard::new(&tmp_path, |path| {
        let _ = fs::remove_file(path);
    });
    {
        let mut file =
            fs::File::create(&tmp_path).map_err(|source| SpotlitError::io(&tmp_path, source))?;
        file.write_all(&serialized)
            .map_err(|source| SpotlitError::io(&tmp_path, source))?;
        file.write_all(b"\n")
            .map_err(|source| SpotlitError::io(&tmp_path, source))?;
    }

    if path.exists() {
        fs::remove_file(path).map_err(|source| SpotlitError::io(path, source))?;
    }

    fs::rename(&tmp_path, path).map_err(|source| SpotlitError::io(path, source))?;
    DropGuard::dismiss(cleanup);
    Ok(())
}

pub(crate) fn backup_invalid_json(path: &Path) -> Result<PathBuf> {
    let backup_path = invalid_backup_path(path);
    fs::rename(path, &backup_path).map_err(|source| SpotlitError::io(path, source))?;
    Ok(backup_path)
}

fn invalid_backup_path(path: &Path) -> PathBuf {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("json");
    path.with_extension(format!("{extension}.invalid-{millis}"))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        ops::Deref,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{
        AppConfig, ChangeMode, ConfigStore, DEFAULT_MAX_HISTORY_WALLPAPERS, LanguageMode, ThemeMode,
    };

    #[test]
    fn missing_config_fields_are_filled_from_defaults()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("config-defaults");
        fs::create_dir_all(&root)?;
        let config_path = root.join("config.json");
        fs::write(&config_path, r#"{"auto_sync_lock_screen":true}"#)?;

        let config = ConfigStore::new(config_path).load_or_default()?;

        assert!(config.auto_sync_lock_screen);
        assert_eq!(config.change_mode, ChangeMode::default());
        assert_eq!(config.sync_interval_minutes, 30);
        assert_eq!(config.theme, ThemeMode::System);
        assert!(!config.start_at_login);
        assert!(config.keep_running_in_background);
        assert!(config.automatic_update_checks);
        assert_eq!(config.update_proxy, super::UpdateProxy::default());
        assert_eq!(config.language, LanguageMode::System);
        assert_eq!(
            config.max_history_wallpapers.map(|limit| limit.get()),
            Some(DEFAULT_MAX_HISTORY_WALLPAPERS)
        );

        Ok(())
    }

    #[test]
    fn old_bing_settings_keep_their_values_without_enabling_new_sources() {
        use super::{ImageQuality, Provider};
        let config: AppConfig = serde_json::from_str(
            r#"{"wallpaper_source":"daily_bing","bing_quality":"uhd","bing_history_days":100}"#,
        )
        .unwrap();
        assert_eq!(config.change_mode, ChangeMode::Daily);
        assert_eq!(config.daily_provider, Provider::Bing);
        assert_eq!(config.image_quality, ImageQuality::Uhd);
        assert_eq!(config.history_days, 100);
        for source in [Provider::Commons, Provider::NasaEarth, Provider::NasaApod] {
            assert!(!config.sync_providers.contains(&source));
            assert!(!config.rotation_providers.contains(&source));
        }
        assert!(config.sync_providers.contains(&Provider::NATIVE));
        assert!(!config.auto_sync_lock_screen);
    }

    #[test]
    fn legacy_platform_specific_config_fields_are_loaded()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("config-legacy-fields");
        fs::create_dir_all(&root)?;
        let config_path = root.join("config.json");
        fs::write(
            &config_path,
            r#"{"lock_screen_source":"random_favorites","start_with_windows":true}"#,
        )?;

        let config = ConfigStore::new(config_path).load_or_default()?;

        assert_eq!(config.change_mode, ChangeMode::RandomFavorites);
        assert!(config.start_at_login);
        Ok(())
    }

    #[test]
    fn invalid_config_is_backed_up_and_replaced()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("config-invalid");
        fs::create_dir_all(&root)?;
        let config_path = root.join("config.json");
        fs::write(&config_path, "{ invalid json")?;

        let config = ConfigStore::new(config_path.clone()).load_or_default()?;

        assert_eq!(config, AppConfig::default());
        assert_eq!(
            serde_json::from_str::<AppConfig>(&fs::read_to_string(&config_path)?)?,
            AppConfig::default()
        );
        assert!(
            fs::read_dir(&root)?
                .filter_map(std::result::Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().contains(".invalid-"))
        );

        Ok(())
    }

    #[test]
    fn json_write_cleans_temporary_file_when_commit_fails()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("config-write-failure");
        let destination = root.join("occupied.json");
        fs::create_dir_all(&destination)?;
        let sentinel = destination.join("keep.txt");
        fs::write(&sentinel, "original")?;

        assert!(super::write_json_file(&destination, &AppConfig::default()).is_err());
        assert!(!destination.with_extension("tmp").exists());
        assert_eq!(fs::read_to_string(sentinel)?, "original");
        Ok(())
    }

    #[test]
    fn json_write_keeps_committed_file_and_removes_temporary_file()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("config-write-success");
        let destination = root.join("config.json");
        let config = AppConfig::default();
        super::write_json_file(&destination, &config)?;
        assert_eq!(
            serde_json::from_slice::<AppConfig>(&fs::read(&destination)?)?,
            config
        );
        assert!(!destination.with_extension("tmp").exists());
        Ok(())
    }

    fn temp_root(name: &str) -> TempRoot {
        TempRoot::new(name)
    }

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path =
                std::env::temp_dir().join(format!("spotlit-{name}-{}-{nanos}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self { path }
        }
    }

    impl Deref for TempRoot {
        type Target = Path;

        fn deref(&self) -> &Self::Target {
            &self.path
        }
    }

    impl AsRef<Path> for TempRoot {
        fn as_ref(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
