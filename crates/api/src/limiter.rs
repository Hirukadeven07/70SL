//! Fixed-window per-client rate limiting (per process, like slowapi was).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::AppState;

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

/// Header the 70SL frontend uses to pass on the visitor's IP. Only honoured
/// together with a matching [`INTERNAL_KEY_HEADER`].
pub const CLIENT_IP_HEADER: &str = "x-sl70-client-ip";
/// Header carrying the shared `INTERNAL_API_KEY`.
pub const INTERNAL_KEY_HEADER: &str = "x-sl70-internal-key";

/// Best-effort client IP, used as the rate-limit key.
///
/// The website renders on the server, so on Vercel every page view reaches
/// the API from the frontend's own function IP. Without help every visitor
/// would share one bucket; the frontend therefore forwards the visitor's IP
/// in [`CLIENT_IP_HEADER`], which is trusted only when the request also
/// carries the shared `INTERNAL_API_KEY`.
///
/// Otherwise, in order: `X-Vercel-Forwarded-For` and `X-Real-IP` (set by
/// Vercel's edge, which overwrites client-supplied values), the right-most
/// `X-Forwarded-For` entry (added by the nearest proxy), then the TCP peer.
/// `CF-Connecting-IP` is deliberately ignored: outside Cloudflare any client
/// can set it to dodge the limit.
pub struct ClientIp(pub String);

impl FromRequestParts<Arc<AppState>> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        let first = |v: String| v.split(',').next().map(|s| s.trim().to_string());
        let trusted = match (&state.config.internal_api_key, header(INTERNAL_KEY_HEADER)) {
            (Some(key), Some(given)) => constant_time_eq(key.as_bytes(), given.as_bytes()),
            _ => false,
        };
        let forwarded = if trusted {
            header(CLIENT_IP_HEADER).and_then(first)
        } else {
            None
        };
        let ip = forwarded
            .or_else(|| header("x-vercel-forwarded-for").and_then(first))
            .or_else(|| header("x-real-ip"))
            .or_else(|| {
                header("x-forwarded-for")
                    .and_then(|v| v.rsplit(',').next().map(|s| s.trim().to_string()))
            })
            .filter(|s| !s.is_empty())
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

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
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
