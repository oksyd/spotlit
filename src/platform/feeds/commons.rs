use std::collections::BTreeMap;

use crate::http::SourceHttp;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{
    COMMONS, DownloadQuality, Entry, MAX_IMAGE_BYTES, THUMB, UPLOAD, client, image_url, plain_text,
    suitable, trusted_url,
};
use crate::core::{Provider, Result, SpotlightMetadata};

#[derive(Deserialize)]
struct Response {
    query: Query,
}

#[derive(Deserialize)]
struct Query {
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    title: String,
    pageid: Option<u64>,
    #[serde(default)]
    revisions: Vec<Revision>,
    #[serde(default)]
    imageinfo: Vec<ImageInfo>,
}

#[derive(Deserialize)]
struct Revision {
    slots: BTreeMap<String, Slot>,
}

#[derive(Deserialize)]
struct Slot {
    content: String,
}

#[derive(Deserialize)]
struct ImageInfo {
    size: u64,
    width: u32,
    height: u32,
    url: String,
    descriptionurl: String,
    thumburl: Option<String>,
    thumbwidth: Option<u32>,
    thumbheight: Option<u32>,
    #[serde(default)]
    extmetadata: BTreeMap<String, Field>,
}

impl ImageInfo {
    fn download_url(&self, quality: DownloadQuality) -> Option<url::Url> {
        let asset = |url: &str| {
            image_url(url, UPLOAD).filter(|u| u.path().starts_with("/wikipedia/commons/"))
        };
        let original = || {
            if self.size > MAX_IMAGE_BYTES as u64 || !suitable(self.width, self.height, quality) {
                return None;
            }
            asset(&self.url)
        };
        let scaled = || {
            let (w, h) = (self.thumbwidth?, self.thumbheight?);
            if w > self.width || h > self.height || !suitable(w, h, quality) {
                return None;
            }
            let url = self.thumburl.as_deref()?;
            asset(url).or_else(|| {
                image_url(url, THUMB).filter(|u| u.path().starts_with("/wikipedia/commons/thumb/"))
            })
        };
        // Explicit UHD is a floor. Display matching still prefers the bandwidth-saving rendition.
        if quality == DownloadQuality::Uhd {
            original().or_else(scaled)
        } else {
            scaled().or_else(original)
        }
    }
}

#[derive(Deserialize)]
struct Field {
    value: String,
}

fn query(http: &SourceHttp, titles: &[String], params: &[(&str, &str)]) -> Result<Vec<Page>> {
    let response = client(http, COMMONS)?
        .get("/w/api.php")
        .query_pair("action", "query")
        .query_pair("format", "json")
        .query_pair("formatversion", "2")
        .query_pair("titles", titles.join("|"))
        .query_pairs(params.iter().copied())
        .send_json::<Response>()
        .map_err(crate::http::request_error)?;
    Ok(response.query.pages)
}

impl Page {
    fn picture_name(&self) -> Option<(String, Date)> {
        let date = self.title.strip_prefix("Template:Potd/")?.parse().ok()?;
        let slot = &self.revisions.first()?.slots.get("main")?.content;
        // The dated template is {{Potd filename|1=File name.jpg|...}}. It is
        // not itself the file page and its illustrations are not the daily image.
        let (name, args) = slot.trim().strip_prefix("{{")?.split_once('|')?;
        if !name
            .trim()
            .replace('_', " ")
            .eq_ignore_ascii_case("Potd filename")
        {
            return None;
        }
        // Dated templates often contain HTML instructions after the filename.
        let arg = args.split("<!--").next()?.split(['|', '}']).next()?.trim();
        let file = match arg.split_once('=') {
            Some((key, name)) if key.trim() == "1" => name.trim(),
            _ => arg,
        };
        let file = file.strip_prefix("File:").unwrap_or(file);
        if file.is_empty() || file.len() > 255 || file.contains(['{', '[', ']']) {
            return None;
        }
        Some((format!("File:{}", file.replace('_', " ")), date))
    }

    fn entry(self, date: Date, quality: DownloadQuality) -> Option<Entry> {
        let info = self.imageinfo.first()?;
        let image = info.download_url(quality)?;
        let field = |key: &str| plain_text(&info.extmetadata.get(key)?.value);
        let author = field("Artist").or_else(|| field("Credit"));
        let license = field("LicenseShortName");
        let credit = [author, license]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let filename = self.title.strip_prefix("File:")?.rsplit_once('.')?.0;
        Some(Entry {
            provider: Provider::Commons,
            date,
            image,
            metadata: SpotlightMetadata {
                title: Some(filename.to_owned()),
                caption: field("ImageDescription"),
                copyright: Some(credit),
                info_url: Some(trusted_url(&info.descriptionurl, COMMONS)?.into()),
                content_id: Some(format!("commons:{}", self.pageid?)),
                ..Default::default()
            }
            .normalized(),
        })
    }
}

pub(super) fn pictures(
    http: &SourceHttp,
    days: u16,
    quality: DownloadQuality,
) -> Result<Vec<Entry>> {
    let today = TimeZone::UTC.to_datetime(Timestamp::now()).date();
    let templates: Vec<_> = std::iter::successors(Some(today), |d| d.yesterday().ok())
        .take(days.into())
        .map(|d| format!("Template:Potd/{d}"))
        .collect();
    let mut dates = BTreeMap::new();
    for chunk in templates.chunks(50) {
        let pages = query(
            http,
            chunk,
            &[
                ("prop", "revisions"),
                ("rvslots", "main"),
                ("rvprop", "content"),
            ],
        )?;
        dates.extend(pages.iter().filter_map(Page::picture_name));
    }
    let width = if quality == DownloadQuality::Hd {
        "1920"
    } else {
        "3840"
    };
    let mut entries = Vec::new();
    for chunk in dates.keys().cloned().collect::<Vec<_>>().chunks(10) {
        let pages = query(
            http,
            chunk,
            &[
                ("prop", "imageinfo"),
                ("iiprop", "url|size|extmetadata"),
                (
                    "iiextmetadatafilter",
                    "Artist|Credit|LicenseShortName|ImageDescription",
                ),
                ("iiextmetadatalanguage", "en"),
                ("iiurlwidth", width),
            ],
        )?;
        entries.extend(pages.into_iter().filter_map(|page| {
            let date = *dates.get(&page.title)?;
            page.entry(date, quality)
        }));
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.date));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dated_template_accepts_numbered_and_unnumbered_filenames() {
        let page = |content| {
            serde_json::from_value::<Page>(serde_json::json!({
                "title":"Template:Potd/2026-04-12",
                "revisions":[{"slots":{"main":{"content":content}}}]
            }))
            .unwrap()
            .picture_name()
        };
        for template in [
            "{{Potd filename|A_lake.jpg|2026|04|12}}",
            "{{Potd filename|1=A lake.jpg|2=2026}}",
            "{{Potd filename|1= A lake.jpg\n<!-- editor notes\n-->|2=2026}}",
            "{{Potd filename|1 = A_lake.jpg <!-- name -->\n<!-- |2=... -->|2=2026}}",
        ] {
            assert_eq!(
                page(template),
                Some(("File:A lake.jpg".into(), Date::constant(2026, 4, 12)))
            );
        }
        assert!(page("{{Unrelated|Map.jpg}}").is_none());
    }

    #[test]
    fn uhd_prefers_the_original_while_automatic_quality_uses_the_display_size() {
        let mut info: ImageInfo = serde_json::from_value(serde_json::json!({
            "url":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Lake.jpg",
            "descriptionurl":"https://commons.wikimedia.org/wiki/File:A_lake.jpg",
            "width":7680,"height":4320,"size":25_000_000,
            "thumburl":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Lake.jpg/3840px-Lake.jpg",
            "thumbwidth":3840,"thumbheight":2160
        })).unwrap();
        let original = info.download_url(DownloadQuality::Uhd).unwrap();
        assert_eq!(original.as_str(), info.url);
        let scaled = info.download_url(DownloadQuality::PreferUhd).unwrap();
        assert_eq!(Some(scaled.as_str()), info.thumburl.as_deref());

        info.thumburl = Some(scaled.as_str().replace(UPLOAD, THUMB));
        let scaled = info.download_url(DownloadQuality::PreferUhd).unwrap();
        assert_eq!(scaled.host_str(), Some("thumb.wikimedia.org"));
        info.size = MAX_IMAGE_BYTES as u64 + 1;
        assert_eq!(
            info.download_url(DownloadQuality::Uhd),
            Some(scaled.clone())
        );
        info.thumburl = Some(format!("{THUMB}/other/invalid.jpg"));
        assert!(info.download_url(DownloadQuality::Uhd).is_none());
        info.thumburl = Some(scaled.to_string());
        info.size = 123456;
        info.width = 12000;
        info.height = 6750;
        assert_eq!(info.download_url(DownloadQuality::Uhd), Some(scaled));
        info.thumbheight = Some(2159);
        assert!(info.download_url(DownloadQuality::Uhd).is_none());

        info.width = 1920;
        info.height = 1080;
        info.thumbheight = Some(2160);
        assert!(info.download_url(DownloadQuality::Uhd).is_none());
    }

    #[test]
    fn only_use_suitable_images_and_preserve_the_license_and_file_page() {
        let entry = |w, h| {
            serde_json::from_value::<Page>(serde_json::json!({
            "title":"File:A lake.jpg","pageid":41,
            "imageinfo":[{"url":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Lake.jpg",
                "descriptionurl":"https://commons.wikimedia.org/wiki/File:A_lake.jpg",
                "width":w,"height":h,"size":1234567,"extmetadata":{
                    "Artist":{"value":"<a>A. Author</a>"}, "LicenseShortName":{"value":"CC BY 4.0"}
                }}]
        })).unwrap().entry(Date::constant(2026,4,12), DownloadQuality::Uhd)
        };
        assert!(entry(1920, 1080).is_none());
        assert!(entry(4000, 5200).is_none());
        let item = entry(4000, 2300).unwrap();
        assert_eq!(
            item.metadata.copyright.as_deref(),
            Some("A. Author · CC BY 4.0")
        );
        assert_eq!(item.metadata.content_id.as_deref(), Some("commons:41"));
        assert!(item.metadata.info_url.unwrap().contains("File:A_lake.jpg"));
    }
}
