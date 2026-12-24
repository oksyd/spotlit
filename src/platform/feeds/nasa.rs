use crate::http::SourceHttp;
use jiff::{
    Timestamp,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use scraper::{Html, Selector};
use serde::Deserialize;

use super::{ASSETS, Entry, NASA, client, image_url, plain_text, trusted_url};
use crate::core::{Provider, Result, SpotlightMetadata, SpotlitError};

#[derive(Deserialize)]
struct Astronomy {
    date: Date,
    post_id: u64,
    title: String,
    permalink: String,
    media_type: String,
    hdurl: Option<String>,
    alt: Option<String>,
    credit: Option<String>,
    copyright: Option<String>,
}

impl Astronomy {
    fn entry(self) -> Option<Entry> {
        if self.media_type != "image" {
            return None;
        }
        let image = image_url(self.hdurl.as_deref()?, ASSETS)?;
        let credit = self
            .credit
            .as_deref()
            .and_then(plain_text)
            .or_else(|| self.copyright.as_deref().and_then(plain_text));
        Some(Entry {
            provider: Provider::NasaApod,
            date: self.date,
            image,
            metadata: SpotlightMetadata {
                title: plain_text(&self.title),
                caption: self.alt.as_deref().and_then(plain_text),
                copyright: credit,
                info_url: trusted_url(&self.permalink, NASA).map(Into::into),
                content_id: Some(format!("nasa_apod:{}", self.post_id)),
                ..Default::default()
            },
        })
    }
}

pub(super) fn inventory_pages(
    http: &SourceHttp,
    provider: Provider,
    days: u16,
) -> impl Iterator<Item = Result<Vec<Entry>>> + '_ {
    let limit = if provider == Provider::NasaApod {
        25
    } else {
        20
    };
    let today = TimeZone::UTC.to_datetime(Timestamp::now()).date();
    let since = today
        .checked_sub(jiff::Span::new().days(days.saturating_sub(1)))
        .unwrap_or(Date::MIN);
    let mut done = false;
    pages(days, limit).map_while(move |(page, size)| {
        if done {
            return None;
        }
        let response = match provider {
            Provider::NasaApod => astronomy(http, page, size),
            Provider::NasaEarth => earth(http, page, size, since),
            _ => return None,
        };
        Some(response.map(|(items, last_page)| {
            done = last_page;
            newest_in_range(items, since, today)
        }))
    })
}

fn newest_in_range(mut items: Vec<Entry>, since: Date, today: Date) -> Vec<Entry> {
    // Publication gaps must not extend the requested number of calendar days.
    items.retain(|item| (since..=today).contains(&item.date));
    items.sort_by_key(|item| std::cmp::Reverse(item.date));
    items
}

fn astronomy(http: &SourceHttp, page: u16, size: u16) -> Result<(Vec<Entry>, bool)> {
    let entries = client(http, NASA)?
        .get("/wp-json/wp/v2/apod-basic")
        .query_pair("per_page", size.to_string())
        .query_pair("page", page.to_string())
        .query_pair(
            "_fields",
            "date,post_id,title,permalink,media_type,hdurl,alt,credit,copyright",
        )
        .send_json::<Vec<Astronomy>>()
        .map_err(crate::http::request_error)?;
    let done = entries.len() < usize::from(size);
    Ok((
        entries.into_iter().filter_map(Astronomy::entry).collect(),
        done,
    ))
}

// APOD silently caps requests at 25. Keep page size fixed across a range so
// page offsets stay correct (30 days = two 15-day pages).
fn pages(days: u16, limit: u16) -> impl Iterator<Item = (u16, u16)> {
    let count = days.div_ceil(limit).max(1);
    (1..=count).map(move |page| (page, days.div_ceil(count)))
}

#[derive(Deserialize)]
struct Rendered {
    rendered: String,
}

#[derive(Deserialize)]
struct Earth {
    id: u64,
    date: DateTime,
    link: String,
    title: Rendered,
    excerpt: Rendered,
    content: Rendered,
}

impl Earth {
    fn entry(self) -> Option<Entry> {
        let page = trusted_url(&self.link, NASA)?;
        if !page.path().starts_with("/earth/earth-observatory/") {
            return None;
        }
        // The WordPress featured image is only a small article thumbnail.
        let document = Html::parse_fragment(&self.content.rendered);
        let links = Selector::parse("a[download][href], .hds-file-list-download a[href]").unwrap();
        let image = document
            .select(&links)
            .filter_map(|a| image_url(a.attr("href")?, ASSETS))
            .filter(|url| url.path().starts_with("/content/dam/science/esd/eo/"))
            .min_by_key(|url| !url.path().contains("_lrg."))?;
        let credits = Selector::parse(".hds-credits").unwrap();
        let credit = document
            .select(&credits)
            .find_map(|node| plain_text(&node.inner_html()))
            .unwrap_or_else(|| "NASA Earth Observatory".into());
        Some(Entry {
            provider: Provider::NasaEarth,
            date: self.date.date(),
            image,
            metadata: SpotlightMetadata {
                title: plain_text(&self.title.rendered),
                caption: plain_text(&self.excerpt.rendered),
                copyright: Some(credit),
                info_url: Some(page.into()),
                content_id: Some(format!("nasa_earth:{}", self.id)),
                ..Default::default()
            },
        })
    }
}

fn earth(http: &SourceHttp, page: u16, per_page: u16, since: Date) -> Result<(Vec<Entry>, bool)> {
    let request = client(http, NASA)?
        .get("/wp-json/wp/v2/posts")
        .query_pair("science-org", "22453")
        .query_pair("_fields", "id,date,title,link,excerpt,content")
        .query_pair("per_page", per_page.to_string())
        .query_pair("page", page.to_string())
        .query_pair(
            "after",
            format!(
                "{}T23:59:59",
                since.yesterday().map_err(SpotlitError::platform)?
            ),
        );
    let response = request.send().map_err(crate::http::request_error)?;
    let entries = response
        .json::<Vec<Earth>>()
        .map_err(SpotlitError::platform)?;
    let done = entries.len() < usize::from(per_page)
        || response
            .headers()
            .get("x-wp-totalpages")
            .and_then(|v| v.to_str().ok()?.parse::<u16>().ok())
            .is_some_and(|count| page >= count);
    Ok((entries.into_iter().filter_map(Earth::entry).collect(), done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_newest_first_and_respect_calendar_boundaries() {
        let date = |day| Date::constant(2026, 12, day);
        let items = [18, 17, 21, 24, 25]
            .into_iter()
            .map(|day| Entry::sample(Provider::NasaEarth, date(day)))
            .collect();
        let items = newest_in_range(items, date(18), date(24));
        assert_eq!(
            items.iter().map(|e| e.date.day()).collect::<Vec<_>>(),
            [24, 21, 18]
        );
    }

    #[test]
    fn apod_lookback_covers_every_requested_day_without_overfetching() {
        for days in [1, 7, 30, 100] {
            let requests: Vec<_> = pages(days, 25).collect();
            assert_eq!(requests.len(), usize::from(days.div_ceil(25)));
            assert_eq!(requests.iter().map(|(_, size)| size).sum::<u16>(), days);
            for (i, &(page, size)) in requests.iter().enumerate() {
                assert_eq!(usize::from(page), i + 1);
                assert_eq!(size, requests[0].1);
                assert!(size <= 25);
            }
        }
    }

    #[test]
    fn apod_skips_videos_and_uses_the_original_not_the_article() {
        let entry = |kind: &str, url: &str| {
            serde_json::from_value::<Astronomy>(serde_json::json!({
                "media_type": kind, "date":"2026-02-01","post_id":23,"title":"Sun &amp; Moon",
                "permalink":"https://science.nasa.gov/image-article/example/", "hdurl":url,
                "credit":"<a href='https://example.org'>A. Author</a>", "alt":"Night sky"
            }))
            .unwrap()
            .entry()
        };
        let url = "https://assets.science.nasa.gov/content/dam/science/sky.jpg";
        assert!(entry("video", url).is_none());
        assert!(
            entry(
                "image",
                "https://assets.science.nasa.gov.example.org/image.jpg"
            )
            .is_none()
        );
        let item = entry("image", url).unwrap();
        assert_eq!(item.image.as_str(), url);
        assert_eq!(item.metadata.title.as_deref(), Some("Sun & Moon"));
        assert_eq!(item.metadata.copyright.as_deref(), Some("A. Author"));
    }

    #[test]
    fn earth_prefers_the_full_download_and_preserves_credits() {
        let item = serde_json::from_value::<Earth>(serde_json::json!({
            "date":"2026-02-01T00:01:00","id":5,"title":{"rendered":"Delta"},
            "link":"https://science.nasa.gov/earth/earth-observatory/delta/",
            "excerpt":{"rendered":"<p>View from orbit.</p>"},
            "content":{"rendered":"<div class='hds-credits'>NASA / Example</div><a download href='https://assets.science.nasa.gov/content/dam/science/esd/eo/a.jpg'></a><a download href='https://assets.science.nasa.gov/content/dam/science/esd/eo/a_lrg.jpg'></a>"}
        })).unwrap().entry().unwrap();
        assert!(item.image.path().ends_with("/a_lrg.jpg"));
        assert_eq!(item.metadata.copyright.as_deref(), Some("NASA / Example"));
        assert_eq!(item.metadata.caption.as_deref(), Some("View from orbit."));
    }
}
