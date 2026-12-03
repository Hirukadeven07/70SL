//! Per-site scrapers.
//!
//! Each source does two things:
//! * **discover** – walk the site's search/category pages and return one
//!   partial [`RawListing`] ("card") per ad currently listed, and
//! * **detail**   – fetch a single ad page and report whether it is still
//!   live, gone, or could not be checked.

pub mod ikman;
pub mod riyasewana;
pub mod sarathiads;

use async_trait::async_trait;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use sl70_core::RawListing;

use crate::http::Fetcher;

/// Result of walking a source's search pages.
#[derive(Debug, Default)]
pub struct Discovery {
    /// One card per ad, de-duplicated by URL, in discovery order.
    pub cards: Vec<RawListing>,
    /// True when every search page was walked without errors or blocks. Only
    /// complete discoveries are trusted to infer that unseen ads have gone.
    pub complete: bool,
    /// The site served an anti-bot / rate-limit page.
    pub blocked: bool,
}

impl Discovery {
    pub fn push(&mut self, card: RawListing) {
        if !self.cards.iter().any(|c| c.source_url == card.source_url) {
            self.cards.push(card);
        }
    }
}

/// Result of fetching one ad page.
#[derive(Debug)]
pub enum Detail {
    /// The ad is live; here is everything we could extract.
    Live(Box<RawListing>),
    /// The source says the ad no longer exists (404/410, redirect, "ad not found").
    Gone(String),
    /// The source exists but is not a vehicle-for-sale ad (e.g. a "wanted" post).
    NotForSale(String),
    /// Anti-bot or rate limiting; stop hitting this source for now.
    Blocked,
    /// Network error or unrecognised page; state unknown.
    Failed(String),
}

#[async_trait]
pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    /// Whether `url` belongs to this source (used to sanity-check stored data).
    fn owns(&self, url: &str) -> bool;
    async fn discover(&self, fetcher: &dyn Fetcher) -> Discovery;
    async fn detail(&self, fetcher: &dyn Fetcher, url: &str) -> Detail;
}

pub fn all_sources(max_pages: u32) -> Vec<Box<dyn Source>> {
    vec![
        Box::new(ikman::Ikman::new(max_pages)),
        Box::new(riyasewana::Riyasewana::new(max_pages)),
        Box::new(sarathiads::Sarathiads::new(max_pages)),
    ]
}

/// Sri Lanka Standard Time (UTC+05:30); listing sites print local times.
pub fn slst() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 30 * 60).unwrap()
}

fn local_to_utc(naive: NaiveDateTime) -> Option<DateTime<Utc>> {
    slst()
        .from_local_datetime(&naive)
        .single()
        .map(|d| d.with_timezone(&Utc))
}

/// Parse absolute dates as printed by Sri Lankan listing sites, in SLST.
///
/// `2026 May 26, 10:37 pm`, `2026-05-26 10:37 pm`, `2026-05-26`, RFC 3339.
pub fn parse_site_datetime(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    let s = s
        .replace(['.', ','], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let upper = s.to_uppercase();
    for fmt in [
        "%Y %b %d %I:%M %p",
        "%Y-%m-%d %I:%M %p",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%d %b %Y %I:%M %p",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(&upper, fmt) {
            return local_to_utc(n);
        }
    }
    for fmt in [
        "%Y-%m-%d", "%Y %b %d", "%d %b %Y", "%d/%m/%Y", "%Y/%m/%d", "%B %d %Y", "%b %d %Y",
    ] {
        if let Ok(d) = NaiveDate::parse_from_str(&upper, fmt) {
            return local_to_utc(d.and_hms_opt(12, 0, 0)?);
        }
    }
    None
}

/// Parse relative card dates: `5m ago`, `1h ago`, `2 days ago`, `Today`,
/// `Yesterday`, or a month-day such as `May 26` (assumed within the last year).
pub fn parse_relative_date(raw: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "just now" || s == "now" {
        return Some(now);
    }
    if s == "today" {
        return Some(now);
    }
    if s == "yesterday" {
        return Some(now - Duration::days(1));
    }
    if let Some(rest) = s.strip_suffix("ago") {
        let rest = rest.trim();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let n: i64 = digits.parse().ok()?;
        let unit = rest[digits.len()..].trim();
        let d = match unit.chars().next()? {
            's' => Duration::seconds(n),
            'm' if unit.starts_with("mo") => Duration::days(30 * n),
            'm' => Duration::minutes(n),
            'h' => Duration::hours(n),
            'd' => Duration::days(n),
            'w' => Duration::weeks(n),
            'y' => Duration::days(365 * n),
            _ => return None,
        };
        return Some(now - d);
    }
    if let Some(abs) = parse_site_datetime(raw) {
        return Some(abs);
    }
    // "May 26" / "26 May": assume the most recent such date not in the future.
    let local_now = now.with_timezone(&slst());
    let year = local_now.format("%Y").to_string();
    for fmt in ["%b %d %Y", "%d %b %Y", "%B %d %Y"] {
        let candidate = format!("{} {year}", raw.trim());
        if let Ok(d) = NaiveDate::parse_from_str(&candidate, fmt) {
            let mut dt = local_to_utc(d.and_hms_opt(12, 0, 0)?)?;
            if dt > now + Duration::days(1) {
                let prev = d.with_year_checked(-1)?;
                dt = local_to_utc(prev.and_hms_opt(12, 0, 0)?)?;
            }
            return Some(dt);
        }
    }
    None
}

trait WithYear {
    fn with_year_checked(self, delta: i32) -> Option<NaiveDate>;
}

impl WithYear for NaiveDate {
    fn with_year_checked(self, delta: i32) -> Option<NaiveDate> {
        use chrono::Datelike;
        self.with_year(self.year() + delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_dates_are_slst() {
        let d = parse_site_datetime("2026 May 26, 10:37 pm").unwrap();
        assert_eq!(d.to_rfc3339(), "2026-05-26T17:07:00+00:00");
        let d = parse_site_datetime("2026-05-26 10:37 pm").unwrap();
        assert_eq!(d.to_rfc3339(), "2026-05-26T17:07:00+00:00");
        let d = parse_site_datetime("2026-12-03T23:12:48+05:30").unwrap();
        assert_eq!(d.to_rfc3339(), "2026-12-03T17:42:48+00:00");
        assert!(parse_site_datetime("whenever").is_none());
    }

    #[test]
    fn relative_dates() {
        let now = Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, 0).unwrap();
        assert_eq!(
            parse_relative_date("1h ago", now),
            Some(now - Duration::hours(1))
        );
        assert_eq!(
            parse_relative_date("5 mins ago", now),
            Some(now - Duration::minutes(5))
        );
        assert_eq!(
            parse_relative_date("2 days ago", now),
            Some(now - Duration::days(2))
        );
        assert_eq!(
            parse_relative_date("Yesterday", now),
            Some(now - Duration::days(1))
        );
        let may = parse_relative_date("May 26", now).unwrap();
        assert_eq!(may.date_naive().to_string(), "2026-05-26");
        // A month-day in the future belongs to last year.
        let dec = parse_relative_date("Dec 25", now).unwrap();
        assert_eq!(dec.date_naive().to_string(), "2025-12-25");
        assert_eq!(parse_relative_date("", now), None);
    }
}
