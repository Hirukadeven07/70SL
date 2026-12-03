//! Listing data model.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Vehicle body categories surfaced by the frontend filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodyType {
    #[serde(rename = "4x4")]
    FourByFour,
    #[serde(rename = "double_cab")]
    DoubleCab,
    #[serde(rename = "suv")]
    Suv,
}

impl BodyType {
    pub fn as_str(self) -> &'static str {
        match self {
            BodyType::FourByFour => "4x4",
            BodyType::DoubleCab => "double_cab",
            BodyType::Suv => "suv",
        }
    }
}

/// Lifecycle of an advertisement on its source site.
///
/// * `Active`  – the ad was seen live on the source during a recent scrape.
/// * `Removed` – the source reports the ad as gone (HTTP 404/410, redirect
///   away from the ad, or an "ad not found" page).
/// * `Expired` – the ad has not been seen for longer than the staleness
///   window, or its published expiry date has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingStatus {
    #[default]
    Active,
    Expired,
    Removed,
}

impl ListingStatus {
    pub fn is_active(self) -> bool {
        matches!(self, ListingStatus::Active)
    }
}

/// A listing as persisted and served by the API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    pub id: String,
    pub source: String,
    pub source_url: String,
    #[serde(default)]
    pub source_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub body_type: Option<String>,
    #[serde(default)]
    pub make: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub price_lkr: Option<i64>,
    #[serde(default)]
    pub mileage_km: Option<i64>,
    #[serde(default)]
    pub fuel_type: Option<String>,
    #[serde(default)]
    pub transmission: Option<String>,
    #[serde(default)]
    pub condition: Option<String>,
    #[serde(default)]
    pub district: Option<String>,
    /// Town / suburb as written by the seller (more specific than district).
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image_urls: Vec<String>,
    #[serde(default)]
    pub content_hash: String,
    /// When 70SL first discovered the ad.
    pub scraped_at: DateTime<Utc>,
    /// When the stored content last changed.
    pub updated_at: DateTime<Utc>,
    /// When the ad was last confirmed live on its source.
    #[serde(default)]
    pub last_seen_at: Option<DateTime<Utc>>,
    /// When the seller posted the ad (as reported by the source).
    #[serde(default)]
    pub posted_at: Option<DateTime<Utc>>,
    /// When the source will take the ad down (ikman publishes this).
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    /// When 70SL marked the ad inactive.
    #[serde(default)]
    pub removed_at: Option<DateTime<Utc>>,
    pub is_active: bool,
    #[serde(default)]
    pub status: ListingStatus,
}

impl Listing {
    /// The timestamp used for "newest first" ordering: the seller's posting
    /// date when known, otherwise when we first saw the ad.
    pub fn freshness(&self) -> DateTime<Utc> {
        self.posted_at.unwrap_or(self.scraped_at)
    }

    pub fn mark_inactive(&mut self, status: ListingStatus, now: DateTime<Utc>) {
        debug_assert!(!status.is_active());
        self.status = status;
        self.is_active = false;
        if self.removed_at.is_none() {
            self.removed_at = Some(now);
        }
        self.updated_at = now;
    }
}

/// Fields extracted from a source page before normalisation.
///
/// Numeric fields are kept as raw strings so every source shares a single,
/// tested set of parsers (see [`crate::normalise`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawListing {
    pub source: String,
    pub source_url: String,
    pub source_id: Option<String>,
    pub title: String,
    /// The site's own body/category label, e.g. "SUV / 4x4" or "Pickup".
    pub body_hint: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub year: Option<String>,
    pub price: Option<String>,
    pub mileage: Option<String>,
    pub fuel: Option<String>,
    pub transmission: Option<String>,
    pub condition: Option<String>,
    /// Free-form location text: a town, a district or "Town, District".
    pub location: Option<String>,
    /// District when the source states it explicitly.
    pub district: Option<String>,
    pub description: Option<String>,
    pub image_urls: Vec<String>,
    pub posted_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}
