use std::{
    io::Read,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::core::{Result, Wallpaper, config::write_json_file};

#[derive(Serialize, Deserialize, PartialEq)]
struct LockScreenInfo {
    version: u8,
    image: String,
    wallpaper_id: String,
    title: Option<String>,
    description: Option<String>,
    credit: Option<String>,
}

pub(super) fn info_path(image: &Path) -> PathBuf {
    image.with_added_extension("spotlit.json")
}

pub(super) fn image_for_info(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?.strip_suffix(".spotlit.json")?;
    Some(path.with_file_name(name))
}

pub(super) fn write_info(
    image: &Path,
    wallpaper: &Wallpaper,
    language: super::CaptionLanguage,
) -> Result<()> {
    let metadata = &wallpaper.spotlight;
    let title = display_text(metadata.title.as_deref(), 200);
    let (title, description, credit) = if metadata
        .content_id
        .as_deref()
        .and_then(bing_identity)
        .is_some()
    {
        let (scene, attribution) =
            bing_information(metadata.copyright.as_deref().unwrap_or_default());
        let description = display_text(
            wallpaper
                .bing_captions
                .get(language.code())
                .map(String::as_str)
                .or(scene),
            600,
        );
        let credit = display_text(attribution, 600);
        let title = title.filter(|_| description.is_none() && credit.is_none());
        (title, description, credit)
    } else {
        let description = display_text(metadata.caption.as_deref(), 600)
            .filter(|value| Some(value) != title.as_ref());
        let credit = display_text(metadata.copyright.as_deref(), 600)
            .filter(|value| Some(value) != title.as_ref() && Some(value) != description.as_ref());
        (title, description, credit)
    };
    if title.is_none() && description.is_none() && credit.is_none() {
        return super::fs_utils::remove_file_if_exists(&info_path(image)).map(|_| ());
    }

    let info = LockScreenInfo {
        version: 1,
        image: image
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        wallpaper_id: wallpaper.id.to_string(),
        title,
        description,
        credit,
    };
    let path = info_path(image);
    if std::fs::File::open(&path)
        .ok()
        .and_then(|file| serde_json::from_reader(file.take(16 * 1024 + 1)).ok())
        .as_ref()
        == Some(&info)
    {
        return Ok(());
    }
    write_json_file(&path, &info)
}

pub(crate) fn bing_identity(base: &str) -> Option<(&str, &str)> {
    let id = base.strip_prefix("/th?id=OHR.")?.split('&').next()?;
    let (slug, edition) = id.rsplit_once('_')?;
    let market = edition.trim_end_matches(|c: char| c.is_ascii_digit());
    (!slug.is_empty()
        && slug.bytes().all(|c| c.is_ascii_alphanumeric())
        && market.len() == 5
        && edition.len() > market.len())
    .then_some((slug, market))
}

pub(crate) fn bing_information(raw: &str) -> (Option<&str>, Option<&str>) {
    let line = raw.trim();
    for (open, close) in [('(', ')'), ('（', '）')] {
        if let Some(body) = line.strip_suffix(close)
            && let Some((index, _)) = body.rmatch_indices(open).find(|(index, _)| {
                body[index + open.len_utf8()..]
                    .trim_start()
                    .starts_with('©')
            })
        {
            return (
                Some(body[..index].trim_end()),
                Some(body[index + open.len_utf8()..].trim()),
            );
        }
    }
    if line.starts_with('©') {
        (None, Some(line))
    } else {
        ((!line.is_empty()).then_some(line), None)
    }
}

fn display_text(value: Option<&str>, max_chars: usize) -> Option<String> {
    let text: String = value?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect();
    (!text.is_empty()).then_some(text)
}
