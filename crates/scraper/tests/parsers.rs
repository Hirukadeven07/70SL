//! Parser tests against real pages captured from the sites (contact details scrubbed).

use sl70_core::normalise::to_listing;
use sl70_scraper::sources::{ikman, riyasewana, sarathiads, Detail};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn ikman_search_keeps_only_vehicles_for_sale() {
    let (cards, pages) = ikman::parse_search(&fixture("ikman_search_hilux.html")).unwrap();
    assert_eq!(pages, 21, "511 results / 25 per page");
    // 28 results: 4 parts ads, a rental and a "for hire" service are other categories.
    assert_eq!(cards.len(), 22);
    assert!(cards
        .iter()
        .all(|c| c.source_url.starts_with("https://ikman.lk/en/ad/")));
    assert!(!cards
        .iter()
        .any(|c| c.title.to_lowercase().contains("lamp")));
    assert!(!cards
        .iter()
        .any(|c| c.title.to_lowercase().contains("rent")));

    let first = cards
        .iter()
        .find(|c| {
            c.source_url == "https://ikman.lk/en/ad/toyota-hilux-revo-rocco-2020-for-sale-colombo-1"
        })
        .expect("organic result present");
    assert_eq!(first.title, "Toyota Hilux 2020");
    assert_eq!(first.price.as_deref(), Some("Rs 21,200,000"));
    assert_eq!(first.mileage.as_deref(), Some("92,000 km"));
    assert_eq!(first.body_hint.as_deref(), Some("SUV / 4x4"));
    assert_eq!(first.condition.as_deref(), Some("Used"));
    assert_eq!(first.image_urls.len(), 5);
    assert!(first.image_urls[0]
        .starts_with("https://i.ikman-st.com/toyota-hilux-revo-rocco-2020-for-sale-colombo-1/"));
    assert!(first.image_urls[0].ends_with("/620/466/fitted.jpg"));

    let l = to_listing(first, chrono::Utc::now()).unwrap();
    assert_eq!(l.body_type.as_deref(), Some("double_cab"));
    assert_eq!(l.price_lkr, Some(21_200_000));
    assert_eq!(l.district.as_deref(), Some("colombo"));
}

#[test]
fn ikman_detail_extracts_dates_and_properties() {
    let url = "https://ikman.lk/en/ad/toyota-hilux-revo-rocco-2020-for-sale-colombo-1";
    let Detail::Live(raw) = ikman::parse_detail(url, 200, &fixture("ikman_ad_hilux.html")) else {
        panic!("expected live ad")
    };
    assert_eq!(raw.source_url, url);
    assert_eq!(raw.make.as_deref(), Some("Toyota"));
    assert_eq!(raw.model.as_deref(), Some("Hilux"));
    assert_eq!(raw.year.as_deref(), Some("2020"));
    assert_eq!(raw.fuel.as_deref(), Some("Diesel"));
    assert_eq!(raw.transmission.as_deref(), Some("Automatic"));
    assert_eq!(raw.district.as_deref(), Some("Colombo"));
    assert_eq!(raw.location.as_deref(), Some("Malabe"));
    assert_eq!(
        raw.posted_at.unwrap().to_rfc3339(),
        "2026-12-03T17:42:48+00:00"
    );
    assert_eq!(
        raw.expires_at.unwrap().to_rfc3339(),
        "2027-01-21T05:25:15+00:00"
    );
    assert!(raw
        .description
        .as_deref()
        .unwrap()
        .contains("Hilux Revo Rocco"));
    assert!(!raw.image_urls.is_empty());

    let l = to_listing(&raw, chrono::Utc::now()).unwrap();
    assert_eq!(l.make.as_deref(), Some("toyota"));
    assert_eq!(l.model.as_deref(), Some("hilux"));
    assert_eq!(l.year, Some(2020));
    assert_eq!(l.mileage_km, Some(92_000));
    assert_eq!(l.district.as_deref(), Some("colombo"));
}

#[test]
fn ikman_removed_ads_are_gone() {
    let body = fixture("ikman_ad_gone.html");
    assert!(matches!(
        ikman::parse_detail("u", 410, &body),
        Detail::Gone(_)
    ));
    // Even if served with 200, the embedded Failure 404 means gone.
    assert!(matches!(
        ikman::parse_detail("u", 200, &body),
        Detail::Gone(_)
    ));
    // Unpublished status means gone.
    let expired = fixture("ikman_ad_hilux.html")
        .replace("\"status\": \"published\"", "\"status\": \"expired\"");
    assert!(matches!(
        ikman::parse_detail("u", 200, &expired),
        Detail::Gone(_)
    ));
    // A "wanted" ad is not for sale.
    let wanted =
        fixture("ikman_ad_hilux.html").replace("\"type\": \"for_sale\"", "\"type\": \"to_buy\"");
    assert!(matches!(
        ikman::parse_detail("u", 200, &wanted),
        Detail::NotForSale(_)
    ));
    // Garbage never deactivates anything.
    assert!(matches!(
        ikman::parse_detail("u", 200, "<html></html>"),
        Detail::Failed(_)
    ));
}

#[test]
fn riyasewana_search_cards() {
    let (cards, has_next) = riyasewana::parse_search(&fixture("riyasewana_search_jeep.html"));
    assert!(has_next);
    assert!(cards.len() >= 30, "got {}", cards.len());
    assert!(cards
        .iter()
        .all(|c| c.source_url.starts_with("https://riyasewana.com/buy/")));
    let first = &cards[0];
    assert_eq!(
        first.source_url,
        "https://riyasewana.com/buy/jeep-compass-longitude-sale-maharagama-11717268"
    );
    assert_eq!(first.title, "Jeep Compass Longitude 2019 SUV");
    assert_eq!(first.price.as_deref(), Some("Rs. 14,200,000"));
    assert_eq!(first.year.as_deref(), Some("2019"));
    assert_eq!(first.location.as_deref(), Some("Maharagama"));
    assert_eq!(first.mileage.as_deref(), Some("69,000 km"));
    assert_eq!(first.source_id.as_deref(), Some("11717268"));
    assert!(first.posted_at.is_some());
    assert_eq!(
        first.image_urls,
        vec!["https://riyasewana.com/uploads/jeep-compass-longitude-311202504691.jpg"]
    );

    let l = to_listing(first, chrono::Utc::now()).unwrap();
    assert_eq!(l.body_type.as_deref(), Some("suv"));
    assert_eq!(l.district.as_deref(), Some("colombo"));
    assert_eq!(l.year, Some(2019));
}

#[test]
fn riyasewana_detail() {
    let url = "https://riyasewana.com/buy/jeep-wrangler-sale-nittambuwa-11699945";
    let Detail::Live(raw) =
        riyasewana::parse_detail(url, 200, url, &fixture("riyasewana_ad_wrangler.html"))
    else {
        panic!("expected live ad")
    };
    assert_eq!(raw.title, "Jeep Wrangler 2015 SUV (Used)");
    assert_eq!(raw.price.as_deref(), Some("Negotiable"));
    assert_eq!(raw.make.as_deref(), Some("Jeep"));
    assert_eq!(raw.model.as_deref(), Some("Wrangler"));
    assert_eq!(raw.year.as_deref(), Some("2015"));
    assert_eq!(raw.mileage.as_deref(), Some("157,000 km"));
    assert_eq!(raw.transmission.as_deref(), Some("Automatic"));
    assert_eq!(raw.fuel.as_deref(), Some("Diesel"));
    assert_eq!(raw.location.as_deref(), Some("Nittambuwa"));
    assert_eq!(
        raw.posted_at.unwrap().to_rfc3339(),
        "2026-05-26T17:07:00+00:00"
    );
    assert_eq!(raw.image_urls.len(), 9);
    let desc = raw.description.as_deref().unwrap();
    assert!(
        desc.contains("Jeep Wrangler") && desc.contains('\n'),
        "line breaks kept: {desc:?}"
    );

    let l = to_listing(&raw, chrono::Utc::now()).unwrap();
    assert_eq!(l.body_type.as_deref(), Some("4x4"));
    assert_eq!(l.district.as_deref(), Some("gampaha"));
    assert_eq!(l.condition.as_deref(), Some("used"));
    assert_eq!(l.price_lkr, None);
}

#[test]
fn riyasewana_removed_and_blocked() {
    let url = "https://riyasewana.com/buy/jeep-wrangler-sale-nittambuwa-11699945";
    assert!(matches!(
        riyasewana::parse_detail(url, 404, url, ""),
        Detail::Gone(_)
    ));
    assert!(matches!(
        riyasewana::parse_detail(
            url,
            200,
            "https://riyasewana.com/",
            "<html><h1>Home</h1></html>"
        ),
        Detail::Gone(_)
    ));
    assert!(matches!(
        riyasewana::parse_detail(
            url,
            200,
            url,
            "<html><body>Sorry, Ad not found</body></html>"
        ),
        Detail::Gone(_)
    ));
    assert!(matches!(
        riyasewana::parse_detail(url, 200, url, "<html><p>?</p></html>"),
        Detail::Failed(_)
    ));
}

#[test]
fn riyasewana_canonical_urls() {
    assert_eq!(
        riyasewana::canonical("//riyasewana.com/buy/x-123?ref=a#b").as_deref(),
        Some("https://riyasewana.com/buy/x-123")
    );
    assert_eq!(riyasewana::canonical("/search/jeep?page=2"), None);
}

#[test]
fn sarathiads_json_ld_detail() {
    let html = r#"<html><head>
      <meta property="og:image" content="https://www.sarathiads.lk/img/og.jpg">
      <script type="application/ld+json">{"@context":"https://schema.org","@type":"Car",
        "name":"Toyota Land Cruiser Prado 2016","brand":{"@type":"Brand","name":"Toyota"},
        "model":"Land Cruiser Prado","vehicleModelDate":"2016","fuelType":"Diesel",
        "vehicleTransmission":"Automatic","mileageFromOdometer":{"@type":"QuantitativeValue","value":"85000","unitCode":"KMT"},
        "image":["https://www.sarathiads.lk/img/1.jpg","https://www.sarathiads.lk/img/2.jpg"],
        "datePosted":"2026-11-30",
        "offers":{"@type":"Offer","price":"27500000","priceCurrency":"LKR","availability":"https://schema.org/InStock"}}</script>
      </head><body><h1>Prado</h1><table><tr><th>Location</th><td>Kurunegala</td></tr></table></body></html>"#;
    let url = "https://www.sarathiads.lk/vehicles/cars/toyota-prado-2016-123456";
    let Detail::Live(raw) = sarathiads::parse_detail(url, 200, url, html) else {
        panic!()
    };
    assert_eq!(raw.title, "Toyota Land Cruiser Prado 2016");
    assert_eq!(raw.make.as_deref(), Some("Toyota"));
    assert_eq!(raw.price.as_deref(), Some("27500000"));
    assert_eq!(raw.mileage.as_deref(), Some("85000"));
    assert_eq!(raw.location.as_deref(), Some("Kurunegala"));
    assert_eq!(raw.image_urls.len(), 2);
    let l = to_listing(&raw, chrono::Utc::now()).unwrap();
    assert_eq!(l.body_type.as_deref(), Some("4x4"));
    assert_eq!(l.district.as_deref(), Some("kurunegala"));
    assert_eq!(l.year, Some(2016));

    let sold = html.replace("InStock", "SoldOut");
    assert!(matches!(
        sarathiads::parse_detail(url, 200, url, &sold),
        Detail::Gone(_)
    ));
}

#[test]
fn sarathiads_fallback_markup_and_search() {
    let html = r#"<html><body><h1>Nissan Navara Double Cab 2021</h1>
      <div class="price">Rs. 19,900,000</div>
      <ul><li>Year: 2021</li><li>Mileage: 28,000 km</li><li>Fuel: Diesel</li><li>Location: Matara</li></ul>
      <div class="description">Pro-4X<br>One owner</div></body></html>"#;
    let url = "https://www.sarathiads.lk/vehicles/cars/nissan-navara-2021-987654";
    let Detail::Live(raw) = sarathiads::parse_detail(url, 200, url, html) else {
        panic!()
    };
    let l = to_listing(&raw, chrono::Utc::now()).unwrap();
    assert_eq!(l.body_type.as_deref(), Some("double_cab"));
    assert_eq!(l.price_lkr, Some(19_900_000));
    assert_eq!(l.mileage_km, Some(28_000));
    assert_eq!(l.district.as_deref(), Some("matara"));
    assert_eq!(l.description.as_deref(), Some("Pro-4X\nOne owner"));

    let search = r#"<html><body>
      <a href="/vehicles/cars/double-cab">Double Cab</a>
      <a href="/vehicles/cars/double-cab?page=2">2</a>
      <a href="/vehicles/cars/nissan-navara-2021-987654" title="Nissan Navara 2021">img</a>
      <a href="/vehicles/cars/nissan-navara-2021-987654">Nissan Navara 2021 Double Cab</a>
      <a href="https://facebook.com/share/123456">fb</a>
      <a rel="next" href="/vehicles/cars/double-cab?page=2">Next</a></body></html>"#;
    let (cards, next) =
        sarathiads::parse_search("https://www.sarathiads.lk/vehicles/cars/double-cab", search);
    assert!(next);
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0].source_url,
        "https://www.sarathiads.lk/vehicles/cars/nissan-navara-2021-987654"
    );
    assert_eq!(cards[0].title, "Nissan Navara 2021 Double Cab");
}
