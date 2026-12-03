//! Field-level parsing and normalisation shared by every source.

use chrono::{DateTime, Datelike, Utc};
use once_cell::sync::Lazy;
use regex::Regex;

use crate::district::resolve_district;
use crate::hash::{content_hash, doc_id_from_url};
use crate::model::{Listing, ListingStatus, RawListing};
use crate::relevance::classify;

/// Prices below this are leasing instalments, deposits or typos, not vehicle prices.
const MIN_PRICE_LKR: i64 = 100_000;
const MAX_PRICE_LKR: i64 = 2_000_000_000;
const MAX_MILEAGE_KM: i64 = 2_000_000;
const MAX_DESCRIPTION_CHARS: usize = 4000;
const MAX_IMAGES: usize = 12;

/// Collapse runs of whitespace and trim. Returns `None` for blank input.
pub fn clean_text(raw: &str) -> Option<String> {
    let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

fn clean_opt(raw: Option<&str>) -> Option<String> {
    raw.and_then(clean_text)
}

/// Keep line breaks (descriptions are multi-line) but trim each line and cap length.
pub fn clean_multiline(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut blank = 0;
    for line in raw.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        return None;
    }
    Some(out.chars().take(MAX_DESCRIPTION_CHARS).collect())
}

static NUMBER: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());

/// Parse a Sri Lankan price string.
///
/// Handles `Rs 21,200,000`, `Rs. 5.75 Mn`, `75 lakhs`, `LKR 9500000`.
/// Returns `None` for "Negotiable", "Call for price" and implausible values.
pub fn parse_price(raw: &str) -> Option<i64> {
    let lower = raw.to_lowercase().replace(',', "");
    let m = NUMBER.find(&lower)?;
    let n: f64 = m.as_str().parse().ok()?;
    let rest = lower[m.end()..].trim_start();
    let value = if rest.starts_with("mn")
        || rest.starts_with("million")
        || rest.starts_with("m ")
        || rest == "m"
    {
        n * 1_000_000.0
    } else if rest.starts_with("lakh") || rest.starts_with("lac") || rest.starts_with("lks") {
        n * 100_000.0
    } else {
        n
    };
    let value = value.round() as i64;
    (MIN_PRICE_LKR..=MAX_PRICE_LKR)
        .contains(&value)
        .then_some(value)
}

/// Parse a mileage string such as `157,000 km`, `92k`, `1.2 lakh km`.
pub fn parse_mileage(raw: &str) -> Option<i64> {
    let lower = raw.to_lowercase().replace(',', "");
    let m = NUMBER.find(&lower)?;
    let n: f64 = m.as_str().parse().ok()?;
    let rest = lower[m.end()..].trim_start();
    let value = if rest.starts_with("lakh") {
        n * 100_000.0
    } else if rest.starts_with('k') && !rest.starts_with("km") {
        n * 1000.0
    } else {
        n
    };
    let value = value.round() as i64;
    (0..=MAX_MILEAGE_KM).contains(&value).then_some(value)
}

static YEAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19[5-9]\d|20\d{2})\b").unwrap());

/// First plausible model year in the string (1950 ..= next year).
pub fn parse_year(raw: &str) -> Option<i64> {
    let max = i64::from(Utc::now().year()) + 1;
    YEAR.find_iter(raw)
        .filter_map(|m| m.as_str().parse::<i64>().ok())
        .find(|y| *y <= max)
}

pub fn normalise_fuel(raw: &str) -> Option<String> {
    let r = raw.to_lowercase();
    let v = if r.contains("hybrid") {
        "hybrid"
    } else if r.contains("diesel") {
        "diesel"
    } else if r.contains("petrol") || r.contains("gasoline") {
        "petrol"
    } else if r.contains("electric") || r.contains(" ev") || r == "ev" {
        "electric"
    } else {
        return None;
    };
    Some(v.to_string())
}

pub fn normalise_transmission(raw: &str) -> Option<String> {
    let r = raw.to_lowercase();
    if r.contains("auto") || r.contains("tiptronic") || r.contains("cvt") {
        Some("automatic".into())
    } else if r.contains("manual") {
        Some("manual".into())
    } else {
        None
    }
}

pub fn normalise_condition(raw: &str) -> Option<String> {
    let r = raw.to_lowercase();
    let v = if r.contains("recondition") {
        "reconditioned"
    } else if r.contains("brand new") || r == "new" || r.contains("unregistered") {
        "new"
    } else if r.contains("used") || r.contains("registered") {
        "used"
    } else {
        return None;
    };
    Some(v.to_string())
}

/// Lower-case make with common spelling variants unified.
pub fn normalise_make(raw: &str) -> Option<String> {
    let s = clean_text(raw)?.to_lowercase().replace('_', " ");
    let canonical = match s.as_str() {
        "mercedes" | "mercedes benz" | "benz" | "mercedes-benz" => "mercedes-benz",
        "land-rover" | "landrover" => "land rover",
        "mitsubishi motors" => "mitsubishi",
        "isuzu motors" => "isuzu",
        "tata motors" => "tata",
        other => other,
    };
    Some(canonical.to_string())
}

pub fn normalise_model(raw: &str, make: Option<&str>) -> Option<String> {
    let mut s = clean_text(raw)?.to_lowercase();
    // ikman model keys look like "toyota-hilux"; labels are plain "Hilux".
    if let Some(make) = make {
        if let Some(rest) = s.strip_prefix(make) {
            let rest = rest.trim_start_matches([' ', '-']);
            if !rest.is_empty() {
                s = rest.to_string();
            }
        }
    }
    Some(s)
}

/// Turn a scraped record into a fresh [`Listing`].
///
/// Returns `None` when the ad is not a 4x4 / SUV / double-cab vehicle for
/// sale. Timestamps are set to `now`; the pipeline merges them with any
/// existing document.
pub fn to_listing(raw: &RawListing, now: DateTime<Utc>) -> Option<Listing> {
    let title = clean_text(&raw.title)?;
    let make = clean_opt(raw.make.as_deref()).and_then(|m| normalise_make(&m));
    let model = raw
        .model
        .as_deref()
        .and_then(|m| normalise_model(m, make.as_deref()));
    let body = classify(&title, raw.body_hint.as_deref(), model.as_deref())?;

    let price_lkr = raw.price.as_deref().and_then(parse_price);
    let mileage_km = raw.mileage.as_deref().and_then(parse_mileage);
    let year = raw
        .year
        .as_deref()
        .and_then(parse_year)
        .or_else(|| parse_year(&title));

    let district = raw
        .district
        .as_deref()
        .and_then(resolve_district)
        .or_else(|| raw.location.as_deref().and_then(resolve_district));

    let mut image_urls: Vec<String> = Vec::new();
    for u in &raw.image_urls {
        let u = u.trim();
        if u.starts_with("https://") && !image_urls.iter().any(|x| x == u) {
            image_urls.push(u.to_string());
        }
        if image_urls.len() >= MAX_IMAGES {
            break;
        }
    }

    Some(Listing {
        id: doc_id_from_url(&raw.source_url),
        source: raw.source.clone(),
        source_url: raw.source_url.clone(),
        source_id: raw.source_id.clone(),
        content_hash: content_hash(&title, price_lkr, mileage_km),
        title,
        body_type: Some(body.as_str().to_string()),
        make,
        model,
        year,
        price_lkr,
        mileage_km,
        fuel_type: raw.fuel.as_deref().and_then(normalise_fuel),
        transmission: raw.transmission.as_deref().and_then(normalise_transmission),
        condition: raw.condition.as_deref().and_then(normalise_condition),
        district,
        location: clean_opt(raw.location.as_deref()),
        description: raw.description.as_deref().and_then(clean_multiline),
        image_urls,
        scraped_at: now,
        updated_at: now,
        last_seen_at: Some(now),
        posted_at: raw
            .posted_at
            .filter(|p| *p <= now + chrono::Duration::days(1)),
        expires_at: raw.expires_at,
        removed_at: None,
        is_active: true,
        status: ListingStatus::Active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices() {
        assert_eq!(parse_price("Rs 21,200,000"), Some(21_200_000));
        assert_eq!(parse_price("Rs. 5,750,000"), Some(5_750_000));
        assert_eq!(parse_price("Rs. 5.75 Mn"), Some(5_750_000));
        assert_eq!(parse_price("75 Lakhs"), Some(7_500_000));
        assert_eq!(parse_price("LKR 9500000"), Some(9_500_000));
        assert_eq!(parse_price("Negotiable"), None);
        assert_eq!(
            parse_price("Rs 25,000 monthly"),
            None,
            "instalments are not prices"
        );
        assert_eq!(parse_price(""), None);
    }

    #[test]
    fn mileage() {
        assert_eq!(parse_mileage("157,000 km"), Some(157_000));
        assert_eq!(parse_mileage("92k"), Some(92_000));
        assert_eq!(parse_mileage("92 km"), Some(92));
        assert_eq!(parse_mileage("1.2 lakh km"), Some(120_000));
        assert_eq!(parse_mileage("unknown"), None);
        assert_eq!(parse_mileage("99999999 km"), None);
    }

    #[test]
    fn years() {
        assert_eq!(parse_year("2015"), Some(2015));
        assert_eq!(
            parse_year("Year of Manufacture / Registration: 2020 / 2021"),
            Some(2020)
        );
        assert_eq!(parse_year("1890"), None);
        assert_eq!(parse_year("2999"), None);
        assert_eq!(parse_year("Toyota Hilux 2019 for sale"), Some(2019));
    }

    #[test]
    fn enums() {
        assert_eq!(normalise_fuel("Diesel").as_deref(), Some("diesel"));
        assert_eq!(normalise_fuel("Petrol Hybrid").as_deref(), Some("hybrid"));
        assert_eq!(normalise_fuel("CNG"), None);
        assert_eq!(
            normalise_transmission("Tiptronic").as_deref(),
            Some("automatic")
        );
        assert_eq!(normalise_transmission("Manual").as_deref(), Some("manual"));
        assert_eq!(
            normalise_condition("Registered (Used)").as_deref(),
            Some("used")
        );
        assert_eq!(normalise_condition("Brand New").as_deref(), Some("new"));
        assert_eq!(
            normalise_make("Mercedes Benz").as_deref(),
            Some("mercedes-benz")
        );
        assert_eq!(
            normalise_model("toyota-hilux", Some("toyota")).as_deref(),
            Some("hilux")
        );
        assert_eq!(
            normalise_model("Land Cruiser Prado", Some("toyota")).as_deref(),
            Some("land cruiser prado")
        );
    }

    #[test]
    fn multiline_description() {
        let d = clean_multiline("  line one  \n\n\n  line   two \n").unwrap();
        assert_eq!(d, "line one\n\nline two");
    }

    #[test]
    fn to_listing_builds_a_relevant_listing() {
        let now = Utc::now();
        let raw = RawListing {
            source: "riyasewana".into(),
            source_url: "https://riyasewana.com/buy/jeep-wrangler-sale-nittambuwa-11699945".into(),
            title: "Jeep Wrangler 2015 SUV (Used)".into(),
            make: Some("Jeep".into()),
            model: Some("Wrangler".into()),
            year: Some("2015".into()),
            price: Some("Negotiable".into()),
            mileage: Some("157,000 km".into()),
            fuel: Some("Diesel".into()),
            transmission: Some("Automatic".into()),
            location: Some("Nittambuwa".into()),
            image_urls: vec![
                "https://riyasewana.com/uploads/a.jpg".into(),
                "//bad".into(),
            ],
            ..Default::default()
        };
        let l = to_listing(&raw, now).unwrap();
        assert_eq!(l.body_type.as_deref(), Some("4x4"));
        assert_eq!(l.make.as_deref(), Some("jeep"));
        assert_eq!(l.district.as_deref(), Some("gampaha"));
        assert_eq!(l.location.as_deref(), Some("Nittambuwa"));
        assert_eq!(l.price_lkr, None);
        assert_eq!(l.mileage_km, Some(157_000));
        assert_eq!(l.image_urls.len(), 1);
        assert!(l.is_active);
        assert_eq!(l.id, doc_id_from_url(&raw.source_url));
    }

    #[test]
    fn to_listing_rejects_parts() {
        let raw = RawListing {
            title: "Toyota Hilux Revo head lamp".into(),
            source_url: "https://x".into(),
            ..Default::default()
        };
        assert!(to_listing(&raw, Utc::now()).is_none());
    }
}
