use crate::core::{
    AppPaths, BingQuality, DesktopSpotlightCreative, Result, SpotlightMetadata, SpotlitError,
};
use crate::platform::bing::{
    BING_ARCHIVE_IMAGE_COUNT, BING_HOST, BingArchive, BingImage, DownloadQuality, client_for,
    download_image, fetch_archive, fetch_latest_bing_archive, non_empty, validate_image,
};
use reqx::blocking::Client;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
const BING_METADATA_MAX_AGE: Duration = Duration::from_secs(60 * 60);
const BING_MARKETS: &[&str] = &["en-US"];
const FALLBACK_BING_TITLE: &str = "Bing Wallpaper";

pub fn bing_wallpaper_dir(paths: &AppPaths) -> PathBuf {
    paths.data_dir.join("bing")
}

pub fn refresh_bing_wallpapers(
    cache_dir: &Path,
    quality: BingQuality,
) -> Result<Vec<DesktopSpotlightCreative>> {
    let quality = DownloadQuality::from(quality);
    fs::create_dir_all(cache_dir).map_err(|source| SpotlitError::io(cache_dir, source))?;

    let mut creatives = Vec::new();
    for &market in BING_MARKETS {
        let metadata_path = market_metadata_path(cache_dir, market);

        match fresh_cached_creatives(cache_dir, &metadata_path, market, quality) {
            Ok(Some(mut market_creatives)) => {
                creatives.append(&mut market_creatives);
                continue;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, market, "failed to use cached Bing metadata");
            }
        }

        match fetch_latest_bing_archive(market).and_then(|archive| {
            let creatives = cache_archive_images(cache_dir, &archive, market, quality)?;
            write_archive_metadata(&metadata_path, &archive)?;
            Ok(creatives)
        }) {
            Ok(mut market_creatives) => creatives.append(&mut market_creatives),
            Err(error) => {
                tracing::warn!(%error, market, "failed to refresh Bing wallpaper");
                creatives.append(&mut cached_creatives(
                    cache_dir,
                    &metadata_path,
                    market,
                    quality,
                )?);
            }
        }
    }

    Ok(creatives)
}

fn market_metadata_path(cache_dir: &Path, market: &str) -> PathBuf {
    cache_dir.join(format!("latest-{}.json", sanitize_token(market)))
}

fn fresh_cached_creatives(
    cache_dir: &Path,
    metadata_path: &Path,
    market: &str,
    quality: DownloadQuality,
) -> Result<Option<Vec<DesktopSpotlightCreative>>> {
    let Some(modified_at) = metadata_path
        .metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok())
    else {
        return Ok(None);
    };

    let fresh = modified_at
        .elapsed()
        .map(|elapsed| elapsed <= BING_METADATA_MAX_AGE)
        .unwrap_or(false);
    if !fresh {
        return Ok(None);
    }

    let Some(archive) = read_cached_archive(metadata_path)? else {
        return Ok(None);
    };
    if archive.images.len() < BING_ARCHIVE_IMAGE_COUNT {
        return Ok(None);
    }

    cache_archive_images(cache_dir, &archive, market, quality).map(Some)
}

fn cached_creatives(
    cache_dir: &Path,
    metadata_path: &Path,
    market: &str,
    quality: DownloadQuality,
) -> Result<Vec<DesktopSpotlightCreative>> {
    let Some(archive) = read_cached_archive(metadata_path)? else {
        return Ok(Vec::new());
    };

    Ok(existing_creatives_from_archive(
        cache_dir, &archive, market, quality,
    ))
}

fn read_cached_archive(metadata_path: &Path) -> Result<Option<BingArchive>> {
    match fs::read_to_string(metadata_path) {
        Ok(contents) => serde_json::from_str::<BingArchive>(&contents)
            .map_err(|source| {
                SpotlitError::platform(format!("parse cached Bing metadata: {source}"))
            })
            .map(Some),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SpotlitError::io(metadata_path, source)),
    }
}

fn cache_archive_images(
    cache_dir: &Path,
    archive: &BingArchive,
    market: &str,
    quality: DownloadQuality,
) -> Result<Vec<DesktopSpotlightCreative>> {
    if archive.images.is_empty() {
        return Err(SpotlitError::platform(
            "Bing metadata did not include an image",
        ));
    }

    let mut creatives = Vec::with_capacity(archive.images.len());
    for (index, image) in archive.images.iter().enumerate() {
        match cache_archive_image(cache_dir, image, market, quality, download_image) {
            Ok(path) => creatives.push(creative_from_image(path, image, index == 0)),
            Err(error) => {
                tracing::warn!(%error, market, image_index = index, "failed to cache Bing image");
            }
        }
    }

    Ok(creatives)
}

fn existing_creatives_from_archive(
    cache_dir: &Path,
    archive: &BingArchive,
    market: &str,
    quality: DownloadQuality,
) -> Vec<DesktopSpotlightCreative> {
    archive
        .images
        .iter()
        .enumerate()
        .filter_map(|(index, image)| {
            let path = image_path(cache_dir, image, market);
            let uhd = path.with_extension("uhd.jpg");
            let cached = match quality {
                DownloadQuality::Uhd => validate_image(&uhd, true).is_ok().then_some(uhd),
                DownloadQuality::PreferUhd => [uhd, path].into_iter().find(|p| p.is_file()),
                DownloadQuality::Hd => [path, uhd].into_iter().find(|p| p.is_file()),
            };
            cached.map(|p| creative_from_image(p, image, index == 0))
        })
        .collect()
}

fn cache_archive_image(
    cache_dir: &Path,
    image: &BingImage,
    market: &str,
    quality: DownloadQuality,
    mut download: impl FnMut(&str, &Path, bool) -> Result<()>,
) -> Result<PathBuf> {
    let hd = image_path(cache_dir, image, market);
    let uhd = hd.with_extension("uhd.jpg");
    if quality == DownloadQuality::Uhd {
        if validate_image(&uhd, true).is_err() {
            let url = uhd_url(image)
                .ok_or_else(|| SpotlitError::platform("Bing metadata has no UHD image ID"))?;
            download(&url, &uhd, true)?;
        }
        return Ok(uhd);
    }
    if quality == DownloadQuality::PreferUhd {
        if uhd.is_file() {
            return Ok(uhd);
        }
        let retry_marker = hd.with_extension("uhd-retry");
        let recently_failed = retry_marker
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mtime| mtime.elapsed().ok())
            .is_some_and(|age| age < BING_METADATA_MAX_AGE);
        if !(recently_failed && hd.is_file())
            && let Some(url) = uhd_url(image)
        {
            match download(&url, &uhd, true) {
                Ok(()) => {
                    let _ = fs::remove_file(retry_marker);
                    return Ok(uhd);
                }
                Err(error) => {
                    tracing::warn!(%error, "Bing UHD request failed; using archive image");
                    let _ = fs::write(retry_marker, []);
                }
            }
        }
    }
    if !hd.is_file()
        && let Err(error) = download(&image.url, &hd, false)
    {
        if uhd.is_file() {
            return Ok(uhd);
        }
        return Err(error);
    }
    Ok(hd)
}

fn uhd_url(image: &BingImage) -> Option<String> {
    let base = image.urlbase.as_deref()?.strip_prefix("/th?id=OHR.")?;
    let id = base.split('&').next()?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(format!("/th?id=OHR.{id}_UHD.jpg"))
}

pub(crate) fn localized_captions(
    cache_dir: &Path,
    language: crate::core::CaptionLanguage,
) -> Result<std::collections::BTreeMap<String, String>> {
    let Some(market) = language.bing_market() else {
        return Ok(Default::default());
    };
    let path = cache_dir.join(format!("captions-{market}.json"));
    let cached = read_cached_archive(&path).unwrap_or(None);
    let fresh = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < BING_METADATA_MAX_AGE);
    let archive = match cached {
        Some(a) if fresh => a,
        stale => {
            static CLIENT: OnceLock<std::result::Result<Client, String>> = OnceLock::new();
            match client_for("https://global.bing.com", &CLIENT)
                .and_then(|client| fetch_archive(client, market, market))
            {
                Ok(archive) => {
                    fs::create_dir_all(cache_dir).map_err(|e| SpotlitError::io(cache_dir, e))?;
                    write_archive_metadata(&path, &archive)?;
                    archive
                }
                Err(err) => stale.ok_or(err)?,
            }
        }
    };
    Ok(captions_for_market(&archive, market))
}

fn captions_for_market(
    archive: &BingArchive,
    market: &str,
) -> std::collections::BTreeMap<String, String> {
    use crate::core::lock_screen_info::{bing_identity, bing_information};
    archive
        .images
        .iter()
        .filter_map(|image| {
            let (slug, actual_market) = bing_identity(image.urlbase.as_deref()?)?;
            if !actual_market.eq_ignore_ascii_case(market) {
                return None;
            }
            let scene = bing_information(image.copyright.as_deref()?).0?.trim();
            (!scene.is_empty()).then(|| (slug.to_owned(), scene.chars().take(600).collect()))
        })
        .collect()
}

fn write_archive_metadata(path: &Path, archive: &BingArchive) -> Result<()> {
    let tmp_path = path.with_extension("tmp");
    let serialized = serde_json::to_vec_pretty(archive)
        .map_err(|source| SpotlitError::platform(format!("serialize Bing metadata: {source}")))?;
    fs::write(&tmp_path, serialized).map_err(|source| SpotlitError::io(&tmp_path, source))?;
    fs::rename(&tmp_path, path).map_err(|source| SpotlitError::io(path, source))
}

fn creative_from_image(
    path: PathBuf,
    image: &BingImage,
    is_current: bool,
) -> DesktopSpotlightCreative {
    DesktopSpotlightCreative {
        landscape_path: path,
        portrait_path: None,
        metadata: metadata_from_image(image),
        is_current,
    }
}

fn metadata_from_image(image: &BingImage) -> SpotlightMetadata {
    let localized_to_chinese = image_looks_chinese_localized(image);
    let title = english_visible_text(image.title.clone())
        .filter(|_| !localized_to_chinese)
        .or_else(|| fallback_title_from_image(image));
    // The archive combines the scene description and attribution in one localized line.
    let copyright = image.copyright.clone().and_then(non_empty);
    let caption = english_visible_text(image.title.clone()).filter(|_| !localized_to_chinese);
    let info_url = image
        .copyrightlink
        .as_deref()
        .filter(|link| !localized_to_chinese && !has_chinese_locale_marker(link))
        .map(absolute_bing_url);

    SpotlightMetadata {
        spotlight_id: image
            .hsh
            .clone()
            .and_then(non_empty)
            .or_else(|| image.startdate.clone().and_then(non_empty)),
        title,
        caption,
        copyright,
        info_url,
        content_id: image.urlbase.clone().and_then(non_empty),
    }
    .normalized()
}

fn image_path(cache_dir: &Path, image: &BingImage, market: &str) -> PathBuf {
    let date = image.startdate.as_deref().unwrap_or("latest");
    let id = image
        .hsh
        .as_deref()
        .or(image.urlbase.as_deref())
        .unwrap_or("bing");
    let extension = image_extension(&image.url).unwrap_or("jpg");
    cache_dir.join(format!(
        "bing-{}-{}-{}.{}",
        sanitize_token(market),
        sanitize_token(date),
        sanitize_token(id),
        extension
    ))
}

fn image_extension(url: &str) -> Option<&'static str> {
    let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if path.ends_with(".png") {
        Some("png")
    } else if path.ends_with(".webp") {
        Some("webp")
    } else if path.ends_with(".jpeg") || path.ends_with(".jpg") {
        Some("jpg")
    } else {
        None
    }
}

fn absolute_bing_url(value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else if value.starts_with('/') {
        format!("{BING_HOST}{value}")
    } else {
        format!("{BING_HOST}/{value}")
    }
}

fn sanitize_token(value: &str) -> String {
    let mut token = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
            token.push(character);
        } else if !token.ends_with('-') {
            token.push('-');
        }
    }

    token.trim_matches('-').to_string()
}

fn english_visible_text(value: Option<String>) -> Option<String> {
    value
        .and_then(non_empty)
        .filter(|value| !contains_cjk_text(value))
}

fn image_looks_chinese_localized(image: &BingImage) -> bool {
    [
        Some(image.url.as_str()),
        image.urlbase.as_deref(),
        image.copyrightlink.as_deref(),
        image.title.as_deref(),
        image.copyright.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|value| has_chinese_locale_marker(value) || contains_cjk_text(value))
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

fn fallback_title_from_image(image: &BingImage) -> Option<String> {
    image
        .urlbase
        .as_deref()
        .and_then(ohr_slug_title)
        .or_else(|| ohr_slug_title(&image.url))
        .or_else(|| Some(FALLBACK_BING_TITLE.to_string()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::bing::first_non_empty_value;
    use std::env;

    #[test]
    fn bing_markets_default_to_us_only() {
        assert_eq!(BING_MARKETS, &["en-US"]);
        assert_eq!(BING_ARCHIVE_IMAGE_COUNT, 7);
    }

    #[test]
    fn market_metadata_path_uses_market_token() {
        let cache_dir = Path::new("cache");

        assert_eq!(
            market_metadata_path(cache_dir, "en-US"),
            cache_dir.join("latest-en-US.json")
        );
    }

    #[test]
    fn first_non_empty_value_trims_and_skips_empty_values() {
        assert_eq!(
            first_non_empty_value(["", "  ", " http://127.0.0.1:7890 "].map(str::to_string)),
            Some("http://127.0.0.1:7890".to_string())
        );
    }

    #[test]
    fn cache_archive_images_reuses_existing_files_without_download()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let cache_dir = unique_test_dir("bing-existing");
        fs::create_dir_all(&cache_dir)?;
        let archive = BingArchive {
            images: vec![
                test_image(
                    "/th?id=OHR.SaguaroSun_EN-US8982109543_1920x1080.jpg&pid=hp",
                    "/th?id=OHR.SaguaroSun_EN-US8982109543",
                    "20260628",
                    "e5d162121cfb2b5ce71b9998a9db2836",
                ),
                test_image(
                    "/th?id=OHR.BoraBora_EN-US1234567890_1920x1080.jpg&pid=hp",
                    "/th?id=OHR.BoraBora_EN-US1234567890",
                    "20260627",
                    "70b8afa9d4f99eb628cd672f73f9b199",
                ),
            ],
        };

        for image in &archive.images {
            fs::write(image_path(&cache_dir, image, "en-US"), b"cached")?;
        }

        let creatives = cache_archive_images(&cache_dir, &archive, "en-US", DownloadQuality::Hd)?;

        assert_eq!(creatives.len(), 2);
        assert!(creatives[0].is_current);
        assert!(!creatives[1].is_current);
        assert!(creatives[0].landscape_path.exists());
        assert!(creatives[1].landscape_path.exists());

        fs::remove_dir_all(cache_dir)?;
        Ok(())
    }

    #[test]
    fn existing_creatives_from_archive_skips_missing_files()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let cache_dir = unique_test_dir("bing-existing-only");
        fs::create_dir_all(&cache_dir)?;
        let archive = BingArchive {
            images: vec![
                test_image(
                    "/th?id=OHR.SaguaroSun_EN-US8982109543_1920x1080.jpg&pid=hp",
                    "/th?id=OHR.SaguaroSun_EN-US8982109543",
                    "20260628",
                    "e5d162121cfb2b5ce71b9998a9db2836",
                ),
                test_image(
                    "/th?id=OHR.BoraBora_EN-US1234567890_1920x1080.jpg&pid=hp",
                    "/th?id=OHR.BoraBora_EN-US1234567890",
                    "20260627",
                    "70b8afa9d4f99eb628cd672f73f9b199",
                ),
            ],
        };
        fs::write(
            image_path(&cache_dir, &archive.images[1], "en-US"),
            b"cached",
        )?;

        let creatives =
            existing_creatives_from_archive(&cache_dir, &archive, "en-US", DownloadQuality::Hd);

        assert_eq!(creatives.len(), 1);
        assert!(!creatives[0].is_current);
        assert_eq!(
            creatives[0].metadata.spotlight_id.as_deref(),
            Some("70b8afa9d4f99eb628cd672f73f9b199")
        );

        fs::remove_dir_all(cache_dir)?;
        Ok(())
    }

    #[test]
    fn uhd_upgrade_keeps_legacy_file_and_reuses_the_selected_variant() -> Result<()> {
        let cache = unique_test_dir("bing-upgrade");
        fs::create_dir_all(&cache).unwrap();
        let image = test_image(
            "/th?id=hd",
            "/th?id=OHR.Test_EN-US123&extra=1",
            "20261201",
            "abc",
        );
        let hd = image_path(&cache, &image, "en-US");
        fs::write(&hd, b"original").unwrap();
        let uhd = cache_archive_image(
            &cache,
            &image,
            "en-US",
            DownloadQuality::Uhd,
            |url, path, uhd| {
                assert!(uhd);
                assert_eq!(url, "/th?id=OHR.Test_EN-US123_UHD.jpg");
                image::GrayImage::new(3840, 2160).save(path).unwrap();
                Ok(())
            },
        )?;
        assert_ne!(hd, uhd);
        assert_eq!(fs::read(&hd).unwrap(), b"original");
        for (quality, expected) in [(DownloadQuality::Hd, &hd), (DownloadQuality::Uhd, &uhd)] {
            let actual = cache_archive_image(&cache, &image, "en-US", quality, |_, _, _| {
                panic!("cache hit")
            })?;
            assert_eq!(&actual, expected);
        }
        fs::remove_dir_all(cache).unwrap();
        Ok(())
    }

    #[test]
    fn automatic_mode_can_fall_back_without_weakening_an_explicit_uhd_request() -> Result<()> {
        let cache = unique_test_dir("bing-uhd-fallback");
        fs::create_dir_all(&cache).unwrap();
        let image = test_image(
            "/th?id=archive",
            "/th?id=OHR.Test_EN-US123",
            "20261201",
            "abc",
        );
        let mut requests = Vec::new();
        let fallback = cache_archive_image(
            &cache,
            &image,
            "en-US",
            DownloadQuality::PreferUhd,
            |url, path, uhd| {
                requests.push(url.to_owned());
                if uhd {
                    return Err(SpotlitError::platform("not found"));
                }
                fs::write(path, b"fallback").unwrap();
                Ok(())
            },
        )?;
        assert_eq!(
            requests,
            ["/th?id=OHR.Test_EN-US123_UHD.jpg", "/th?id=archive"]
        );
        assert_eq!(fallback, image_path(&cache, &image, "en-US"));
        assert!(!fallback.with_extension("uhd.jpg").exists());
        let cached = cache_archive_image(
            &cache,
            &image,
            "en-US",
            DownloadQuality::PreferUhd,
            |_, _, _| panic!("retry too soon"),
        )?;
        assert_eq!(cached, fallback);
        // Neither an HD cache hit, a misleading filename nor an automatic retry marker is an UHD image.
        let mislabeled = fallback.with_extension("uhd.jpg");
        image::GrayImage::new(1920, 1080).save(&mislabeled).unwrap();
        let mut attempts = 0;
        let strict = cache_archive_image(
            &cache,
            &image,
            "en-US",
            DownloadQuality::Uhd,
            |url, path, uhd| {
                attempts += 1;
                assert!(uhd);
                assert_eq!(path, mislabeled);
                assert_eq!(url, "/th?id=OHR.Test_EN-US123_UHD.jpg");
                Err(SpotlitError::platform("simulated network error"))
            },
        );
        assert!(strict.is_err());
        assert_eq!(attempts, 1);
        let archive = BingArchive {
            images: vec![image],
        };
        assert!(
            existing_creatives_from_archive(&cache, &archive, "en-US", DownloadQuality::Uhd)
                .is_empty()
        );
        assert!(fallback.is_file());
        fs::remove_dir_all(cache).unwrap();
        Ok(())
    }

    #[test]
    fn regional_captions_require_matching_market_and_never_include_the_credit() {
        let mut en = test_image(
            "",
            "/th?id=OHR.EmperorAntarctica_EN-GB9528770369",
            "20261201",
            "",
        );
        en.copyright = Some("Emperor penguins, Queen Maud Land, Antarctica (© Agency (UK))".into());
        let mut de = en.clone();
        de.urlbase = Some("/th?id=OHR.EmperorAntarctica_DE-DE3841709810".into());
        de.copyright = Some("Kaiserpinguine, Antarktis (© Andere Agentur)".into());
        let archive = BingArchive {
            images: vec![en, de],
        };
        assert_eq!(
            captions_for_market(&archive, "en-GB")["EmperorAntarctica"],
            "Emperor penguins, Queen Maud Land, Antarctica"
        );
        assert_eq!(
            captions_for_market(&archive, "de-DE")["EmperorAntarctica"],
            "Kaiserpinguine, Antarktis"
        );
        assert!(captions_for_market(&archive, "zh-CN").is_empty());
    }

    #[test]
    fn chinese_bing_metadata_uses_english_fallback_title() {
        let metadata = metadata_from_image(&BingImage {
            url: "/th?id=OHR.BoneyardBeach_ZH-CN5540590570_1920x1080.jpg&pid=hp".to_string(),
            urlbase: Some("/th?id=OHR.BoneyardBeach_ZH-CN5540590570".to_string()),
            startdate: Some("20260626".to_string()),
            title: Some("逐渐失去立足之地的树木".to_string()),
            copyright: Some("博尼亚德海滩上的漂流木, 亨廷岛, 南卡罗来纳州, 美国".to_string()),
            copyrightlink: Some(
                "https://www.bing.com/search?q=亨廷岛&form=hpcapt&mkt=zh-cn".to_string(),
            ),
            hsh: Some("430c1f4847a17f50aecd5df4f069b9b9".to_string()),
        });

        assert_eq!(metadata.title.as_deref(), Some("Boneyard Beach"));
        assert_eq!(metadata.caption, None);
        assert_eq!(
            metadata.copyright.as_deref(),
            Some("博尼亚德海滩上的漂流木, 亨廷岛, 南卡罗来纳州, 美国")
        );
        assert_eq!(metadata.info_url, None);
        assert_eq!(
            metadata.spotlight_id.as_deref(),
            Some("430c1f4847a17f50aecd5df4f069b9b9")
        );
    }

    #[test]
    fn english_bing_metadata_is_preserved() {
        let metadata = metadata_from_image(&BingImage {
            url: "/th?id=OHR.BoneyardBeach_EN-US5540590570_1920x1080.jpg&pid=hp".to_string(),
            urlbase: Some("/th?id=OHR.BoneyardBeach_EN-US5540590570".to_string()),
            startdate: Some("20260626".to_string()),
            title: Some("Boneyard Beach".to_string()),
            copyright: Some(
                "Driftwood on Boneyard Beach, Hunting Island, South Carolina, United States"
                    .to_string(),
            ),
            copyrightlink: Some(
                "https://www.bing.com/search?q=Hunting+Island&form=hpcapt&mkt=en-us".to_string(),
            ),
            hsh: Some("430c1f4847a17f50aecd5df4f069b9b9".to_string()),
        });

        assert_eq!(metadata.title.as_deref(), Some("Boneyard Beach"));
        assert_eq!(metadata.caption.as_deref(), Some("Boneyard Beach"));
        assert_eq!(
            metadata.copyright.as_deref(),
            Some("Driftwood on Boneyard Beach, Hunting Island, South Carolina, United States")
        );
        assert_eq!(
            metadata.info_url.as_deref(),
            Some("https://www.bing.com/search?q=Hunting+Island&form=hpcapt&mkt=en-us")
        );
    }

    #[test]
    fn ohr_slug_title_splits_camel_case() {
        assert_eq!(
            ohr_slug_title("/th?id=OHR.RedSeaCoral_EN-US1234567890"),
            Some("Red Sea Coral".to_string())
        );
    }

    fn test_image(url: &str, urlbase: &str, startdate: &str, hsh: &str) -> BingImage {
        BingImage {
            url: url.to_string(),
            urlbase: Some(urlbase.to_string()),
            startdate: Some(startdate.to_string()),
            title: Some("Test Image".to_string()),
            copyright: Some("Test Copyright".to_string()),
            copyrightlink: None,
            hsh: Some(hsh.to_string()),
        }
    }

    fn unique_test_dir(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        env::temp_dir().join(format!("spotlit-{name}-{}-{unique}", std::process::id()))
    }
}
