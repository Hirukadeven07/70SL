//! sarathiads.lk
//!
//! NOTE: the live site could not be reached while this scraper was written,
//! so it does not rely on site-specific CSS classes. Detail pages are read in
//! order of reliability:
//!   1. schema.org JSON-LD (`Vehicle` / `Car` / `Product` with `offers`),
//!   2. OpenGraph meta tags,
//!   3. generic label/value markup (`table tr`, `dl`, `li` with "Label: value").
//!
//! Search pages: any same-site link whose path looks like an ad (ends with a
//! numeric ID or contains `/ad/`), excluding category/pagination links.

use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::Html;
use serde_json::Value;
use sl70_core::RawListing;

use super::{parse_site_datetime, Detail, Discovery, Source};
use crate::html::{absolutize, first_attr, first_text, multiline_text, sel, text};
use crate::http::Fetcher;

pub const BASE: &str = "https://www.sarathiads.lk";

const SEARCHES: &[&str] = &["/vehicles/cars/jeep-suv-van", "/vehicles/cars/double-cab"];

static AD_PATH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(/ad/|/ads/|/listing/|/item/|[-/]\d{4,}(?:\.html?)?/?$)").unwrap()
});

pub struct Sarathiads {
    max_pages: u32,
}

impl Sarathiads {
    pub fn new(max_pages: u32) -> Self {
        Self { max_pages }
    }
}

fn is_same_site(u: &url::Url) -> bool {
    matches!(
        u.host_str(),
        Some("www.sarathiads.lk") | Some("sarathiads.lk")
    )
}

/// Canonical ad URL or `None` if `href` is not an ad link.
pub fn ad_link(base: &str, href: &str) -> Option<String> {
    let abs = absolutize(base, href)?;
    let mut u = url::Url::parse(&abs).ok()?;
    if !is_same_site(&u) || !AD_PATH.is_match(u.path()) {
        return None;
    }
    if SEARCHES
        .iter()
        .any(|s| u.path().trim_end_matches('/') == *s)
    {
        return None;
    }
    u.set_query(None);
    u.set_fragment(None);
    u.set_scheme("https").ok()?;
    u.set_host(Some("www.sarathiads.lk")).ok()?;
    Some(u.to_string())
}

pub fn parse_search(page_url: &str, html: &str) -> (Vec<RawListing>, bool) {
    let doc = Html::parse_document(html);
    let mut cards: Vec<RawListing> = Vec::new();
    for a in doc.select(&sel("a[href]")) {
        let Some(url) = a.value().attr("href").and_then(|h| ad_link(page_url, h)) else {
            continue;
        };
        let title = a
            .value()
            .attr("title")
            .map(str::to_string)
            .unwrap_or_else(|| text(a));
        if let Some(existing) = cards.iter_mut().find(|c| c.source_url == url) {
            if existing.title.len() < title.len() {
                existing.title = title;
            }
            continue;
        }
        cards.push(RawListing {
            source: "sarathiads".into(),
            source_url: url,
            title,
            ..Default::default()
        });
    }
    let has_next = doc
        .select(&sel("a[rel='next'], .pagination a, a.next"))
        .any(|a| {
            let t = text(a).to_lowercase();
            a.value().attr("rel") == Some("next") || t.starts_with("next") || t == "»" || t == "›"
        });
    (cards, has_next)
}

fn json_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Object(o) => o
            .get("name")
            .or_else(|| o.get("value"))
            .or_else(|| o.get("@value"))
            .and_then(json_str),
        Value::Array(a) => a.iter().find_map(json_str),
        _ => None,
    }
}

/// Find the first JSON-LD node describing the vehicle.
fn json_ld_vehicle(doc: &Html) -> Option<Value> {
    fn candidates(v: Value, out: &mut Vec<Value>) {
        match v {
            Value::Array(a) => a.into_iter().for_each(|x| candidates(x, out)),
            Value::Object(ref o) if o.contains_key("@graph") => {
                if let Some(g) = o.get("@graph").cloned() {
                    candidates(g, out)
                }
            }
            other => out.push(other),
        }
    }
    let mut nodes = Vec::new();
    for script in doc.select(&sel("script[type='application/ld+json']")) {
        let raw: String = script.text().collect();
        if let Ok(v) = serde_json::from_str::<Value>(raw.trim()) {
            candidates(v, &mut nodes);
        }
    }
    nodes.into_iter().find(|n| {
        let t = n
            .get("@type")
            .and_then(json_str)
            .unwrap_or_default()
            .to_lowercase();
        ["vehicle", "car", "product", "motorizedbicycle", "offer"].contains(&t.as_str())
    })
}

fn apply_label(raw: &mut RawListing, label: &str, value: String) {
    let label = label.to_lowercase();
    let label = label.trim().trim_end_matches(':').trim();
    let slot = match label {
        "make" | "brand" | "manufacturer" => &mut raw.make,
        "model" => &mut raw.model,
        "year" | "model year" | "manufacture year" | "year of manufacture" | "yom" => &mut raw.year,
        "mileage" | "odometer" => &mut raw.mileage,
        "fuel" | "fuel type" => &mut raw.fuel,
        "transmission" | "gear" | "gear box" => &mut raw.transmission,
        "condition" => &mut raw.condition,
        "location" | "city" | "town" => &mut raw.location,
        "district" => &mut raw.district,
        "price" => &mut raw.price,
        "body type" | "body" | "category" => &mut raw.body_hint,
        "posted" | "posted on" | "date" | "ad date" | "published" => {
            if raw.posted_at.is_none() {
                raw.posted_at = parse_site_datetime(&value);
            }
            return;
        }
        _ => return,
    };
    if slot.is_none() && !value.is_empty() {
        *slot = Some(value);
    }
}

fn looks_removed(body: &str) -> bool {
    let lower = body.to_lowercase();
    [
        "ad not found",
        "has been removed",
        "no longer available",
        "ad expired",
        "page not found",
        "has expired",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

pub fn parse_detail(url: &str, status: u16, final_url: &str, html: &str) -> Detail {
    if matches!(status, 404 | 410) {
        return Detail::Gone(format!("HTTP {status}"));
    }
    if ad_link(BASE, final_url).is_none() {
        return Detail::Gone(format!("redirected to {final_url}"));
    }
    let doc = Html::parse_document(html);
    let mut raw = RawListing {
        source: "sarathiads".into(),
        source_url: ad_link(BASE, url).unwrap_or_else(|| url.to_string()),
        ..Default::default()
    };

    if let Some(v) = json_ld_vehicle(&doc) {
        let get = |k: &str| v.get(k).and_then(json_str);
        raw.title = get("name").unwrap_or_default();
        raw.make = get("brand").or_else(|| get("manufacturer"));
        raw.model = get("model");
        raw.year = get("vehicleModelDate")
            .or_else(|| get("productionDate"))
            .or_else(|| get("modelDate"));
        raw.mileage = v.get("mileageFromOdometer").and_then(json_str);
        raw.fuel = get("fuelType");
        raw.transmission = get("vehicleTransmission");
        raw.condition =
            get("itemCondition").map(|c| c.rsplit('/').next().unwrap_or(&c).to_string());
        raw.body_hint = get("bodyType");
        raw.description = get("description");
        raw.posted_at = get("datePosted")
            .or_else(|| get("datePublished"))
            .as_deref()
            .and_then(parse_site_datetime);
        if let Some(offers) = v.get("offers") {
            raw.price = offers.get("price").and_then(json_str);
            if let Some(avail) = offers.get("availability").and_then(json_str) {
                let a = avail.to_lowercase();
                if a.contains("soldout") || a.contains("discontinued") || a.contains("outofstock") {
                    return Detail::Gone(format!("availability {avail}"));
                }
            }
        }
        raw.image_urls = match v.get("image") {
            Some(Value::Array(a)) => a.iter().filter_map(json_str).collect(),
            Some(other) => json_str(other).into_iter().collect(),
            None => vec![],
        };
    }

    if raw.title.is_empty() {
        raw.title = first_text(&doc, "h1")
            .or_else(|| first_attr(&doc, "meta[property='og:title']", "content"))
            .unwrap_or_default();
    }
    if raw.title.is_empty() {
        if looks_removed(html) {
            return Detail::Gone("ad removed page".into());
        }
        return Detail::Failed("ad page layout not recognised".into());
    }
    if raw.image_urls.is_empty() {
        raw.image_urls = doc
            .select(&sel("meta[property='og:image']"))
            .filter_map(|m| m.value().attr("content"))
            .chain(
                doc.select(&sel(".gallery img, .slider img, .ad-images img, .carousel img, [class*='gallery'] img"))
                    .filter_map(|i| i.value().attr("data-src").or_else(|| i.value().attr("src"))),
            )
            .filter_map(|s| absolutize(BASE, s))
            .collect();
    }

    // Generic label/value markup.
    for row in doc.select(&sel("table tr")) {
        let cells: Vec<String> = row.select(&sel("th, td")).map(text).collect();
        if cells.len() >= 2 {
            apply_label(&mut raw, &cells[0], cells[1].clone());
        }
    }
    for dl in doc.select(&sel("dl")) {
        let dts: Vec<String> = dl.select(&sel("dt")).map(text).collect();
        let dds: Vec<String> = dl.select(&sel("dd")).map(text).collect();
        for (k, v) in dts.iter().zip(dds) {
            apply_label(&mut raw, k, v);
        }
    }
    for li in doc.select(&sel("li, .spec, .detail, .detail-row, p")) {
        let t = text(li);
        if let Some((k, v)) = t.split_once(':') {
            if k.len() <= 24 && !v.trim().is_empty() {
                apply_label(&mut raw, k, v.trim().to_string());
            }
        }
    }
    if raw.price.is_none() {
        raw.price = first_text(&doc, "[class*='price']");
    }
    if raw.location.is_none() {
        raw.location = first_text(&doc, "[class*='location'], [class*='district']");
    }
    if raw.description.is_none() {
        raw.description = doc
            .select(&sel("[class*='description'], #description"))
            .next()
            .map(multiline_text)
            .filter(|t| !t.trim().is_empty());
    }
    Detail::Live(Box::new(raw))
}

#[async_trait]
impl Source for Sarathiads {
    fn name(&self) -> &'static str {
        "sarathiads"
    }

    fn owns(&self, url: &str) -> bool {
        url.starts_with("https://www.sarathiads.lk/") || url.starts_with("https://sarathiads.lk/")
    }

    async fn discover(&self, fetcher: &dyn Fetcher) -> Discovery {
        let mut out = Discovery {
            complete: true,
            ..Default::default()
        };
        for path in SEARCHES {
            let mut page = 1;
            loop {
                let url = if page == 1 {
                    format!("{BASE}{path}")
                } else {
                    format!("{BASE}{path}?page={page}")
                };
                let resp = match fetcher.get(&url).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(%url, error = %e, "sarathiads search failed");
                        out.complete = false;
                        break;
                    }
                };
                if resp.blocked() {
                    out.blocked = true;
                    out.complete = false;
                    return out;
                }
                if !resp.ok() {
                    tracing::warn!(%url, status = resp.status, "sarathiads search returned an error");
                    out.complete = false;
                    break;
                }
                let (cards, has_next) = parse_search(&url, &resp.body);
                if cards.is_empty() {
                    if page == 1 {
                        out.complete = false;
                    }
                    break;
                }
                let before = out.cards.len();
                for c in cards {
                    out.push(c);
                }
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
