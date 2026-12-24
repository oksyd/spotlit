use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::http::SourceHttp;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::bing;
pub(crate) use super::bing::DownloadQuality;
use crate::core::{Result, SpotlightMetadata, SpotlitError, bing_identity};

pub(crate) struct Entry {
    pub date: Date,
    base: String,
    pub metadata: SpotlightMetadata,
}

impl Entry {
    pub fn slug(&self) -> &str {
        bing_identity(&self.base).expect("validated archive ID").0
    }

    pub fn download(&self, http: &SourceHttp, path: &Path, quality: DownloadQuality) -> Result<()> {
        self.download_with(quality, |url, uhd| {
            bing::download_image(http, url, path, uhd)
        })
    }

    fn download_with(
        &self,
        quality: DownloadQuality,
        mut download: impl FnMut(&str, bool) -> Result<()>,
    ) -> Result<()> {
        if quality != DownloadQuality::Hd {
            match download(&format!("{}_UHD.jpg", self.base), true) {
                Ok(()) => return Ok(()),
                Err(error) if quality == DownloadQuality::Uhd => return Err(error),
                Err(error) => tracing::debug!(%error, "historical UHD request failed; trying HD"),
            }
        }
        download(&format!("{}_1920x1080.jpg", self.base), false)
    }
}

// Only validated Bing IDs enter the download plan. Never download a URL supplied by the index.
fn us_base(base: &str) -> Option<&str> {
    let base = base.split('&').next()?;
    let (_, market) = bing_identity(base)?;
    market.eq_ignore_ascii_case("en-US").then_some(base)
}

#[derive(Deserialize)]
struct MonthlyImage {
    date: Date,
    bing_url: Option<String>,
    title: Option<String>,
    subtitle: Option<String>,
    caption: Option<String>,
    copyright: Option<String>,
    description: Option<String>,
}

impl MonthlyImage {
    fn entry(self) -> Option<Entry> {
        let url = self.bing_url.as_deref()?;
        let path = url
            .strip_prefix("https://bing.com")
            .or_else(|| url.strip_prefix(bing::BING_HOST))?;
        let (base, size) = path.split('&').next()?.rsplit_once('_')?;
        if !matches!(size, "UHD.jpg" | "1920x1080.jpg") {
            return None;
        }
        let base = us_base(base)?.to_owned();
        let scene = self
            .title
            .clone()
            .and_then(bing::non_empty)
            .or(self.subtitle);
        let credit = self.copyright.and_then(bing::non_empty).map(|s| {
            if s.starts_with('©') {
                s
            } else {
                format!("© {s}")
            }
        });
        let copyright = match (scene, credit) {
            (Some(scene), Some(credit)) => Some(format!("{scene} ({credit})")),
            (scene, credit) => scene.or(credit),
        };
        Some(Entry {
            date: self.date,
            metadata: SpotlightMetadata {
                title: self.caption.and_then(bing::non_empty).or(self.title),
                caption: self.description,
                copyright,
                content_id: Some(base.clone()),
                ..Default::default()
            },
            base,
        })
    }
}

fn monthly(http: &SourceHttp, year: i16, month: i8) -> Result<Vec<Entry>> {
    let images = bing::client_for(http, "https://bing.npanuhin.me")?
        .get(format!("/US-en.{year:04}.{month:02}.min.json"))
        .send_json::<Vec<MonthlyImage>>()
        .map_err(|e| SpotlitError::platform(format!("read Bing monthly index: {e}")))?;
    Ok(images.into_iter().filter_map(MonthlyImage::entry).collect())
}

fn recent(http: &SourceHttp) -> Result<Vec<Entry>> {
    Ok(bing::fetch_latest_bing_archive(http, "en-US")?
        .images
        .into_iter()
        .filter_map(|image| {
            let base = us_base(image.urlbase.as_deref()?)?.to_owned();
            let date = Date::strptime("%Y%m%d", image.startdate.as_deref()?).ok()?;
            Some(Entry {
                date,
                metadata: SpotlightMetadata {
                    content_id: Some(base.clone()),
                    spotlight_id: image.hsh,
                    title: image.title,
                    copyright: image.copyright,
                    ..Default::default()
                },
                base,
            })
        })
        .collect())
}

pub(crate) struct Inventory {
    pub entries: Vec<Entry>,
    pub unavailable: usize,
}

pub(crate) fn inventory(http: &SourceHttp, days: u16) -> Result<Inventory> {
    let timezone =
        TimeZone::get("America/Los_Angeles").map_err(|e| SpotlitError::platform(e.to_string()))?;
    collect(
        timezone.to_datetime(Timestamp::now()).date(),
        days,
        |year, month| monthly(http, year, month),
        || recent(http),
    )
}

fn collect(
    end: Date,
    days: u16,
    mut month: impl FnMut(i16, i8) -> Result<Vec<Entry>>,
    mut latest: impl FnMut() -> Result<Vec<Entry>>,
) -> Result<Inventory> {
    if !matches!(days, 7 | 30 | 100) {
        return Err(SpotlitError::platform("invalid Bing history range"));
    }
    let dates: Vec<_> = std::iter::successors(Some(end), |date| date.yesterday().ok())
        .take(days.into())
        .collect();
    let start = *dates.last().expect("nonempty date range");
    let mut found = BTreeMap::new();
    if days == 7
        && let Ok(entries) = latest()
    {
        found.extend(entries.into_iter().map(|e| (e.date, e)));
    }
    let months: BTreeSet<_> = dates
        .iter()
        .filter(|d| !found.contains_key(d))
        .map(|d| (d.year(), d.month()))
        .collect();
    for (y, m) in months {
        match month(y, m) {
            Ok(entries) => {
                for entry in entries {
                    found.entry(entry.date).or_insert(entry);
                }
            }
            Err(error) => tracing::warn!(%error, y, m, "Bing monthly index unavailable"),
        }
    }
    if days != 7 && dates.iter().take(7).any(|d| !found.contains_key(d)) {
        match latest() {
            Ok(entries) => {
                for entry in entries {
                    found.entry(entry.date).or_insert(entry);
                }
            }
            Err(error) => tracing::warn!(%error, "recent Bing index unavailable"),
        }
    }
    let entries: Vec<_> = found
        .into_iter()
        .rev()
        .filter(|(d, _)| (start..=end).contains(d))
        .map(|(_, e)| e)
        .collect();
    if entries.is_empty() {
        return Err(SpotlitError::platform(
            "no US Bing archive entries available",
        ));
    }
    Ok(Inventory {
        unavailable: dates.len() - entries.len(),
        entries,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    fn entry(date: Date) -> Entry {
        let base = format!("/th?id=OHR.Test{}_EN-US123", date.day());
        Entry {
            date,
            base,
            metadata: Default::default(),
        }
    }

    #[test]
    fn week_uses_one_official_request_when_complete() -> Result<()> {
        let end = Date::constant(2026, 1, 3);
        let result = collect(
            end,
            7,
            |_, _| panic!("unnecessary monthly request"),
            || {
                Ok(std::iter::successors(Some(end), |d| d.yesterday().ok())
                    .take(7)
                    .map(entry)
                    .collect())
            },
        )?;
        assert_eq!(result.entries.len(), 7);
        assert_eq!(result.entries[0].date, end);
        assert_eq!(result.unavailable, 0);
        Ok(())
    }

    #[test]
    fn long_window_limits_month_requests_and_reports_index_gaps() -> Result<()> {
        let mut months = vec![];
        let end = Date::constant(2026, 2, 2);
        let mut official = 0;
        let result = collect(
            end,
            100,
            |y, m| {
                months.push((y, m));
                Ok(vec![entry(Date::new(y, m, 1).unwrap())])
            },
            || {
                official += 1;
                Ok(vec![
                    entry(end),
                    entry(Date::constant(2026, 2, 1)),
                    entry(Date::constant(2026, 2, 3)),
                ])
            },
        )?;
        assert_eq!(
            months,
            [(2025, 10), (2025, 11), (2025, 12), (2026, 1), (2026, 2)]
        );
        assert_eq!(official, 1);
        assert_eq!(result.entries.len(), 5);
        assert_eq!(result.entries[0].date, end);
        assert_eq!(result.unavailable, 95);
        Ok(())
    }

    #[test]
    fn only_automatic_uhd_may_request_hd_after_a_failed_uhd_download() {
        let item = entry(Date::constant(2026, 11, 1));
        for (quality, valid_uhd, success, expected) in [
            (DownloadQuality::Uhd, true, true, vec![true]),
            (DownloadQuality::Uhd, false, false, vec![true]),
            (DownloadQuality::PreferUhd, true, true, vec![true]),
            (DownloadQuality::PreferUhd, false, true, vec![true, false]),
            (DownloadQuality::Hd, false, true, vec![false]),
        ] {
            let mut requests = vec![];
            let result = item.download_with(quality, |url, uhd| {
                assert_eq!(
                    url,
                    if uhd {
                        "/th?id=OHR.Test1_EN-US123_UHD.jpg"
                    } else {
                        "/th?id=OHR.Test1_EN-US123_1920x1080.jpg"
                    }
                );
                requests.push(uhd);
                if uhd && !valid_uhd {
                    Err(SpotlitError::platform("not UHD"))
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.is_ok(), success);
            assert_eq!(requests, expected);
        }
    }

    #[test]
    fn thirty_day_complete_month_needs_no_recent_request() -> Result<()> {
        let result = collect(
            Date::constant(2026, 11, 30),
            30,
            |y, m| {
                assert_eq!((y, m), (2026, 11));
                Ok((1..=30)
                    .map(|d| entry(Date::constant(2026, 11, d)))
                    .collect())
            },
            || panic!("month already covers the range"),
        )?;
        assert_eq!(result.unavailable, 0);
        Ok(())
    }

    #[test]
    fn monthly_record_keeps_scene_and_credit_and_only_accepts_us_bing_ids() {
        let parse = |url: &str| {
            serde_json::from_value::<MonthlyImage>(serde_json::json!({
                "date":"2026-11-01","title":"Harbor, Maine","caption":"Morning light",
                "subtitle":"A day at sea","copyright":"© A. Example / Agency","bing_url":url,
                "url":"https://example.org/never-use.jpg"
            }))
            .unwrap()
            .entry()
        };
        let item = parse("https://bing.com/th?id=OHR.Harbor_EN-US123_UHD.jpg").unwrap();
        assert_eq!(item.slug(), "Harbor");
        assert_eq!(item.metadata.title.as_deref(), Some("Morning light"));
        assert_eq!(
            item.metadata.copyright.as_deref(),
            Some("Harbor, Maine (© A. Example / Agency)")
        );
        for bad in [
            "https://bing.com.example/th?id=OHR.Harbor_EN-US123_UHD.jpg",
            "https://bing.com/th?id=OHR.Harbor_ZH-CN123_UHD.jpg",
            "https://bing.com/th?id=OHR./file_EN-US123_UHD.jpg",
            "https://bing.com/th?id=OHR.Harbor_EN-US123_other.jpg",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
