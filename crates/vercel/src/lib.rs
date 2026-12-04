//! Glue between Vercel's Rust runtime and the axum router in `sl70-api`.
//!
//! `vercel.json` sends every request to the single `api/handler` function and
//! passes the path the visitor asked for in the `__path` query parameter.
//! Vercel normally forwards the original URL to a rewritten function, but if
//! the function instead sees `/api/handler.rs`, [`restore_path`] puts the
//! original path back so the router's `/listings/...` routes still match.

use axum::extract::Request;
use axum::http::Uri;
use axum::Router;
use tower::util::MapRequest;

/// Paths of the function, as seen if Vercel hands over the rewritten URL
/// (legacy `builds` outputs keep the source file's extension).
pub const FUNCTION_PATHS: [&str; 2] = ["/api/handler.rs", "/api/handler"];
/// Query parameter `vercel.json` uses to carry the requested path.
pub const PATH_PARAM: &str = "__path";

/// Rebuild the request URI: drop the `__path` helper parameter and, if the
/// request arrived at the function's own path, use `__path` as the path.
pub fn restore_path(uri: &Uri) -> Option<Uri> {
    let query = uri.query()?;
    let mut original: Option<String> = None;
    let rest: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == PATH_PARAM {
                original.get_or_insert_with(|| v.to_string());
                false
            } else {
                !pair.is_empty()
            }
        })
        .collect();
    let original = original?;

    let at_function = FUNCTION_PATHS
        .iter()
        .any(|f| uri.path().strip_suffix('/').unwrap_or(uri.path()) == *f);
    let path = if at_function {
        let decoded = percent_decode(&original);
        format!("/{}", decoded.trim_start_matches('/'))
    } else {
        uri.path().to_string()
    };
    let pq = if rest.is_empty() {
        path
    } else {
        format!("{path}?{}", rest.join("&"))
    };
    pq.parse().ok()
}

/// Wrap the router so [`restore_path`] runs *before* routing. (A
/// `Router::layer` middleware would run after the route was already chosen.)
pub fn with_restored_path(router: Router) -> MapRequest<Router, fn(Request) -> Request> {
    fn map(mut req: Request) -> Request {
        if let Some(uri) = restore_path(req.uri()) {
            *req.uri_mut() = uri;
        }
        req
    }
    MapRequest::new(router, map as fn(Request) -> Request)
}

/// Minimal percent-decoding for the `__path` value (`%2F` → `/`, etc.).
/// Invalid escapes are kept as-is; the router then simply 404s.
fn percent_decode(s: &str) -> String {
    fn hex(b: u8) -> Option<u8> {
        (b as char).to_digit(16).map(|d| d as u8)
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    #[tokio::test]
    async fn routes_on_the_restored_path() {
        let app = with_restored_path(Router::new().route("/listings/{id}", get(|| async { "ok" })));
        for uri in [
            "/api/handler.rs?__path=listings%2Fabc",
            "/listings/abc?__path=listings/abc",
        ] {
            let resp = app
                .clone()
                .oneshot(Request::get(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), 200, "{uri}");
        }
    }

    fn r(u: &str) -> Option<String> {
        restore_path(&u.parse().unwrap()).map(|u| u.to_string())
    }

    #[test]
    fn restores_rewritten_path_and_keeps_filters() {
        assert_eq!(
            r("/api/handler?__path=listings&body_type=4x4&page=2").as_deref(),
            Some("/listings?body_type=4x4&page=2")
        );
        assert_eq!(
            r("/api/handler?make=toyota&__path=listings%2Fabc%2Fsimilar").as_deref(),
            Some("/listings/abc/similar?make=toyota")
        );
        assert_eq!(r("/api/handler?__path=").as_deref(), Some("/"));
        assert_eq!(r("/api/handler?__path=health").as_deref(), Some("/health"));
        assert_eq!(
            r("/api/handler.rs?__path=listings/x&page=3").as_deref(),
            Some("/listings/x?page=3")
        );
        // Malformed or non-ASCII escapes must not panic.
        assert!(r("/api/handler?__path=%E2%82%AC%zz%").is_some());
    }

    #[test]
    fn keeps_original_path_when_vercel_forwards_it() {
        assert_eq!(
            r("/listings?page=1&__path=listings").as_deref(),
            Some("/listings?page=1")
        );
        assert_eq!(r("/health?__path=health").as_deref(), Some("/health"));
    }

    #[test]
    fn leaves_other_requests_alone() {
        assert_eq!(r("/listings?page=1"), None);
        assert_eq!(r("/listings"), None);
    }
}
