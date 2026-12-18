use crate::core::{BingQuality, Result, SpotlitError};
use reqx::blocking::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use std::{env, fs, io::Write, path::Path, sync::OnceLock, time::Duration};
pub(super) const BING_HOST: &str = "https://www.bing.com";
const BING_METADATA_MAX_BYTES: usize = 256 * 1024;
const BING_IMAGE_MAX_BYTES: usize = 32 * 1024 * 1024;
pub(super) const BING_ARCHIVE_IMAGE_COUNT: usize = 7;
const BING_PROXY_ENV_KEYS: &[&str] = &["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];
const ACCEPT_LANGUAGE: &str = "en-US,en;q=0.9";
static BING_CLIENT: OnceLock<std::result::Result<Client, String>> = OnceLock::new();

pub(super) fn download_image(url: &str, path: &Path, uhd: bool) -> Result<()> {
    let tmp_path = path.with_extension("download");
    let cleanup = std::mem::DropGuard::new(&tmp_path, |tmp| {
        let _ = fs::remove_file(tmp);
    });

    {
        let mut file =
            fs::File::create(&tmp_path).map_err(|source| SpotlitError::io(&tmp_path, source))?;
        bing_client()?
            .get(bing_request_path(url))
            .download_to_writer_limited(&mut file, BING_IMAGE_MAX_BYTES)
            .map_err(|source| SpotlitError::platform(format!("download Bing image: {source}")))?;
        file.flush()
            .map_err(|source| SpotlitError::io(&tmp_path, source))?;
    }

    validate_image(&tmp_path, uhd)?;
    fs::rename(&tmp_path, path).map_err(|source| SpotlitError::io(path, source))?;
    std::mem::DropGuard::dismiss(cleanup);
    Ok(())
}

pub(super) fn validate_image(path: &Path, uhd: bool) -> Result<()> {
    let (width, height) = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|source| SpotlitError::io(path, source))?
        .into_dimensions()
        .map_err(|source| SpotlitError::image(path, source))?;
    if uhd && (width < 3840 || height < 2160) {
        return Err(SpotlitError::platform(format!(
            "Bing UHD returned {width}x{height}"
        )));
    }
    Ok(())
}

fn bing_client() -> Result<&'static Client> {
    client_for(BING_HOST, &BING_CLIENT)
}

pub(super) fn client_for(
    host: &str,
    cell: &'static OnceLock<std::result::Result<Client, String>>,
) -> Result<&'static Client> {
    cell.get_or_init(|| {
        let builder = crate::http::client_builder(host)
            .client_name("spotlit")
            .request_timeout(Duration::from_secs(20))
            .total_timeout(Some(Duration::from_secs(45)))
            .connect_timeout(Duration::from_secs(10))
            .max_response_body_bytes(BING_METADATA_MAX_BYTES);

        configure_bing_proxy(builder)?
            .build()
            .map_err(|source| source.to_string())
    })
    .as_ref()
    .map_err(|error| SpotlitError::platform(format!("initialize Bing HTTP client: {error}")))
}

fn configure_bing_proxy(builder: ClientBuilder) -> std::result::Result<ClientBuilder, String> {
    let Some(proxy_url) = bing_proxy_url_from_env() else {
        return Ok(builder);
    };

    let proxy_uri = proxy_url
        .parse()
        .map_err(|source| format!("parse Bing proxy URI from environment: {source}"))?;
    Ok(builder.http_proxy(proxy_uri))
}

fn bing_proxy_url_from_env() -> Option<String> {
    first_non_empty_value(
        BING_PROXY_ENV_KEYS
            .iter()
            .filter_map(|name| env::var(name).ok()),
    )
}

pub(super) fn first_non_empty_value(values: impl IntoIterator<Item = String>) -> Option<String> {
    values.into_iter().find_map(non_empty)
}

fn bing_request_path(value: &str) -> String {
    if let Some(path) = value.strip_prefix(BING_HOST) {
        path.to_string()
    } else if value.starts_with('/') {
        value.to_string()
    } else {
        format!("/{value}")
    }
}

pub(super) fn non_empty(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

pub(super) fn fetch_latest_bing_archive(market: &str) -> Result<BingArchive> {
    fetch_archive(bing_client()?, market, ACCEPT_LANGUAGE)
}

pub(super) fn fetch_archive(client: &Client, market: &str, language: &str) -> Result<BingArchive> {
    client
        .get("/HPImageArchive.aspx")
        .query_pair("format", "js")
        .query_pair("idx", "0")
        .query_pair("n", BING_ARCHIVE_IMAGE_COUNT.to_string())
        .query_pair("mkt", market)
        .try_header("Accept-Language", language)
        .map_err(|source| SpotlitError::platform(format!("build Bing metadata request: {source}")))?
        .max_response_body_bytes(BING_METADATA_MAX_BYTES)
        .send_json::<BingArchive>()
        .map_err(|source| SpotlitError::platform(format!("parse Bing metadata: {source}")))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct BingArchive {
    pub(super) images: Vec<BingImage>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct BingImage {
    pub(super) url: String,
    #[serde(default)]
    pub(super) urlbase: Option<String>,
    #[serde(default)]
    pub(super) startdate: Option<String>,
    #[serde(default)]
    pub(super) title: Option<String>,
    #[serde(default)]
    pub(super) copyright: Option<String>,
    #[serde(default)]
    pub(super) copyrightlink: Option<String>,
    #[serde(default)]
    pub(super) hsh: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DownloadQuality {
    Hd,
    PreferUhd,
    Uhd,
}

impl From<BingQuality> for DownloadQuality {
    fn from(quality: BingQuality) -> Self {
        match quality {
            BingQuality::Uhd => Self::Uhd,
            BingQuality::Auto if display_needs_uhd().unwrap_or(true) => Self::PreferUhd,
            BingQuality::Auto | BingQuality::FullHd => Self::Hd,
        }
    }
}

pub(super) fn modes_need_uhd(modes: impl Iterator<Item = (u64, u64)>) -> Option<bool> {
    let mut active = modes.filter(|&(w, h)| w > 0 && h > 0).peekable();
    active.peek()?;
    Some(active.any(|(w, h)| w.max(h) > 1920 || w.min(h) > 1080))
}

#[cfg(target_os = "linux")]
fn display_needs_uhd() -> Option<bool> {
    super::linux::display::needs_uhd()
}
#[cfg(windows)]
fn display_needs_uhd() -> Option<bool> {
    use windows::{
        Win32::Graphics::Gdi::{
            DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
            EnumDisplayDevicesW, EnumDisplaySettingsW,
        },
        core::PCWSTR,
    };
    let devices = (0..).map_while(|index| {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // Each successful call initializes one display adapter, including its terminated name.
        unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) }
            .as_bool()
            .then_some(device)
    });
    modes_need_uhd(
        devices
            .filter(|device| {
                device
                    .StateFlags
                    .contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)
            })
            .filter_map(|device| {
                let mut mode = DEVMODEW {
                    dmSize: size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                // The name buffer lives through the call; the current mode is in physical pixels.
                unsafe {
                    EnumDisplaySettingsW(
                        PCWSTR(device.DeviceName.as_ptr()),
                        ENUM_CURRENT_SETTINGS,
                        &mut mode,
                    )
                }
                .as_bool()
                .then_some((mode.dmPelsWidth.into(), mode.dmPelsHeight.into()))
            }),
    )
}
