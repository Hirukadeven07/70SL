//! ikman.lk
//!
//! ikman renders every page server-side and embeds the full page state as
//! `window.initialData = {...}`. Reading that JSON is far more reliable than
//! CSS selectors and needs no browser.
//!
//! * Search pages: `serp.ads.data.{ads, topAds, paginationData}`.
//! * Ad pages:     `adDetail.data.ad` (status, adDate, deactivates, properties...).
//! * Removed ads answer HTTP 410 (or 404) with `adDetail.type == "Failure"`.

use async_trait::async_trait;
use serde_json::Value;
use sl70_core::RawListing;

use super::{parse_site_datetime, Detail, Discovery, Source};
use crate::http::Fetcher;

pub const BASE: &str = "https://ikman.lk";

/// Keyword searches over the Vehicles category. ikman's keyword search also
/// matches other categories (fridges for "double cab"!), so results are
/// filtered by category and ad type below.
const QUERIES: &[&str] = &[
    "4x4",
    "4wd",
    "double cab",
    "hilux",
    "prado",
    "land cruiser",
    "fortuner",
    "pajero",
    "montero",
    "triton",
    "navara",
    "ranger",
    "d-max",
    "defender",
    "wrangler",
    "jimny",
];

/// Category pages walked in addition to keyword searches.
const BROWSE: &[&str] = &["/en/ads/sri-lanka/cars?enum.body=suv-4x4"];

/// ikman categories that can contain 4x4s / SUVs / double cabs.
const VEHICLE_CATEGORIES: &[&str] = &["Cars", "Lorries & Trucks", "Vans"];

/// ikman image IDs need a size suffix to resolve to a real image.
const IMAGE_SIZE: &str = "620/466/fitted.jpg";

pub struct Ikman {
    max_pages: u32,
}

impl Ikman {
    pub fn new(max_pages: u32) -> Self {
        Self { max_pages }
    }

    fn search_urls(page: u32) -> Vec<String> {
        let mut out: Vec<String> = QUERIES
            .iter()
            .map(|q| {
                format!(
                    "{BASE}/en/ads/sri-lanka/vehicles?query={}&page={page}",
                    q.replace(' ', "%20")
                )
            })
            .collect();
        out.extend(BROWSE.iter().map(|p| format!("{BASE}{p}&page={page}")));
        out
    }
}

/// Extract the `window.initialData` JSON object from an ikman page.
pub fn initial_data(html: &str) -> Option<Value> {
    let marker = "window.initialData";
    let start = html.find(marker)?;
    let rest = &html[start + marker.len()..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
    stream.next()?.ok()
}

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn ad_url(slug: &str) -> String {
    format!("{BASE}/en/ad/{slug}")
}

fn image_url(base: &str, slug: &str, id: &str) -> String {
    format!("{}/{slug}/{id}/{IMAGE_SIZE}", base.trim_end_matches('/'))
}

fn is_vehicle_for_sale(ad: &Value) -> bool {
    let ad_type_ok = s(ad, "adType")
        .or_else(|| s(ad, "type"))
        .map(|t| t == "for_sale")
        .unwrap_or(true);
    let category_ok = ad
        .get("category")
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .map(|n| VEHICLE_CATEGORIES.contains(&n))
        .unwrap_or(true);
    ad_type_ok && category_ok
}

/// Build a card from one search result.
pub fn card_from_search(ad: &Value) -> Option<RawListing> {
    if !is_vehicle_for_sale(ad) {
        return None;
    }
    let slug = s(ad, "slug")?;
    let title = s(ad, "title")?;
    let mut card = RawListing {
        source: "ikman".into(),
        source_url: ad_url(&slug),
        source_id: s(ad, "id"),
        title,
        price: s(ad, "price"),
        location: s(ad, "location"),
        ..Default::default()
    };
    // "92,000 km | SUV / 4x4 | Used"
    if let Some(details) = s(ad, "details") {
        for part in details.split('|').map(str::trim).filter(|p| !p.is_empty()) {
            let lower = part.to_lowercase();
            if lower.ends_with("km") {
                card.mileage = Some(part.to_string());
            } else if ["used", "brand new", "new", "reconditioned", "import"]
                .contains(&lower.as_str())
            {
                card.condition = Some(part.to_string());
            } else {
                card.body_hint = Some(part.to_string());
            }
        }
    }
    if let Some(images) = ad.get("images") {
        let base = s(images, "base_uri").unwrap_or_else(|| "https://i.ikman-st.com".into());
        if let Some(ids) = images.get("ids").and_then(Value::as_array) {
            card.image_urls = ids
                .iter()
                .filter_map(Value::as_str)
                .map(|id| image_url(&base, &slug, id))
                .collect();
        }
    }
    Some(card)
}

/// Parse one search page: (cards, total_pages).
pub fn parse_search(html: &str) -> Option<(Vec<RawListing>, u32)> {
    let data = initial_data(html)?;
    let ads = data.pointer("/serp/ads/data")?;
    let mut cards = Vec::new();
    for key in ["topAds", "ads"] {
        if let Some(list) = ads.get(key).and_then(Value::as_array) {
            cards.extend(list.iter().filter_map(card_from_search));
        }
    }
    let pag = ads.get("paginationData");
    let total = pag
        .and_then(|p| p.get("total"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let size = pag
        .and_then(|p| p.get("pageSize"))
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .unwrap_or(25);
    Some((cards, total.div_ceil(size) as u32))
}

/// Parse an ad page.
pub fn parse_detail(url: &str, status: u16, html: &str) -> Detail {
    if matches!(status, 404 | 410) {
        return Detail::Gone(format!("HTTP {status}"));
    }
    let Some(data) = initial_data(html) else {
        return Detail::Failed("no initialData on ad page".into());
    };
    let Some(detail) = data.get("adDetail") else {
        return Detail::Failed("no adDetail".into());
    };
    if detail.get("type").and_then(Value::as_str) == Some("Failure") {
        let code = detail
            .pointer("/error/status")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        return if matches!(code, 404 | 410) {
            Detail::Gone(format!("ikman error {code}"))
        } else {
            Detail::Failed(format!("ikman error {code}"))
        };
    }
    let Some(ad) = detail.pointer("/data/ad") else {
        return Detail::Failed("no adDetail.data.ad".into());
    };
    if let Some(st) = s(ad, "status") {
        if st != "published" {
            return Detail::Gone(format!("status {st}"));
        }
    }
    if !is_vehicle_for_sale(ad) {
        return Detail::NotForSale("not a vehicle for sale".into());
    }
    let Some(title) = s(ad, "title") else {
        return Detail::Failed("ad has no title".into());
    };
    let slug = s(ad, "slug");

    let mut raw = RawListing {
        source: "ikman".into(),
        source_url: slug
            .as_deref()
            .map(ad_url)
            .unwrap_or_else(|| url.to_string()),
        source_id: s(ad, "id"),
        title,
        description: s(ad, "description"),
        price: ad
            .pointer("/money/amount")
            .and_then(Value::as_str)
            .map(str::to_string),
        posted_at: s(ad, "adDate").as_deref().and_then(parse_site_datetime),
        expires_at: s(ad, "deactivates")
            .as_deref()
            .and_then(parse_site_datetime),
        district: ad
            .pointer("/area/name")
            .and_then(Value::as_str)
            .map(str::to_string),
        location: ad
            .pointer("/location/name")
            .and_then(Value::as_str)
            .map(str::to_string),
        ..Default::default()
    };
    if let Some(props) = ad.get("properties").and_then(Value::as_array) {
        for p in props {
            let (Some(key), Some(value)) = (s(p, "key"), s(p, "value")) else {
                continue;
            };
            match key.as_str() {
                "brand" => raw.make = Some(value),
                "model" => raw.model = Some(value),
                "model_year" => raw.year = Some(value),
                "condition" => raw.condition = Some(value),
                "transmission" => raw.transmission = Some(value),
                "body" => raw.body_hint = Some(value),
                "fuel_type" => raw.fuel = Some(value),
                "mileage" => raw.mileage = Some(value),
                _ => {}
            }
        }
    }
    if let Some(meta) = ad.pointer("/images/meta").and_then(Value::as_array) {
        raw.image_urls = meta
            .iter()
            .filter_map(|m| s(m, "src"))
            .map(|src| format!("{}/{IMAGE_SIZE}", src.trim_end_matches('/')))
            .collect();
    }
    Detail::Live(Box::new(raw))
}

#[async_trait]
impl Source for Ikman {
    fn name(&self) -> &'static str {
        "ikman"
    }

    fn owns(&self, url: &str) -> bool {
        url.starts_with("https://ikman.lk/") || url.starts_with("https://www.ikman.lk/")
    }

    async fn discover(&self, fetcher: &dyn Fetcher) -> Discovery {
        let mut out = Discovery {
            complete: true,
            ..Default::default()
        };
        let searches = Self::search_urls(1).len();
        for idx in 0..searches {
            let mut page = 1;
            loop {
                let url = Self::search_urls(page).swap_remove(idx);
                let resp = match fetcher.get(&url).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(%url, error = %e, "ikman search failed");
                        out.complete = false;
                        break;
                    }
                };
                if resp.blocked() {
                    tracing::warn!(%url, "ikman blocked/rate-limited; stopping discovery");
                    out.blocked = true;
                    out.complete = false;
                    return out;
                }
                let Some((cards, pages)) = parse_search(&resp.body) else {
                    tracing::warn!(%url, status = resp.status, "ikman search page not understood");
                    out.complete = false;
                    break;
                };
                let n = cards.len();
                for c in cards {
                    out.push(c);
                }
                if n == 0 || page >= pages || page >= self.max_pages {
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
            Ok(p) => parse_detail(url, p.status, &p.body),
        }
    }
}
