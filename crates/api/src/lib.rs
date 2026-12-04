//! 70SL listings HTTP API.
//!
//! Endpoints (unchanged from the FastAPI version, plus lifecycle fields):
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | `/health` | Database connectivity check |
//! | GET | `/listings` | Filter, sort and paginate active listings |
//! | GET | `/listings/{id}` | One active listing |
//! | GET | `/listings/{id}/similar` | Up to 5 active listings with the same body type and make |

mod limiter;
mod listings;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use sl70_core::Listing;
use sl70_store::ListingStore;
use tokio::sync::RwLock;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;

pub use limiter::{RateLimiter, CLIENT_IP_HEADER, INTERNAL_KEY_HEADER};

/// API configuration (from the environment in production).
#[derive(Debug, Clone)]
pub struct Config {
    pub cors_origins: Vec<String>,
    /// How long the active-listing snapshot is reused before re-reading Firestore.
    pub cache_ttl: Duration,
    /// Requests per minute per client IP for `/listings` and `/similar`.
    pub list_rpm: u32,
    /// Requests per minute per client IP for `/listings/{id}`.
    pub detail_rpm: u32,
    /// Shared secret that lets the frontend forward the visitor's IP
    /// (`INTERNAL_API_KEY`). Unset: the forwarded IP header is ignored.
    pub internal_api_key: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cors_origins: vec!["http://localhost:3000".into()],
            cache_ttl: Duration::from_secs(60),
            list_rpm: 60,
            detail_rpm: 120,
            internal_api_key: None,
        }
    }
}

impl Config {
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(raw) = std::env::var("CORS_ORIGINS") {
            for o in raw.split(',').map(str::trim).filter(|o| !o.is_empty()) {
                let o = o.trim_end_matches('/').to_string();
                if !cfg.cors_origins.contains(&o) {
                    cfg.cors_origins.push(o);
                }
            }
        }
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
        if let Some(s) = num("LISTINGS_CACHE_TTL_SECS") {
            cfg.cache_ttl = Duration::from_secs(s);
        }
        if let Some(n) = num("RATE_LIMIT_LIST_RPM") {
            cfg.list_rpm = n as u32;
        }
        if let Some(n) = num("RATE_LIMIT_DETAIL_RPM") {
            cfg.detail_rpm = n as u32;
        }
        cfg.internal_api_key = std::env::var("INTERNAL_API_KEY")
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        cfg
    }
}

/// Shared state: the store plus a short-lived snapshot of active listings.
///
/// Every `/listings` request filters the full active set in memory (as the
/// Python API did), so caching the snapshot for a minute turns one Firestore
/// read per listing per request into one per listing per minute.
pub struct AppState {
    pub store: Arc<dyn ListingStore>,
    pub config: Config,
    snapshot: RwLock<Option<(Instant, Arc<Vec<Listing>>)>>,
    pub limiter: RateLimiter,
}

impl AppState {
    pub fn new(store: Arc<dyn ListingStore>, config: Config) -> Arc<Self> {
        Arc::new(Self {
            store,
            snapshot: RwLock::new(None),
            limiter: RateLimiter::new(Duration::from_secs(60)),
            config,
        })
    }

    pub async fn active_listings(&self) -> anyhow::Result<Arc<Vec<Listing>>> {
        if let Some((at, data)) = self.snapshot.read().await.as_ref() {
            if at.elapsed() < self.config.cache_ttl {
                return Ok(data.clone());
            }
        }
        let mut guard = self.snapshot.write().await;
        if let Some((at, data)) = guard.as_ref() {
            if at.elapsed() < self.config.cache_ttl {
                return Ok(data.clone());
            }
        }
        let data = Arc::new(self.store.active(None).await?);
        *guard = Some((Instant::now(), data.clone()));
        Ok(data)
    }
}

/// JSON error body compatible with FastAPI's `{"detail": ...}`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub detail: String,
}

impl ApiError {
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        // Log the cause; never leak internals to clients.
        tracing::error!(error = %format!("{e:#}"), "request failed");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut resp = (self.status, Json(json!({ "detail": self.detail }))).into_response();
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        resp
    }
}

async fn health(State(state): State<Arc<AppState>>) -> Response {
    match state.store.ping().await {
        Ok(()) => Json(json!({ "status": "ok" })).into_response(),
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unavailable" })),
            )
                .into_response()
        }
    }
}

async fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "Not Found")
}

pub fn router(state: Arc<AppState>) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE, header::ACCEPT]);

    let h = |name: &'static str, value: &'static str| {
        SetResponseHeaderLayer::overriding(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        )
    };

    Router::new()
        .route("/health", get(health))
        .merge(listings::routes())
        .fallback(not_found)
        .with_state(state)
        .layer(cors)
        .layer(h("x-content-type-options", "nosniff"))
        .layer(h("x-frame-options", "DENY"))
        .layer(h("referrer-policy", "strict-origin-when-cross-origin"))
        .layer(h(
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ))
}
