//! `/listings` endpoints.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sl70_core::Listing;

use crate::limiter::{ClientIp, TooManyRequests};
use crate::{ApiError, AppState};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/listings", get(list_listings))
        .route("/listings/{id}", get(get_listing))
        .route("/listings/{id}/similar", get(similar))
}

/// Public listing shape. Same fields as the FastAPI `ListingOut`, plus the
/// lifecycle fields the frontend uses to show how fresh an ad is.
#[derive(Debug, Serialize)]
pub struct ListingOut {
    pub id: String,
    pub source: String,
    pub source_url: String,
    pub title: String,
    pub body_type: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub year: Option<i64>,
    pub price_lkr: Option<i64>,
    pub mileage_km: Option<i64>,
    pub fuel_type: Option<String>,
    pub transmission: Option<String>,
    pub condition: Option<String>,
    pub district: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
    pub image_urls: Vec<String>,
    pub scraped_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub posted_at: Option<DateTime<Utc>>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub is_active: bool,
    pub status: sl70_core::ListingStatus,
}

impl From<&Listing> for ListingOut {
    fn from(l: &Listing) -> Self {
        Self {
            id: l.id.clone(),
            source: l.source.clone(),
            source_url: l.source_url.clone(),
            title: l.title.clone(),
            body_type: l.body_type.clone(),
            make: l.make.clone(),
            model: l.model.clone(),
            year: l.year,
            price_lkr: l.price_lkr,
            mileage_km: l.mileage_km,
            fuel_type: l.fuel_type.clone(),
            transmission: l.transmission.clone(),
            condition: l.condition.clone(),
            district: l.district.clone(),
            location: l.location.clone(),
            description: l.description.clone(),
            image_urls: l.image_urls.clone(),
            scraped_at: l.scraped_at,
            updated_at: l.updated_at,
            posted_at: l.posted_at,
            last_seen_at: l.last_seen_at,
            is_active: l.is_active,
            status: l.status,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ListingsPage {
    pub items: Vec<ListingOut>,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub pages: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Newest,
    PriceAsc,
    PriceDesc,
}

/// Parsed and validated query string. Empty values are ignored (the
/// frontend sometimes sends `?make=`), anything else invalid is a 422.
#[derive(Debug, Default)]
struct Filters {
    body_type: Option<String>,
    make: Option<String>,
    model: Option<String>,
    district: Option<String>,
    fuel_type: Option<String>,
    transmission: Option<String>,
    source: Option<String>,
    year_min: Option<i64>,
    year_max: Option<i64>,
    price_min: Option<i64>,
    price_max: Option<i64>,
    sort: Option<Sort>,
    page: usize,
    page_size: usize,
}

fn unprocessable(msg: String) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, msg)
}

impl Filters {
    fn parse(q: &HashMap<String, String>) -> Result<Self, ApiError> {
        let text = |k: &str| {
            q.get(k)
                .map(|v| v.trim().to_lowercase())
                .filter(|v| !v.is_empty())
        };
        let int = |k: &str| -> Result<Option<i64>, ApiError> {
            match q.get(k).map(|v| v.trim()).filter(|v| !v.is_empty()) {
                None => Ok(None),
                Some(v) => v
                    .parse::<i64>()
                    .map(Some)
                    .map_err(|_| unprocessable(format!("{k} must be an integer"))),
            }
        };
        let sort = match text("sort").as_deref() {
            None | Some("newest") => Sort::Newest,
            Some("price_asc") => Sort::PriceAsc,
            Some("price_desc") => Sort::PriceDesc,
            Some(other) => {
                return Err(unprocessable(format!(
                    "sort must be one of newest, price_asc, price_desc (got {other})"
                )))
            }
        };
        let page = int("page")?.unwrap_or(1);
        if page < 1 {
            return Err(unprocessable("page must be >= 1".into()));
        }
        let page_size = int("page_size")?.unwrap_or(20);
        if !(1..=50).contains(&page_size) {
            return Err(unprocessable("page_size must be between 1 and 50".into()));
        }
        Ok(Self {
            body_type: text("body_type"),
            make: text("make").map(|m| sl70_core::normalise::normalise_make(&m).unwrap_or(m)),
            model: text("model"),
            district: text("district"),
            fuel_type: text("fuel_type"),
            transmission: text("transmission"),
            source: text("source"),
            year_min: int("year_min")?,
            year_max: int("year_max")?,
            price_min: int("price_min")?,
            price_max: int("price_max")?,
            sort: Some(sort),
            page: page as usize,
            page_size: page_size as usize,
        })
    }

    fn matches(&self, l: &Listing) -> bool {
        fn eq(want: &Option<String>, have: &Option<String>) -> bool {
            match want {
                None => true,
                Some(w) => have.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(w)),
            }
        }
        fn in_range(v: Option<i64>, min: Option<i64>, max: Option<i64>) -> bool {
            if min.is_none() && max.is_none() {
                return true;
            }
            let Some(v) = v else { return false };
            min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m)
        }
        l.is_active
            && eq(&self.body_type, &l.body_type)
            && eq(&self.make, &l.make)
            && eq(&self.model, &l.model)
            && eq(&self.district, &l.district)
            && eq(&self.fuel_type, &l.fuel_type)
            && eq(&self.transmission, &l.transmission)
            && self.source.as_deref().is_none_or(|s| l.source == s)
            && in_range(l.year, self.year_min, self.year_max)
            && in_range(l.price_lkr, self.price_min, self.price_max)
    }
}

fn newest_first(a: &Listing, b: &Listing) -> Ordering {
    b.freshness()
        .cmp(&a.freshness())
        .then_with(|| a.id.cmp(&b.id))
}

/// Price order with "price on request" listings last in both directions.
fn by_price(a: &Listing, b: &Listing, desc: bool) -> Ordering {
    match (a.price_lkr, b.price_lkr) {
        (Some(x), Some(y)) => {
            let o = x.cmp(&y);
            (if desc { o.reverse() } else { o }).then_with(|| newest_first(a, b))
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => newest_first(a, b),
    }
}

fn rate_limit(state: &AppState, ip: &str, class: &str, rpm: u32) -> Result<(), TooManyRequests> {
    state
        .limiter
        .check(&format!("{class}:{ip}"), rpm)
        .map_err(TooManyRequests)
}

async fn list_listings(
    State(state): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(e) = rate_limit(&state, &ip, "list", state.config.list_rpm) {
        return e.into_response();
    }
    match list_inner(&state, &q).await {
        Ok(page) => Json(page).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_inner(
    state: &AppState,
    q: &HashMap<String, String>,
) -> Result<ListingsPage, ApiError> {
    let f = Filters::parse(q)?;
    let all = state.active_listings().await?;
    let mut items: Vec<&Listing> = all.iter().filter(|l| f.matches(l)).collect();
    match f.sort.unwrap_or(Sort::Newest) {
        Sort::Newest => items.sort_by(|a, b| newest_first(a, b)),
        Sort::PriceAsc => items.sort_by(|a, b| by_price(a, b, false)),
        Sort::PriceDesc => items.sort_by(|a, b| by_price(a, b, true)),
    }
    let total = items.len();
    let start = (f.page - 1).saturating_mul(f.page_size);
    let page_items = items
        .into_iter()
        .skip(start)
        .take(f.page_size)
        .map(ListingOut::from)
        .collect();
    Ok(ListingsPage {
        items: page_items,
        total,
        page: f.page,
        page_size: f.page_size,
        pages: total.div_ceil(f.page_size),
    })
}

async fn find(state: &AppState, id: &str) -> Result<Option<Listing>, ApiError> {
    if let Some(l) = state.active_listings().await?.iter().find(|l| l.id == id) {
        return Ok(Some(l.clone()));
    }
    // Not in the snapshot: it may be brand new, or inactive.
    Ok(state.store.get(id).await?)
}

async fn get_listing(
    State(state): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = rate_limit(&state, &ip, "detail", state.config.detail_rpm) {
        return e.into_response();
    }
    match find(&state, &id).await {
        Ok(Some(l)) if l.is_active => Json(ListingOut::from(&l)).into_response(),
        Ok(_) => ApiError::new(StatusCode::NOT_FOUND, "Listing not found").into_response(),
        Err(e) => e.into_response(),
    }
}

async fn similar(
    State(state): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = rate_limit(&state, &ip, "list", state.config.list_rpm) {
        return e.into_response();
    }
    let result: Result<Vec<ListingOut>, ApiError> = async {
        let Some(target) = find(&state, &id).await? else {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "Listing not found"));
        };
        let all = state.active_listings().await?;
        let mut items: Vec<&Listing> = all
            .iter()
            .filter(|l| l.id != target.id)
            .filter(|l| target.body_type.is_none() || l.body_type == target.body_type)
            .filter(|l| target.make.is_none() || l.make == target.make)
            .collect();
        items.sort_by(|a, b| newest_first(a, b));
        Ok(items.into_iter().take(5).map(ListingOut::from).collect())
    }
    .await;
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}
