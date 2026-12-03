//! End-to-end lifecycle tests: discovery → detail → upsert → sweep, using the
//! riyasewana source against a scripted fake site and an in-memory store.

use chrono::{DateTime, Duration, TimeZone, Utc};
use sl70_core::hash::doc_id_from_url;
use sl70_core::ListingStatus;
use sl70_scraper::http::FixtureFetcher;
use sl70_scraper::pipeline::{run_source, RunOptions, RunReport};
use sl70_scraper::sources::riyasewana::Riyasewana;
use sl70_store::{ListingStore, MemoryStore};

const JEEP: &str = "https://riyasewana.com/search/jeep";
const SUVS: &str = "https://riyasewana.com/search/suvs";
const PICKUPS: &str = "https://riyasewana.com/search/pickups";

struct Ad {
    id: u32,
    title: &'static str,
    price: &'static str,
}

fn url(id: u32) -> String {
    format!("https://riyasewana.com/buy/toyota-sale-colombo-{id}")
}

fn search_page(ads: &[Ad]) -> String {
    let cards: String = ads
        .iter()
        .map(|a| {
            format!(
                r#"<li class="v-card"><div class="v-card-img"><a href="{u}"><img src="//riyasewana.com/thumb/thumbx-{id}.jpg"></a></div>
                <div class="v-card-body"><div class="v-card-title"><a title="{t}" href="{u}">{t}</a></div>
                <div class="v-card-price">{p}</div><div class="v-card-year">2018</div>
                <div class="v-card-meta">Malabe<span class="v-sep">·</span>80,000 km</div>
                <div class="v-card-date">2h ago</div></div></li>"#,
                u = url(a.id),
                id = a.id,
                t = a.title,
                p = a.price
            )
        })
        .collect();
    format!(
        r#"<html><body><ul class="v-list">{cards}</ul><div class="pagination"><a class="current">1</a></div></body></html>"#
    )
}

fn detail_page(a: &Ad) -> String {
    format!(
        r#"<html><body><h1>{t} (Used)</h1><div class="seller-info">Posted by S · 2026-11-20 09:00 am, Malabe</div>
        <div class="dt-thumb" data-full="https://riyasewana.com/uploads/x-{id}.jpg"></div>
        <div class="price-card"><div class="price-amount">{p}</div></div>
        <div class="detail-card">
          <div class="detail-row"><span class="detail-label">Location</span><span class="detail-value">Malabe</span></div>
          <div class="detail-row"><span class="detail-label">Make</span><span class="detail-value">Toyota</span></div>
          <div class="detail-row"><span class="detail-label">Year</span><span class="detail-value">2018</span></div>
          <div class="detail-row"><span class="detail-label">Mileage</span><span class="detail-value">80,000 km</span></div>
          <div class="detail-row"><span class="detail-label">Ad Date</span><span class="detail-value">2026 Nov 20, 9:00 am</span></div>
        </div><div class="more-card"><div class="more-card-body">Nice vehicle<br>Call now</div></div></body></html>"#,
        t = a.title,
        p = a.price,
        id = a.id
    )
}

fn site(listed: &[Ad]) -> FixtureFetcher {
    FixtureFetcher::new()
        .page(JEEP, 200, search_page(listed))
        .page(SUVS, 200, search_page(&[]))
        .page(PICKUPS, 200, search_page(&[]))
}

fn t(days: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 6, 0, 0).unwrap() + Duration::days(days)
}

async fn run(store: &MemoryStore, f: &FixtureFetcher, now: DateTime<Utc>) -> RunReport {
    run_source(store, &Riyasewana::new(5), f, &RunOptions::default(), now)
        .await
        .unwrap()
}

async fn status(store: &MemoryStore, id: u32) -> (bool, ListingStatus) {
    let l = store
        .get(&doc_id_from_url(&url(id)))
        .await
        .unwrap()
        .expect("stored");
    (l.is_active, l.status)
}

const A: Ad = Ad {
    id: 101,
    title: "Toyota Land Cruiser Prado 2018",
    price: "Rs. 30,000,000",
};
const B: Ad = Ad {
    id: 102,
    title: "Toyota Hilux Double Cab 2018",
    price: "Rs. 15,000,000",
};
const PARTS: Ad = Ad {
    id: 103,
    title: "Prado 150 Head Lamp Set",
    price: "Rs. 150,000",
};

#[tokio::test]
async fn new_ads_are_inserted_with_detail_data_and_junk_is_skipped() {
    let store = MemoryStore::new();
    let f = site(&[A, B, PARTS])
        .page(&url(101), 200, detail_page(&A))
        .page(&url(102), 200, detail_page(&B));
    let r = run(&store, &f, t(0)).await;
    assert_eq!(r.discovered, 3);
    assert_eq!(r.inserted, 2);
    assert_eq!(r.irrelevant, 1, "head lamp skipped from the card alone");
    assert!(
        !f.requests().contains(&url(103)),
        "no detail fetch for junk"
    );
    assert!(
        !r.discovery_complete,
        "empty category pages are treated as incomplete"
    );

    let a = store
        .get(&doc_id_from_url(&url(101)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(a.body_type.as_deref(), Some("4x4"));
    assert_eq!(a.district.as_deref(), Some("colombo"));
    assert_eq!(a.description.as_deref(), Some("Nice vehicle\nCall now"));
    assert_eq!(
        a.posted_at.unwrap().to_rfc3339(),
        "2026-11-20T03:30:00+00:00"
    );
    assert_eq!(a.last_seen_at, Some(t(0)));
    assert_eq!(a.scraped_at, t(0));
    let b = store
        .get(&doc_id_from_url(&url(102)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(b.body_type.as_deref(), Some("double_cab"));
}

#[tokio::test]
async fn removed_ads_are_detected_and_relisted_ads_come_back() {
    let store = MemoryStore::new();
    let day0 =
        site(&[A, B])
            .page(&url(101), 200, detail_page(&A))
            .page(&url(102), 200, detail_page(&B));
    run(&store, &day0, t(0)).await;

    // Day 1: B disappears from search and its page 404s.
    let day1 = site(&[A]).page(&url(102), 404, "Not found");
    let r = run(&store, &day1, t(1)).await;
    assert_eq!(r.removed, 1);
    assert_eq!(r.unchanged, 1);
    assert!(
        !day1.requests().contains(&url(101)),
        "unchanged A needs no detail fetch"
    );
    assert_eq!(status(&store, 102).await, (false, ListingStatus::Removed));
    assert_eq!(status(&store, 101).await, (true, ListingStatus::Active));
    let a = store
        .get(&doc_id_from_url(&url(101)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        a.last_seen_at,
        Some(t(1)),
        "seen in search → confirmed current"
    );
    assert_eq!(a.updated_at, t(0), "content unchanged");

    // Day 2: B is relisted.
    let day2 = site(&[A, B]).page(&url(102), 200, detail_page(&B));
    let r = run(&store, &day2, t(2)).await;
    assert_eq!(r.reactivated, 1);
    let b = store
        .get(&doc_id_from_url(&url(102)))
        .await
        .unwrap()
        .unwrap();
    assert!(b.is_active && b.removed_at.is_none());
    assert_eq!(b.scraped_at, t(0), "first-seen date preserved");
}

#[tokio::test]
async fn ads_redirected_away_are_removed_but_live_unlisted_ads_stay() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A, B])
            .page(&url(101), 200, detail_page(&A))
            .page(&url(102), 200, detail_page(&B)),
        t(0),
    )
    .await;

    // Neither is in search anymore: A still has a live page (fell off the
    // walked pages), B redirects to the home page (deleted).
    let f = site(&[]).page(&url(101), 200, detail_page(&A)).redirect(
        &url(102),
        "https://riyasewana.com/",
        "<html>home</html>",
    );
    let r = run(&store, &f, t(1)).await;
    assert_eq!(r.verified_live, 1);
    assert_eq!(r.removed, 1);
    assert_eq!(status(&store, 101).await, (true, ListingStatus::Active));
    assert_eq!(status(&store, 102).await, (false, ListingStatus::Removed));
}

#[tokio::test]
async fn price_changes_trigger_a_refresh() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A]).page(&url(101), 200, detail_page(&A)),
        t(0),
    )
    .await;
    let cheaper = Ad {
        price: "Rs. 28,500,000",
        ..A
    };
    let f = site(&[Ad { ..cheaper }]).page(&url(101), 200, detail_page(&cheaper));
    let r = run(&store, &f, t(1)).await;
    assert!(f.requests().contains(&url(101)));
    assert_eq!(r.updated, 1);
    let a = store
        .get(&doc_id_from_url(&url(101)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(a.price_lkr, Some(28_500_000));
    assert_eq!(a.updated_at, t(1));
}

#[tokio::test]
async fn unverifiable_ads_expire_after_the_staleness_window() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A, B])
            .page(&url(101), 200, detail_page(&A))
            .page(&url(102), 200, detail_page(&B)),
        t(0),
    )
    .await;

    // A vanishes from search and its page cannot be fetched (network error).
    let f = site(&[B]);
    let r = run(&store, &f, t(5)).await;
    assert_eq!(r.expired, 0, "5 days is within the window");
    assert_eq!(status(&store, 101).await, (true, ListingStatus::Active));

    let r = run(&store, &f, t(15)).await;
    assert_eq!(r.expired, 1);
    assert_eq!(status(&store, 101).await, (false, ListingStatus::Expired));
    assert_eq!(status(&store, 102).await, (true, ListingStatus::Active));
}

#[tokio::test]
async fn blocked_site_changes_nothing_within_the_window() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A]).page(&url(101), 200, detail_page(&A)),
        t(0),
    )
    .await;

    let cloudflare = "<html><head><title>Attention Required! | Cloudflare</title></head><body>blocked</body></html>";
    let f = FixtureFetcher::new().page(JEEP, 403, cloudflare);
    let r = run(&store, &f, t(1)).await;
    assert!(r.blocked && !r.discovery_complete);
    assert_eq!((r.removed, r.expired), (0, 0));
    assert_eq!(
        f.requests(),
        vec![JEEP.to_string()],
        "stops at the first block page"
    );
    assert_eq!(status(&store, 101).await, (true, ListingStatus::Active));
}

#[tokio::test]
async fn layout_change_aborts_before_deactivating_anything() {
    let store = MemoryStore::new();
    let ads: Vec<Ad> = (0..12)
        .map(|i| Ad {
            id: 200 + i,
            title: "Toyota Hilux Double Cab 2018",
            price: "Rs. 15,000,000",
        })
        .collect();
    let mut f = site(&ads);
    for a in &ads {
        f = f.page(&url(a.id), 200, detail_page(a));
    }
    run(&store, &f, t(0)).await;
    assert_eq!(store.active(None).await.unwrap().len(), 12);

    // Redesign: search still works for 2 ads, every detail page is unrecognisable.
    let mut f = site(&ads[..2]);
    for a in &ads {
        f = f.page(
            &url(a.id),
            200,
            "<html><div class='new-layout'>?</div></html>",
        );
    }
    // Force detail fetches for the listed ads by changing their price.
    let listed: Vec<Ad> = ads[..2]
        .iter()
        .map(|a| Ad {
            price: "Rs. 14,000,000",
            ..*a
        })
        .collect();
    f = f.page(JEEP, 200, search_page(&listed));
    let r = run(&store, &f, t(1)).await;
    assert!(r.aborted, "{r:?}");
    assert_eq!((r.removed, r.expired), (0, 0));
    assert_eq!(store.active(None).await.unwrap().len(), 12);
}

#[tokio::test]
async fn past_expiry_date_expires_without_network() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A]).page(&url(101), 200, detail_page(&A)),
        t(0),
    )
    .await;
    let id = doc_id_from_url(&url(101));
    let mut a = store.get(&id).await.unwrap().unwrap();
    a.expires_at = Some(t(2));
    store.put(&a).await.unwrap();

    let r = run(&store, &site(&[]), t(3)).await;
    assert_eq!(r.expired, 1);
    assert_eq!(status(&store, 101).await, (false, ListingStatus::Expired));
}

#[tokio::test]
async fn dry_run_writes_nothing() {
    let store = MemoryStore::new();
    let f = site(&[A]).page(&url(101), 200, detail_page(&A));
    let opts = RunOptions {
        dry_run: true,
        ..Default::default()
    };
    let r = run_source(&store, &Riyasewana::new(5), &f, &opts, t(0))
        .await
        .unwrap();
    assert_eq!(r.inserted, 1);
    assert!(store.is_empty().await);
}

#[tokio::test]
async fn legacy_documents_get_a_grace_period_and_duplicates_are_retired() {
    let store = MemoryStore::new();
    run(
        &store,
        &site(&[A]).page(&url(101), 200, detail_page(&A)),
        t(0),
    )
    .await;

    // A document written by the Python scraper: no last_seen_at, old dates.
    let mut legacy = store
        .get(&doc_id_from_url(&url(101)))
        .await
        .unwrap()
        .unwrap();
    legacy.id = "legacy".into();
    legacy.source_url = "https://riyasewana.com/buy/old-format-999".into();
    legacy.last_seen_at = None;
    legacy.scraped_at = t(-90);
    store.put(&legacy).await.unwrap();

    // Not verifiable (no fixture → network error): it must not expire yet.
    let r = run(&store, &site(&[A]), t(1)).await;
    assert_eq!(r.expired, 0);
    let l = store.get("legacy").await.unwrap().unwrap();
    assert!(l.is_active);
    assert_eq!(l.last_seen_at, Some(t(1)), "grace period starts now");
    // ...but it does once the window passes without confirmation.
    run(&store, &site(&[A]), t(16)).await;
    assert_eq!(
        store.get("legacy").await.unwrap().unwrap().status,
        ListingStatus::Expired
    );

    // A legacy duplicate whose page resolves to the canonical ad is retired.
    let mut dup = store
        .get(&doc_id_from_url(&url(101)))
        .await
        .unwrap()
        .unwrap();
    dup.id = "dup".into();
    dup.source_url = format!("{}?ref=old", url(101));
    store.put(&dup).await.unwrap();
    let f =
        site(&[])
            .page(&dup.source_url, 200, detail_page(&A))
            .page(&url(101), 200, detail_page(&A));
    run(&store, &f, t(17)).await;
    let d = store.get("dup").await.unwrap().unwrap();
    assert_eq!(d.status, ListingStatus::Removed);
    assert!(
        store
            .get(&doc_id_from_url(&url(101)))
            .await
            .unwrap()
            .unwrap()
            .is_active
    );
}
