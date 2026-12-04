use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use serde_json::Value;
use sl70_api::{router, AppState, Config};
use sl70_core::{Listing, ListingStatus};
use sl70_store::{ListingStore, MemoryStore};
use tower::ServiceExt;

#[allow(clippy::too_many_arguments)]
fn listing(
    id: &str,
    body: &str,
    make: &str,
    year: i64,
    price: Option<i64>,
    district: &str,
    posted_day: u32,
    active: bool,
) -> Listing {
    let at = Utc.with_ymd_and_hms(2026, 11, posted_day, 8, 0, 0).unwrap();
    Listing {
        id: id.into(),
        source: if id.starts_with('r') {
            "riyasewana"
        } else {
            "ikman"
        }
        .into(),
        source_url: format!("https://example.test/{id}"),
        source_id: None,
        title: format!("{make} {id}"),
        body_type: Some(body.into()),
        make: Some(make.into()),
        model: None,
        year: Some(year),
        price_lkr: price,
        mileage_km: Some(50_000),
        fuel_type: Some("diesel".into()),
        transmission: Some("automatic".into()),
        condition: None,
        district: Some(district.into()),
        location: None,
        description: None,
        image_urls: vec![],
        content_hash: String::new(),
        scraped_at: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
        updated_at: at,
        last_seen_at: Some(at),
        posted_at: Some(at),
        expires_at: None,
        removed_at: None,
        is_active: active,
        status: if active {
            ListingStatus::Active
        } else {
            ListingStatus::Removed
        },
    }
}

async fn app_with(cfg: Config) -> (axum::Router, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::new());
    for l in [
        listing(
            "a",
            "double_cab",
            "toyota",
            2019,
            Some(18_000_000),
            "colombo",
            20,
            true,
        ),
        listing(
            "b",
            "4x4",
            "toyota",
            2017,
            Some(30_000_000),
            "kandy",
            25,
            true,
        ),
        listing("c", "double_cab", "ford", 2020, None, "colombo", 28, true),
        listing(
            "d",
            "double_cab",
            "toyota",
            2015,
            Some(9_000_000),
            "galle",
            10,
            true,
        ),
        listing(
            "r1",
            "suv",
            "mercedes-benz",
            2021,
            Some(40_000_000),
            "colombo",
            5,
            true,
        ),
        listing(
            "gone",
            "double_cab",
            "toyota",
            2019,
            Some(1_000_000),
            "colombo",
            29,
            false,
        ),
    ] {
        store.put(&l).await.unwrap();
    }
    (router(AppState::new(store.clone(), cfg)), store)
}

async fn app() -> axum::Router {
    app_with(Config::default()).await.0
}

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, Value, axum::http::HeaderMap) {
    let resp = app
        .clone()
        .oneshot(
            Request::get(uri)
                .header("x-real-ip", "1.2.3.4")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json, headers)
}

fn ids(v: &Value) -> Vec<String> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn health_and_security_headers() {
    let app = app().await;
    let (s, body, h) = get(&app, "/health").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["x-frame-options"], "DENY");
}

#[tokio::test]
async fn lists_active_newest_first_with_pagination() {
    let app = app().await;
    let (s, body, _) = get(&app, "/listings").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        ids(&body),
        vec!["c", "b", "a", "d", "r1"],
        "inactive excluded, newest posted first"
    );
    assert_eq!(body["total"], 5);
    assert_eq!(body["pages"], 1);
    assert_eq!(body["page_size"], 20);

    let (_, body, _) = get(&app, "/listings?page_size=2&page=2").await;
    assert_eq!(ids(&body), vec!["a", "d"]);
    assert_eq!(body["pages"], 3);
    let (_, body, _) = get(&app, "/listings?page_size=2&page=9").await;
    assert_eq!(ids(&body), Vec::<String>::new());
}

#[tokio::test]
async fn filters_match_the_frontend_params() {
    let app = app().await;
    let (_, b, _) = get(&app, "/listings?body_type=double_cab").await;
    assert_eq!(ids(&b), vec!["c", "a", "d"]);
    let (_, b, _) = get(&app, "/listings?make=Toyota&district=Colombo").await;
    assert_eq!(ids(&b), vec!["a"]);
    let (_, b, _) = get(&app, "/listings?make=Mercedes-Benz").await;
    assert_eq!(ids(&b), vec!["r1"]);
    let (_, b, _) = get(&app, "/listings?year_min=2017&year_max=2019").await;
    assert_eq!(ids(&b), vec!["b", "a"]);
    let (_, b, _) = get(&app, "/listings?price_max=20000000").await;
    assert_eq!(
        ids(&b),
        vec!["a", "d"],
        "price-on-request excluded from price filters"
    );
    let (_, b, _) = get(&app, "/listings?source=riyasewana").await;
    assert_eq!(ids(&b), vec!["r1"]);
    let (_, b, _) = get(&app, "/listings?make=&district=&page=").await;
    assert_eq!(b["total"], 5, "empty params ignored");
}

#[tokio::test]
async fn price_sorting_puts_unpriced_last() {
    let app = app().await;
    let (_, b, _) = get(&app, "/listings?sort=price_asc").await;
    assert_eq!(ids(&b), vec!["d", "a", "b", "r1", "c"]);
    let (_, b, _) = get(&app, "/listings?sort=price_desc").await;
    assert_eq!(ids(&b), vec!["r1", "b", "a", "d", "c"]);
}

#[tokio::test]
async fn validation_errors_are_422() {
    let app = app().await;
    for uri in [
        "/listings?sort=cheapest",
        "/listings?page=0",
        "/listings?page_size=51",
        "/listings?year_min=abc",
    ] {
        let (s, b, h) = get(&app, uri).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
        assert!(b["detail"].is_string());
        assert_eq!(h["cache-control"], "no-store");
    }
}

#[tokio::test]
async fn single_listing_and_similar() {
    let app = app().await;
    let (s, b, _) = get(&app, "/listings/a").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b["title"], "toyota a");
    assert_eq!(b["status"], "active");
    assert!(b["posted_at"].is_string() && b["last_seen_at"].is_string());

    let (s, _, _) = get(&app, "/listings/gone").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "inactive listings are hidden");
    let (s, b, _) = get(&app, "/listings/nope").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(b["detail"], "Listing not found");

    let (s, b, _) = get(&app, "/listings/a/similar").await;
    assert_eq!(s, StatusCode::OK);
    let sim: Vec<&str> = b
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        sim,
        vec!["d"],
        "same body type + make, active only, excluding itself"
    );
    let (s, _, _) = get(&app, "/listings/nope/similar").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn snapshot_cache_refreshes_after_ttl() {
    let cfg = Config {
        cache_ttl: Duration::from_millis(100),
        ..Config::default()
    };
    let (app, store) = app_with(cfg).await;
    assert_eq!(get(&app, "/listings").await.1["total"], 5);
    store
        .put(&listing(
            "new",
            "4x4",
            "nissan",
            2022,
            Some(1),
            "colombo",
            30,
            true,
        ))
        .await
        .unwrap();
    assert_eq!(
        get(&app, "/listings").await.1["total"],
        5,
        "served from snapshot"
    );
    assert_eq!(
        get(&app, "/listings/new").await.0,
        StatusCode::OK,
        "detail falls back to the store"
    );
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(get(&app, "/listings").await.1["total"], 6);
}

#[tokio::test]
async fn rate_limited_per_client() {
    let cfg = Config {
        list_rpm: 2,
        ..Config::default()
    };
    let (app, _) = app_with(cfg).await;
    assert_eq!(get(&app, "/listings").await.0, StatusCode::OK);
    assert_eq!(get(&app, "/listings").await.0, StatusCode::OK);
    let (s, b, h) = get(&app, "/listings").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(b["detail"], "Rate limit exceeded");
    assert!(h.contains_key("retry-after"));

    // Another client (different forwarded IP) is unaffected.
    let resp = app
        .clone()
        .oneshot(
            Request::get("/listings")
                .header("x-real-ip", "5.6.7.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn cors_allows_configured_origins_only() {
    let cfg = Config {
        cors_origins: vec!["https://70sl.vercel.app".into()],
        ..Config::default()
    };
    let (app, _) = app_with(cfg).await;
    let resp = app
        .clone()
        .oneshot(
            Request::get("/health")
                .header("origin", "https://70sl.vercel.app")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "https://70sl.vercel.app"
    );
    let resp = app
        .oneshot(
            Request::get("/health")
                .header("origin", "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(!resp.headers().contains_key("access-control-allow-origin"));
}

#[tokio::test]
async fn unknown_routes_are_json_404() {
    let app = app().await;
    let (s, b, _) = get(&app, "/nope").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(b["detail"], "Not Found");
}

async fn status_with(app: &axum::Router, headers: &[(&str, &str)]) -> StatusCode {
    let mut req = Request::get("/listings");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    app.clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn spoofed_ip_headers_do_not_bypass_the_limit() {
    let cfg = Config {
        list_rpm: 1,
        internal_api_key: Some("s3cret".into()),
        ..Config::default()
    };
    let (app, _) = app_with(cfg).await;
    let edge = ("x-vercel-forwarded-for", "9.9.9.9");
    assert_eq!(status_with(&app, &[edge]).await, StatusCode::OK);
    // Same visitor (per Vercel's edge header) rotating client-settable headers.
    for spoof in [
        [edge, ("cf-connecting-ip", "1.1.1.1")],
        [edge, ("x-sl70-client-ip", "2.2.2.2")],
        [edge, ("x-sl70-client-ip", "3.3.3.3")],
    ] {
        assert_eq!(
            status_with(&app, &spoof).await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    // Wrong key: forwarded IP still ignored.
    assert_eq!(
        status_with(
            &app,
            &[
                edge,
                ("x-sl70-internal-key", "nope"),
                ("x-sl70-client-ip", "4.4.4.4")
            ]
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn frontend_can_forward_visitor_ip_with_the_internal_key() {
    let cfg = Config {
        list_rpm: 1,
        internal_api_key: Some("s3cret".into()),
        ..Config::default()
    };
    let (app, _) = app_with(cfg).await;
    // All SSR requests come from the frontend's IP, but visitors get their own buckets.
    let from_frontend = |visitor: &'static str| {
        [
            ("x-vercel-forwarded-for", "10.0.0.1"),
            ("x-sl70-internal-key", "s3cret"),
            ("x-sl70-client-ip", visitor),
        ]
    };
    assert_eq!(
        status_with(&app, &from_frontend("7.7.7.7")).await,
        StatusCode::OK
    );
    assert_eq!(
        status_with(&app, &from_frontend("8.8.8.8")).await,
        StatusCode::OK
    );
    assert_eq!(
        status_with(&app, &from_frontend("7.7.7.7")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn forwarded_ip_ignored_without_a_configured_key() {
    let cfg = Config {
        list_rpm: 1,
        ..Config::default()
    };
    let (app, _) = app_with(cfg).await;
    let h = |v: &'static str| {
        [
            ("x-real-ip", "10.0.0.1"),
            ("x-sl70-internal-key", ""),
            ("x-sl70-client-ip", v),
        ]
    };
    assert_eq!(status_with(&app, &h("7.7.7.7")).await, StatusCode::OK);
    assert_eq!(
        status_with(&app, &h("8.8.8.8")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}
