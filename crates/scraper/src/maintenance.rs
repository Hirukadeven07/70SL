//! One-off maintenance commands: re-classify stored listings and seed test data.

use chrono::Utc;
use sl70_core::normalise::to_listing;
use sl70_core::relevance::classify;
use sl70_core::{ListingStatus, RawListing};
use sl70_store::ListingStore;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub scanned: usize,
    pub junk: usize,
}

/// Deactivate (or delete with `hard`) stored listings that the current
/// relevance rules reject: parts, rentals, wanted ads, etc.
pub async fn cleanup(
    store: &dyn ListingStore,
    dry_run: bool,
    hard: bool,
) -> anyhow::Result<CleanupReport> {
    let now = Utc::now();
    let mut report = CleanupReport::default();
    for l in store.all().await? {
        report.scanned += 1;
        if classify(&l.title, l.body_type.as_deref(), l.model.as_deref()).is_some() {
            continue;
        }
        report.junk += 1;
        tracing::info!(id = %l.id, title = %l.title, hard, dry_run, "junk listing");
        if dry_run {
            continue;
        }
        if hard {
            store.delete(&l.id).await?;
        } else if l.is_active {
            let mut l = l;
            l.mark_inactive(ListingStatus::Removed, now);
            store.put(&l).await?;
        }
    }
    Ok(report)
}

/// Realistic sample listings for local development against the emulator.
pub fn seed_listings() -> Vec<RawListing> {
    let s = |v: &str| Some(v.to_string());
    let mk = |source: &str,
              url: &str,
              title: &str,
              make: &str,
              model: &str,
              year: &str,
              price: Option<&str>,
              km: &str,
              fuel: &str,
              gear: &str,
              loc: &str,
              desc: &str| RawListing {
        source: source.into(),
        source_url: url.into(),
        title: title.into(),
        make: s(make),
        model: s(model),
        year: s(year),
        price: price.map(str::to_string),
        mileage: s(km),
        fuel: s(fuel),
        transmission: s(gear),
        location: s(loc),
        description: s(desc),
        image_urls: vec![format!(
            "https://placehold.co/600x400?text={}",
            title.replace(' ', "+")
        )],
        ..Default::default()
    };
    vec![
        mk(
            "ikman",
            "https://ikman.lk/en/ad/toyota-hilux-double-cab-2019-seed-1",
            "Toyota Hilux Double Cab 2019 - Low Mileage",
            "Toyota",
            "Hilux",
            "2019",
            Some("Rs 18,500,000"),
            "62,000 km",
            "Diesel",
            "Automatic",
            "Colombo",
            "Well-maintained Hilux Double Cab. Single owner, full service history.",
        ),
        mk(
            "riyasewana",
            "https://riyasewana.com/buy/toyota-land-cruiser-prado-2017-seed-2",
            "Toyota Land Cruiser Prado 4x4 2017",
            "Toyota",
            "Land Cruiser Prado",
            "2017",
            Some("Rs. 29,800,000"),
            "88,000 km",
            "Diesel",
            "Automatic",
            "Kandy",
            "Prado VX in excellent condition. Sun roof, leather seats, rear camera.",
        ),
        mk(
            "sarathiads",
            "https://www.sarathiads.lk/vehicles/cars/mitsubishi-montero-2015-seed-3",
            "Mitsubishi Montero Sport 4WD 2015",
            "Mitsubishi",
            "Montero Sport",
            "2015",
            Some("Rs 14,200,000"),
            "130,000 km",
            "Diesel",
            "Automatic",
            "Gampaha",
            "Good condition. New tyres. All papers clear.",
        ),
        mk(
            "ikman",
            "https://ikman.lk/en/ad/ford-ranger-double-cab-2020-seed-4",
            "Ford Ranger Double Cab Wildtrak 2020",
            "Ford",
            "Ranger",
            "2020",
            Some("Rs 22,000,000"),
            "41,000 km",
            "Diesel",
            "Automatic",
            "Galle",
            "Ford Ranger Wildtrak. Bi-xenon headlights. Tow bar. Very clean.",
        ),
        mk(
            "riyasewana",
            "https://riyasewana.com/buy/toyota-fortuner-suv-2018-seed-5",
            "Toyota Fortuner SUV 2018 - Colombo",
            "Toyota",
            "Fortuner",
            "2018",
            Some("Rs. 21,500,000"),
            "74,000 km",
            "Diesel",
            "Automatic",
            "Colombo",
            "Fortuner in showroom condition. Original paint. All accessories.",
        ),
        mk(
            "ikman",
            "https://ikman.lk/en/ad/isuzu-d-max-double-cab-2016-seed-6",
            "Isuzu D-Max Double Cab 4WD 2016",
            "Isuzu",
            "D-Max",
            "2016",
            Some("Rs 11,900,000"),
            "155,000 km",
            "Diesel",
            "Manual",
            "Kurunegala",
            "D-Max 4WD in good working order. Canopy included.",
        ),
        mk(
            "sarathiads",
            "https://www.sarathiads.lk/vehicles/cars/nissan-navara-2021-seed-7",
            "Nissan Navara Double Cab 2021 - Negotiable",
            "Nissan",
            "Navara",
            "2021",
            None,
            "28,000 km",
            "Diesel",
            "Automatic",
            "Matara",
            "Navara Pro-4X. Price negotiable for serious buyers.",
        ),
        mk(
            "riyasewana",
            "https://riyasewana.com/buy/jeep-wrangler-4x4-2014-seed-8",
            "Jeep Wrangler 4x4 Sahara 2014",
            "Jeep",
            "Wrangler",
            "2014",
            Some("Rs. 17,800,000"),
            "98,000 km",
            "Petrol",
            "Automatic",
            "Colombo",
            "Hard top Wrangler Sahara. Lift kit installed. Rock rails.",
        ),
    ]
}

pub async fn seed(store: &dyn ListingStore, wipe: bool) -> anyhow::Result<usize> {
    let now = Utc::now();
    let mut n = 0;
    for raw in seed_listings() {
        let listing = to_listing(&raw, now).expect("seed listings are relevant");
        if wipe {
            store.delete(&listing.id).await?;
        } else {
            store.put(&listing).await?;
        }
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sl70_store::MemoryStore;

    #[tokio::test]
    async fn seed_then_cleanup_keeps_seed_and_drops_junk() {
        let store = MemoryStore::new();
        assert_eq!(seed(&store, false).await.unwrap(), 8);
        let mut junk = store.all().await.unwrap()[0].clone();
        junk.id = "junk".into();
        junk.title = "Toyota Hilux Revo Head Lamp".into();
        store.put(&junk).await.unwrap();

        let dry = cleanup(&store, true, false).await.unwrap();
        assert_eq!(
            dry,
            CleanupReport {
                scanned: 9,
                junk: 1
            }
        );
        assert!(store.get("junk").await.unwrap().unwrap().is_active);

        cleanup(&store, false, false).await.unwrap();
        let j = store.get("junk").await.unwrap().unwrap();
        assert!(!j.is_active);
        assert_eq!(j.status, ListingStatus::Removed);
        assert_eq!(store.active(None).await.unwrap().len(), 8);

        cleanup(&store, false, true).await.unwrap();
        assert!(store.get("junk").await.unwrap().is_none());
        assert_eq!(seed(&store, true).await.unwrap(), 8);
        assert!(store.is_empty().await);
    }
}
