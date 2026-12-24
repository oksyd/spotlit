mod commons;
mod nasa;

use std::{
    fs::File,
    io::{self, Cursor, Write},
    iter::once_with,
    path::Path,
    time::Duration,
};

use jiff::civil::Date;
use reqx::{blocking::Client, prelude::RedirectPolicy};
use scraper::Html;
use url::{Position, Url};

use super::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, bing::DownloadQuality};
use crate::core::{Provider, Result, SpotlightMetadata, SpotlitError, is_uhd_landscape};

use crate::http::SourceHttp;

const COMMONS: &str = "https://commons.wikimedia.org";
const THUMB: &str = "https://thumb.wikimedia.org";
const UPLOAD: &str = "https://upload.wikimedia.org";
const NASA: &str = "https://science.nasa.gov";
const ASSETS: &str = "https://assets.science.nasa.gov";

#[derive(Debug)]
pub(crate) struct Entry {
    pub provider: Provider,
    pub date: Date,
    pub metadata: SpotlightMetadata,
    image: Url,
}

pub(crate) fn inventory(
    http: &SourceHttp,
    provider: Provider,
    days: u16,
    quality: DownloadQuality,
) -> Result<Vec<Entry>> {
    let mut items = Vec::new();
    for page in inventory_pages(http, provider, days, quality) {
        items.extend(page?);
    }
    Ok(items)
}

pub(crate) fn inventory_pages(
    http: &SourceHttp,
    provider: Provider,
    days: u16,
    quality: DownloadQuality,
) -> Box<dyn Iterator<Item = Result<Vec<Entry>>> + '_> {
    match provider {
        Provider::Commons => Box::new(once_with(move || commons::pictures(http, days, quality))),
        Provider::NasaApod | Provider::NasaEarth => {
            Box::new(nasa::inventory_pages(http, provider, days))
        }
        _ => Box::new(once_with(|| {
            Err(SpotlitError::platform("unsupported online feed"))
        })),
    }
}

fn client(http: &SourceHttp, host: &str) -> Result<Client> {
    let host = [COMMONS, UPLOAD, THUMB, NASA, ASSETS]
        .into_iter()
        .find(|origin| *origin == host)
        .ok_or_else(|| SpotlitError::platform("unsupported image origin"))?;
    http.client(host, || {
        // Wikimedia requires an identifying User-Agent for automated clients.
        let builder = if matches!(host, COMMONS | UPLOAD | THUMB) {
            Client::builder(host)
                .try_default_header(
                    "User-Agent",
                    concat!(
                        "Spotlit/",
                        env!("CARGO_PKG_VERSION"),
                        " (",
                        env!("CARGO_PKG_REPOSITORY"),
                        ")"
                    ),
                )
                .map_err(SpotlitError::platform)?
        } else {
            crate::http::client_builder(host)
        };
        Ok(builder
            .redirect_policy(RedirectPolicy::none())
            .connect_timeout(Duration::from_secs(8))
            .request_timeout(Duration::from_secs(25))
            .total_timeout(Some(Duration::from_secs(45)))
            .max_response_body_bytes(5 * 1024 * 1024))
    })
}

fn plain_text(html: &str) -> Option<String> {
    let fragment = Html::parse_fragment(html);
    let text = fragment.root_element().text().collect::<String>();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.chars().take(600).collect())
}

fn trusted_url(value: &str, origin: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (url.username().is_empty()
        && url.password().is_none()
        && &url[..Position::BeforePath] == origin
        && !url.path().starts_with("//"))
    .then_some(url)
}

fn image_url(value: &str, origin: &str) -> Option<Url> {
    let url = trusted_url(value, origin)?;
    let (_, ext) = url.path().rsplit_once('.')?;
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "webp"
    )
    .then_some(url)
}

fn suitable(width: u32, height: u32, quality: DownloadQuality) -> bool {
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return false;
    }
    match quality {
        DownloadQuality::Uhd => is_uhd_landscape(width, height),
        DownloadQuality::Hd | DownloadQuality::PreferUhd => {
            width > height && width >= 1920 && height >= 1080
        }
    }
}

impl Entry {
    #[cfg(test)]
    pub(crate) fn sample(provider: Provider, date: Date) -> Self {
        Self {
            provider,
            date,
            metadata: SpotlightMetadata {
                content_id: Some(format!("{}:{date}", provider.code())),
                ..Default::default()
            },
            image: Url::parse(&format!("{ASSETS}/{date}.jpg")).unwrap(),
        }
    }

    pub fn image_key(&self) -> &str {
        self.image.as_str()
    }

    pub fn download(
        &self,
        http: &SourceHttp,
        path: &Path,
        quality: DownloadQuality,
    ) -> Result<bool> {
        let host = &self.image[..Position::BeforePath];
        let mut output = ImageWriter {
            file: File::create(path).map_err(|e| SpotlitError::io(path, e))?,
            header: Vec::new(),
            rejected: false,
            quality,
        };
        let result = client(http, host)?
            .get(&self.image[Position::BeforePath..Position::AfterQuery])
            .download_to_writer_limited(&mut output, MAX_IMAGE_BYTES);
        if output.rejected
            || result.as_ref().is_err_and(|error| {
                error.code() == reqx::ErrorCode::ResponseBodyTooLarge
                    || matches!(error.status_code(), Some(404 | 410))
            })
        {
            return Ok(false);
        }
        result.map_err(crate::http::request_error)?;
        output.flush().map_err(|e| SpotlitError::io(path, e))?;
        drop(output);
        let (w, h) = image::ImageReader::open(path)
            .and_then(|r| r.with_guessed_format())
            .map_err(|e| SpotlitError::io(path, e))?
            .into_dimensions()
            .map_err(|e| SpotlitError::image(path, e))?;
        Ok(suitable(w, h, quality))
    }
}

// NASA does not publish pixel dimensions. Stop an unsuitable transfer as soon as
// the image header is available, without a separate probe request.
struct ImageWriter {
    file: File,
    header: Vec<u8>,
    rejected: bool,
    quality: DownloadQuality,
}

impl Write for ImageWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const PROBE: usize = 32 * 1024;
        if self.header.len() < PROBE {
            self.header
                .extend_from_slice(&bytes[..bytes.len().min(PROBE - self.header.len())]);
            if self.header.len() == PROBE
                && let Ok(reader) =
                    image::ImageReader::new(Cursor::new(&self.header)).with_guessed_format()
                && let Ok((w, h)) = reader.into_dimensions()
                && !suitable(w, h, self.quality)
            {
                self.rejected = true;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsuitable wallpaper dimensions",
                ));
            }
        }
        self.file.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_wrong_dimensions_and_foreign_downloads() {
        assert!(suitable(3840, 2160, DownloadQuality::Uhd));
        assert!(suitable(4718, 3100, DownloadQuality::Uhd));
        assert!(suitable(6483, 4322, DownloadQuality::Uhd));
        assert!(suitable(7680, 4320, DownloadQuality::Uhd));
        assert!(!suitable(6000, 6183, DownloadQuality::Uhd));
        assert!(!suitable(3839, 2160, DownloadQuality::Uhd));
        assert!(!suitable(3840, 2159, DownloadQuality::Uhd));
        assert!(!suitable(3840, 4096, DownloadQuality::Hd));
        assert!(!suitable(38000, 21000, DownloadQuality::Uhd));
        for bad in [
            "http://assets.science.nasa.gov/test.jpg",
            "https://assets.science.nasa.gov:444/test.jpg",
            "https://assets.science.nasa.gov@other.example/test.jpg",
            "https://other.example@assets.science.nasa.gov/test.jpg",
            "https://assets.science.nasa.gov//other.example/test.jpg",
            "https://assets.science.nasa.gov/test.mp4",
        ] {
            assert!(image_url(bad, ASSETS).is_none(), "{bad}");
        }
    }
}
