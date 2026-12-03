//! riyasewana.com
//!
//! Server-rendered HTML.
//! * Search pages: `ul.v-list > li.v-card` with title / price / year / town /
//!   mileage / relative date; pagination via a "Next" link.
//! * Ad pages: `h1`, `.price-amount`, `.detail-row` label/value pairs
//!   (including "Ad Date"), `.dt-thumb[data-full]` images, `.more-card-body`.
//!
//! riyasewana sits behind Cloudflare and rate-limits aggressively; a block
//! page stops the run for this source rather than being worked around.

use async_trait::async_trait;
use chrono::Utc;
use scraper::Html;
use sl70_core::RawListing;

use super::{parse_relative_date, parse_site_datetime, Detail, Discovery, Source};
use crate::html::{absolutize, first_attr, first_text, multiline_text, sel, text};
use crate::http::Fetcher;

pub const BASE: &str = "https://riyasewana.com";

const SEARCHES: &[&str] = &["/search/jeep", "/search/suvs", "/search/pickups"];

pub struct Riyasewana {
    max_pages: u32,
}

impl Riyasewana {
    pub fn new(max_pages: u32) -> Self {
        Self { max_pages }
    }
}

fn page_url(path: &str, page: u32) -> String {
    if page <= 1 {
        format!("{BASE}{path}")
    } else {
        format!("{BASE}{path}?page={page}")
    }
}

/// Canonical ad URL: absolute https, no query/fragment.
pub fn canonical(href: &str) -> Option<String> {
    let abs = absolutize(BASE, href)?;
    let mut u = url::Url::parse(&abs).ok()?;
    if !u.path().starts_with("/buy/") {
        return None;
    }
    u.set_query(None);
    u.set_scheme("https").ok()?;
    if u.host_str() == Some("www.riyasewana.com") {
        u.set_host(Some("riyasewana.com")).ok()?;
    }
    Some(u.to_string())
}

/// Parse a search page: (cards, has_next_page).
pub fn parse_search(html: &str) -> (Vec<RawListing>, bool) {
    let doc = Html::parse_document(html);
    let now = Utc::now();
    let mut cards = Vec::new();
    for li in doc.select(&sel("ul.v-list li.v-card")) {
        let link = li
            .select(&sel(".v-card-title a[href]"))
            .next()
            .or_else(|| li.select(&sel("a[href*='/buy/']")).next());
        let Some(link) = link else { continue };
        let Some(url) = link.value().attr("href").and_then(canonical) else {
            continue;
        };
        // The anchor's title attribute carries the year ("Jeep Wrangler 2015 SUV").
        let title = link
            .value()
            .attr("title")
            .map(str::to_string)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| text(link));
        let field = |s: &str| {
            li.select(&sel(s))
                .next()
                .map(text)
                .filter(|t| !t.is_empty())
        };

        let mut card = RawListing {
            source: "riyasewana".into(),
            source_id: url.rsplit('-').next().map(str::to_string),
            source_url: url,
            title,
            price: field(".v-card-price"),
            year: field(".v-card-year"),
            posted_at: field(".v-card-date").and_then(|d| parse_relative_date(&d, now)),
            ..Default::default()
        };
        // "<pin>Maharagama · <km>69,000 km"
        if let Some(meta) = field(".v-card-meta") {
            for part in meta.split('·').map(str::trim).filter(|p| !p.is_empty()) {
                if part.to_lowercase().ends_with("km") {
                    card.mileage = Some(part.to_string());
                } else {
                    card.location = Some(part.to_string());
                }
            }
        }
        if let Some(src) = li
            .select(&sel(".v-card-img img"))
            .next()
            .and_then(|i| i.value().attr("src"))
        {
            // Thumbnails live at /thumb/thumb<name>; full images at /uploads/<name>.
            if let Some(full) = absolutize(BASE, src) {
                card.image_urls = vec![full.replace("/thumb/thumb", "/uploads/")];
            }
        }
        if !cards
            .iter()
            .any(|c: &RawListing| c.source_url == card.source_url)
        {
            cards.push(card);
        }
    }
    let has_next = doc
        .select(&sel(".pagination a[href]"))
        .any(|a| text(a).to_lowercase().starts_with("next"));
    (cards, has_next)
}

fn looks_removed(body: &str) -> bool {
    let lower = body.to_lowercase();
    [
        "ad not found",
        "this ad has been removed",
        "ad has been deleted",
        "no longer available",
        "ad expired",
        "page not found",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

/// Parse an ad page.
pub fn parse_detail(url: &str, status: u16, final_url: &str, html: &str) -> Detail {
    if matches!(status, 404 | 410) {
        return Detail::Gone(format!("HTTP {status}"));
    }
    if !final_url.contains("/buy/") {
        return Detail::Gone(format!("redirected to {final_url}"));
    }
    let doc = Html::parse_document(html);
    let title = first_text(&doc, "h1");
    let has_details = doc.select(&sel(".detail-row")).next().is_some();
    let (Some(title), true) = (title, has_details) else {
        if looks_removed(html) {
            return Detail::Gone("ad removed page".into());
        }
        return Detail::Failed("ad page layout not recognised".into());
    };

    let mut raw = RawListing {
        source: "riyasewana".into(),
        source_url: canonical(url).unwrap_or_else(|| url.to_string()),
        source_id: url.rsplit('-').next().map(str::to_string),
        title,
        price: first_text(&doc, ".price-amount"),
        ..Default::default()
    };
    for row in doc.select(&sel(".detail-row")) {
        let label = row.select(&sel(".detail-label")).next().map(text);
        let value = row.select(&sel(".detail-value")).next().map(text);
        let (Some(label), Some(value)) = (label, value) else {
            continue;
        };
        let value = Some(value).filter(|v| !v.is_empty() && v != "-");
        match label.to_lowercase().trim_end_matches(':').trim() {
            "location" => raw.location = value,
            "year" | "manufactured year" | "yom" => raw.year = value,
            "mileage" => raw.mileage = value,
            "make" | "brand" => raw.make = value,
            "model" => raw.model = value,
            "gear" | "transmission" => raw.transmission = value,
            "fuel type" | "fuel" => raw.fuel = value,
            "condition" => raw.condition = value,
            "ad date" | "posted on" | "date" => {
                raw.posted_at = value.as_deref().and_then(parse_site_datetime)
            }
            _ => {}
        }
    }
    if raw.posted_at.is_none() {
        // "Posted by X · 2026-05-26 10:37 pm, Nittambuwa"
        if let Some(info) = first_text(&doc, ".seller-info") {
            if let Some(rest) = info.split('·').nth(1) {
                let date = rest.split(',').next().unwrap_or(rest);
                raw.posted_at = parse_site_datetime(date);
            }
        }
    }
    // The h1 ends with the category ("... SUV (Used)") which helps classification.
    raw.body_hint = raw
        .title
        .split_whitespace()
        .rev()
        .find(|w| ["suv", "pickup", "jeep"].contains(&w.to_lowercase().as_str()))
        .map(str::to_string);

    let mut images: Vec<String> = doc
        .select(&sel(".dt-thumb[data-full]"))
        .filter_map(|t| t.value().attr("data-full"))
        .filter_map(|s| absolutize(BASE, s))
        .collect();
    if images.is_empty() {
        if let Some(main) = first_attr(&doc, "#mainImg", "src").and_then(|s| absolutize(BASE, &s)) {
            images.push(main);
        }
    }
    raw.image_urls = images;
    raw.description = doc
        .select(&sel(".more-card-body"))
        .next()
        .map(multiline_text)
        .filter(|t| !t.trim().is_empty());
    Detail::Live(Box::new(raw))
}

#[async_trait]
impl Source for Riyasewana {
    fn name(&self) -> &'static str {
        "riyasewana"
    }

    fn owns(&self, url: &str) -> bool {
        url.starts_with("https://riyasewana.com/") || url.starts_with("https://www.riyasewana.com/")
    }

    async fn discover(&self, fetcher: &dyn Fetcher) -> Discovery {
        let mut out = Discovery {
            complete: true,
            ..Default::default()
        };
        for path in SEARCHES {
            let mut page = 1;
            loop {
                let url = page_url(path, page);
                let resp = match fetcher.get(&url).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(%url, error = %e, "riyasewana search failed");
                        out.complete = false;
                        break;
                    }
                };
                if resp.blocked() {
                    tracing::warn!(%url, status = resp.status, "riyasewana blocked/rate-limited; stopping discovery");
                    out.blocked = true;
                    out.complete = false;
                    return out;
                }
                let (cards, has_next) = parse_search(&resp.body);
                if cards.is_empty() {
                    if page == 1 {
                        tracing::warn!(%url, "riyasewana search page had no listings");
                        out.complete = false;
                    }
                    break;
                }
                let before = out.cards.len();
                for c in cards {
                    out.push(c);
                }
                // Stop if the site served a page we have already fully seen
                // (out-of-range pages can repeat the last page).
                if out.cards.len() == before || !has_next || page >= self.max_pages {
                    break;
                }
                page += 1;
            }
        }
        out
    }

    async fn detail(&self, fetcher: &dyn Fetcher, url: &str) -> Detail {
        match fetcher.get(url).await {
            Err(e) => Detail::Failed(e.to_string()),
            Ok(p) if p.blocked() && !p.gone() => Detail::Blocked,
            Ok(p) => parse_detail(url, p.status, &p.final_url, &p.body),
        }
    }
}
