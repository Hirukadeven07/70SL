//! Round-trip tests against the Firestore emulator.
//!
//! Skipped unless `FIRESTORE_EMULATOR_HOST` is set, e.g.:
//!   firebase emulators:start --only firestore --project demo-70sl
//!   FIRESTORE_EMULATOR_HOST=localhost:8080 GOOGLE_CLOUD_PROJECT=demo-70sl cargo test -p sl70-store

use chrono::{Duration, TimeZone, Utc};
use sl70_core::{Listing, ListingStatus};
use sl70_store::{FirestoreConfig, FirestoreStore, ListingStore};

fn listing(id: &str, source: &str, body: &str, active: bool) -> Listing {
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 10, 30, 0).unwrap();
    Listing {
        id: id.into(),
        source: source.into(),
        source_url: format!("https://example.test/{id}"),
        source_id: Some(id.into()),
        title: format!("Toyota Hilux {id}"),
        body_type: Some(body.into()),
        make: Some("toyota".into()),
        model: Some("hilux".into()),
        year: Some(2019),
        price_lkr: Some(18_500_000),
        mileage_km: Some(62_000),
        fuel_type: Some("diesel".into()),
        transmission: Some("automatic".into()),
        condition: Some("used".into()),
        district: Some("colombo".into()),
        location: Some("Malabe".into()),
        description: Some("line 1\nline 2".into()),
        image_urls: vec!["https://i.ikman-st.com/x/620/466/fitted.jpg".into()],
        content_hash: "h".into(),
        scraped_at: now,
        updated_at: now,
        last_seen_at: Some(now),
        posted_at: Some(now - Duration::days(3)),
        expires_at: None,
        removed_at: if active { None } else { Some(now) },
        is_active: active,
        status: if active {
            ListingStatus::Active
        } else {
            ListingStatus::Expired
        },
    }
}

#[tokio::test]
async fn round_trips_against_emulator() {
    if std::env::var("FIRESTORE_EMULATOR_HOST").is_err() {
        eprintln!("FIRESTORE_EMULATOR_HOST not set; skipping");
        return;
    }
    let cfg = FirestoreConfig {
        project_id: Some(
            std::env::var("GOOGLE_CLOUD_PROJECT").unwrap_or_else(|_| "demo-70sl".into()),
        ),
        ..Default::default()
    };
    let store = FirestoreStore::connect(cfg).await.expect("connect");
    store.ping().await.expect("ping");

    for l in store.all().await.unwrap() {
        store.delete(&l.id).await.unwrap();
    }

    let a = listing("it-a", "ikman", "double_cab", true);
    let b = listing("it-b", "ikman", "4x4", true);
    let c = listing("it-c", "riyasewana", "double_cab", false);
    for l in [&a, &b, &c] {
        store.put(l).await.unwrap();
    }

    let got = store.get("it-a").await.unwrap().expect("exists");
    assert_eq!(got, a, "full round trip preserves every field");
    assert!(store.get("missing").await.unwrap().is_none());

    let mut active: Vec<String> = store
        .active(None)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    active.sort();
    assert_eq!(active, vec!["it-a", "it-b"]);

    let dc: Vec<String> = store
        .active(Some("double_cab"))
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(dc, vec!["it-a"]);

    let riya = store.by_source("riyasewana").await.unwrap();
    assert_eq!(riya.len(), 1);
    assert_eq!(riya[0].status, ListingStatus::Expired);

    store.delete("it-c").await.unwrap();
    assert_eq!(store.all().await.unwrap().len(), 2);
    for l in store.all().await.unwrap() {
        store.delete(&l.id).await.unwrap();
    }
}
