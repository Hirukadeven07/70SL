//! Fixed-window per-client rate limiting (per process, like slowapi was).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

pub struct RateLimiter {
    window: Duration,
    buckets: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Count a request for `key`; `Err(retry_after)` once `limit` is exceeded.
    pub fn check(&self, key: &str, limit: u32) -> Result<(), Duration> {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().unwrap();
        if buckets.len() > 50_000 {
            buckets.retain(|_, (start, _)| now.duration_since(*start) < self.window);
        }
        let entry = buckets.entry(key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        if entry.1 >= limit {
            return Err(self.window.saturating_sub(now.duration_since(entry.0)));
        }
        entry.1 += 1;
        Ok(())
    }
}

pub struct TooManyRequests(pub Duration);

impl IntoResponse for TooManyRequests {
    fn into_response(self) -> Response {
        let secs = self.0.as_secs().max(1).to_string();
        let mut r = (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(json!({ "detail": "Rate limit exceeded" })),
        )
            .into_response();
        if let Ok(v) = secs.parse() {
            r.headers_mut().insert("retry-after", v);
        }
        r
    }
}

/// Best-effort client IP behind Cloudflare / Railway / Cloud Run proxies.
///
/// Order: `CF-Connecting-IP`, `X-Real-IP`, the right-most `X-Forwarded-For`
/// entry (added by the nearest proxy, so not client-spoofable), then the TCP
/// peer. Using only the peer address would put every user behind a proxy
/// into one shared bucket.
pub struct ClientIp(pub String);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        let ip = header("cf-connecting-ip")
            .or_else(|| header("x-real-ip"))
            .or_else(|| {
                header("x-forwarded-for")
                    .and_then(|v| v.rsplit(',').next().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                parts
                    .extensions
                    .get::<ConnectInfo<SocketAddr>>()
                    .map(|c| c.0.ip().to_string())
            })
            .unwrap_or_else(|| "unknown".into());
        Ok(ClientIp(ip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_per_key_and_window() {
        let l = RateLimiter::new(Duration::from_millis(50));
        assert!(l.check("a", 2).is_ok());
        assert!(l.check("a", 2).is_ok());
        assert!(l.check("a", 2).is_err());
        assert!(l.check("b", 2).is_ok(), "separate bucket per client");
        std::thread::sleep(Duration::from_millis(60));
        assert!(l.check("a", 2).is_ok(), "window resets");
    }
}
