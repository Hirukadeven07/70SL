//! Scrape → normalise → upsert → lifecycle sweep, for one source.
//!
//! # How current and old ads are told apart
//!
//! 1. **Discovery** walks the source's search pages. Every ad found there is
//!    live right now, so its `last_seen_at` is refreshed and it is
//!    (re)activated.
//! 2. **Detail** pages are fetched for new ads, changed ads (price/mileage
//!    differs from what is stored), ads missing a description and ads not
//!    refreshed for `refresh_after`. The detail page also yields the seller's
//!    posting date and, on ikman, the ad's published expiry date.
//! 3. **Sweep**: active ads of this source that discovery did *not* see are
//!    re-checked one by one on their own page (oldest first, up to
//!    `verify_budget` per run):
//!    * HTTP 404/410, a redirect away from the ad, an "ad removed" page or a
//!      non-published status → `removed`;
//!    * the ad turned into something that is not a vehicle for sale → `removed`;
//!    * still live → `last_seen_at` refreshed (it merely fell outside the
//!      search pages we walk).
//! 4. Independently of network access: an ad whose source-published expiry
//!    date has passed, or that has not been confirmed live for `stale_after`,
//!    becomes `expired`.
//!
//! Safety: a detail page that cannot be understood never deactivates a
//! listing, and if most detail pages in a run fail to parse (the site layout
//! changed) the run stops before the sweep so nothing is wrongly removed.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use sl70_core::hash::doc_id_from_url;
use sl70_core::normalise::{parse_mileage, parse_price, to_listing};
use sl70_core::relevance::classify;
use sl70_core::{Listing, ListingStatus, RawListing};
use sl70_store::ListingStore;

use crate::http::Fetcher;
use crate::sources::{Detail, Source};

#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Max detail pages fetched for discovered ads per run.
    pub max_details: usize,
    /// Max unseen ads re-checked per run.
    pub verify_budget: usize,
    /// Ads not confirmed live for this long become `expired`.
    pub stale_after: Duration,
    /// Re-fetch detail pages of unchanged ads after this long.
    pub refresh_after: Duration,
    /// Skip the write when an unchanged ad was confirmed this recently.
    pub touch_interval: Duration,
    /// Report what would happen without writing.
    pub dry_run: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            max_details: 400,
            verify_budget: 300,
            stale_after: Duration::days(14),
            refresh_after: Duration::days(7),
            touch_interval: Duration::hours(12),
            dry_run: false,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub source: String,
    pub discovered: usize,
    pub discovery_complete: bool,
    pub blocked: bool,
    /// Stopped early because detail pages could not be parsed.
    pub aborted: bool,
    pub irrelevant: usize,
    pub inserted: usize,
    pub updated: usize,
    pub reactivated: usize,
    pub unchanged: usize,
    pub details_fetched: usize,
    pub details_failed: usize,
    pub verified_live: usize,
    pub removed: usize,
    pub expired: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Inserted,
    Updated,
    Reactivated,
    Unchanged,
}

/// Fill gaps in `primary` from `fallback` (detail page first, card second).
fn overlay(mut primary: RawListing, fallback: &RawListing) -> RawListing {
    macro_rules! fill {
        ($($f:ident),*) => { $( if primary.$f.is_none() { primary.$f = fallback.$f.clone(); } )* };
    }
    fill!(
        source_id,
        body_hint,
        make,
        model,
        year,
        price,
        mileage,
        fuel,
        transmission,
        condition,
        location,
        district,
        description,
        posted_at,
        expires_at
    );
    if primary.title.trim().is_empty() {
        primary.title = fallback.title.clone();
    }
    if primary.image_urls.is_empty() {
        primary.image_urls = fallback.image_urls.clone();
    }
    primary
}

/// Everything except bookkeeping timestamps; used to decide `updated_at`.
fn same_content(a: &Listing, b: &Listing) -> bool {
    let strip = |l: &Listing| {
        let mut l = l.clone();
        let epoch = DateTime::<Utc>::UNIX_EPOCH;
        l.scraped_at = epoch;
        l.updated_at = epoch;
        l.last_seen_at = None;
        l.removed_at = None;
        l.status = ListingStatus::Active;
        l.is_active = true;
        l
    };
    strip(a) == strip(b)
}

/// Merge a freshly scraped listing into what is stored.
fn merge(old: Option<&Listing>, fresh: Listing, now: DateTime<Utc>) -> (Listing, Outcome) {
    let Some(old) = old else {
        return (fresh, Outcome::Inserted);
    };
    let mut l = fresh;
    macro_rules! keep {
        ($($f:ident),*) => { $( if l.$f.is_none() { l.$f = old.$f.clone(); } )* };
    }
    keep!(
        source_id,
        body_type,
        make,
        model,
        year,
        price_lkr,
        mileage_km,
        fuel_type,
        transmission,
        condition,
        district,
        location,
        description,
        expires_at
    );
    if l.image_urls.is_empty() {
        l.image_urls = old.image_urls.clone();
    }
    // The original posting date is the earliest one we have seen (cards can
    // show "bumped" dates).
    l.posted_at = match (old.posted_at, l.posted_at) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    l.id = old.id.clone();
    l.scraped_at = old.scraped_at;
    l.last_seen_at = Some(now);
    l.removed_at = None;
    l.is_active = true;
    l.status = ListingStatus::Active;
    l.content_hash = sl70_core::hash::content_hash(&l.title, l.price_lkr, l.mileage_km);

    let changed = !same_content(old, &l);
    l.updated_at = if changed || !old.is_active {
        now
    } else {
        old.updated_at
    };
    let outcome = if !old.is_active {
        Outcome::Reactivated
    } else if changed {
        Outcome::Updated
    } else {
        Outcome::Unchanged
    };
    (l, outcome)
}

struct Run<'a> {
    store: &'a dyn ListingStore,
    source: &'a dyn Source,
    fetcher: &'a dyn Fetcher,
    opts: &'a RunOptions,
    now: DateTime<Utc>,
    report: RunReport,
    detail_attempts: usize,
    blocked: bool,
}

impl Run<'_> {
    async fn write(&self, listing: &Listing) -> anyhow::Result<()> {
        if self.opts.dry_run {
            tracing::info!(id = %listing.id, status = ?listing.status, title = %listing.title, "[dry-run] write");
            return Ok(());
        }
        self.store.put(listing).await
    }

    fn layout_broken(&self) -> bool {
        self.detail_attempts >= 10 && self.report.details_failed * 2 > self.detail_attempts
    }

    async fn fetch_detail(&mut self, url: &str) -> Detail {
        self.detail_attempts += 1;
        self.report.details_fetched += 1;
        let d = self.source.detail(self.fetcher, url).await;
        match &d {
            Detail::Failed(why) => {
                self.report.details_failed += 1;
                tracing::warn!(url, why = %why, "detail page failed");
            }
            Detail::Blocked => {
                tracing::warn!(url, "blocked while fetching detail; pausing this source");
                self.blocked = true;
            }
            _ => {}
        }
        d
    }

    async fn upsert(&mut self, old: Option<&Listing>, fresh: Listing) -> anyhow::Result<()> {
        let (listing, outcome) = merge(old, fresh, self.now);
        match outcome {
            Outcome::Inserted => self.report.inserted += 1,
            Outcome::Updated => self.report.updated += 1,
            Outcome::Reactivated => self.report.reactivated += 1,
            Outcome::Unchanged => self.report.unchanged += 1,
        }
        let recently_touched = old
            .and_then(|o| o.last_seen_at)
            .is_some_and(|t| self.now - t < self.opts.touch_interval);
        if outcome == Outcome::Unchanged && recently_touched {
            return Ok(());
        }
        self.write(&listing).await
    }

    async fn deactivate(
        &mut self,
        old: &Listing,
        status: ListingStatus,
        why: &str,
    ) -> anyhow::Result<()> {
        if !old.is_active {
            return Ok(());
        }
        let mut l = old.clone();
        l.mark_inactive(status, self.now);
        match status {
            ListingStatus::Removed => self.report.removed += 1,
            ListingStatus::Expired => self.report.expired += 1,
            ListingStatus::Active => unreachable!(),
        }
        tracing::info!(url = %l.source_url, ?status, why, "deactivated");
        self.write(&l).await
    }

    fn needs_detail(&self, old: Option<&Listing>, card: &RawListing) -> bool {
        let Some(old) = old else { return true };
        if !old.is_active || old.description.is_none() || old.image_urls.is_empty() {
            return true;
        }
        if self.now - old.updated_at > self.opts.refresh_after {
            return true;
        }
        let card_price = card.price.as_deref().and_then(parse_price);
        let card_mileage = card.mileage.as_deref().and_then(parse_mileage);
        (card_price.is_some() && card_price != old.price_lkr)
            || (card_mileage.is_some() && card_mileage != old.mileage_km)
    }

    async fn process_card(
        &mut self,
        card: RawListing,
        old: Option<&Listing>,
    ) -> anyhow::Result<()> {
        let can_fetch = !self.blocked
            && !self.report.aborted
            && self.report.details_fetched < self.opts.max_details;
        if can_fetch && self.needs_detail(old, &card) {
            match self.fetch_detail(&card.source_url).await {
                Detail::Live(raw) => {
                    let merged = overlay(*raw, &card);
                    return match to_listing(&merged, self.now) {
                        Some(l) => self.upsert(old, l).await,
                        None => {
                            self.report.irrelevant += 1;
                            match old {
                                Some(o) => {
                                    self.deactivate(o, ListingStatus::Removed, "no longer relevant")
                                        .await
                                }
                                None => Ok(()),
                            }
                        }
                    };
                }
                Detail::Gone(why) | Detail::NotForSale(why) => {
                    return match old {
                        Some(o) => self.deactivate(o, ListingStatus::Removed, &why).await,
                        None => {
                            self.report.irrelevant += 1;
                            Ok(())
                        }
                    };
                }
                Detail::Blocked | Detail::Failed(_) => {
                    if self.layout_broken() && !self.report.aborted {
                        tracing::error!(
                            source = self.source.name(),
                            failed = self.report.details_failed,
                            attempts = self.detail_attempts,
                            "most detail pages failed to parse; the site layout probably changed. \
                             Skipping further detail fetches and the sweep for this run."
                        );
                        self.report.aborted = true;
                    }
                }
            }
        }
        // Card-only path: the ad is listed in search, so it is current.
        match old {
            Some(o) => self.confirm_from_card(o, &card).await,
            None => match to_listing(&card, self.now) {
                Some(l) => self.upsert(None, l).await,
                None => {
                    self.report.irrelevant += 1;
                    Ok(())
                }
            },
        }
    }

    /// The ad is listed in search but its detail page was not (or could not
    /// be) fetched. Keep the stored detail-quality data, apply the card's
    /// price/mileage if they changed, and mark the ad as seen.
    async fn confirm_from_card(&mut self, old: &Listing, card: &RawListing) -> anyhow::Result<()> {
        let mut l = old.clone();
        if let Some(p) = card.price.as_deref().and_then(parse_price) {
            l.price_lkr = Some(p);
        }
        if let Some(m) = card.mileage.as_deref().and_then(parse_mileage) {
            l.mileage_km = Some(m);
        }
        l.content_hash = sl70_core::hash::content_hash(&l.title, l.price_lkr, l.mileage_km);
        let changed = l.price_lkr != old.price_lkr || l.mileage_km != old.mileage_km;
        l.last_seen_at = Some(self.now);
        if !old.is_active {
            l.is_active = true;
            l.status = ListingStatus::Active;
            l.removed_at = None;
            l.updated_at = self.now;
            self.report.reactivated += 1;
        } else if changed {
            l.updated_at = self.now;
            self.report.updated += 1;
        } else {
            self.report.unchanged += 1;
            let recent = old
                .last_seen_at
                .is_some_and(|t| self.now - t < self.opts.touch_interval);
            if recent {
                return Ok(());
            }
        }
        self.write(&l).await
    }

    async fn sweep(
        &mut self,
        existing: &HashMap<String, Listing>,
        seen: &HashSet<String>,
    ) -> anyhow::Result<()> {
        let mut unseen: Vec<&Listing> = existing
            .values()
            .filter(|l| l.is_active && !seen.contains(&l.id))
            .collect();
        unseen.sort_by_key(|l| l.last_seen_at.unwrap_or(l.scraped_at));
        let mut verified = 0usize;

        for old in unseen {
            if old.expires_at.is_some_and(|e| e <= self.now) {
                self.deactivate(old, ListingStatus::Expired, "past source expiry date")
                    .await?;
                continue;
            }
            let can_verify = !self.blocked
                && !self.report.aborted
                && verified < self.opts.verify_budget
                && self.source.owns(&old.source_url);
            if can_verify {
                verified += 1;
                match self.fetch_detail(&old.source_url).await {
                    Detail::Gone(why) | Detail::NotForSale(why) => {
                        self.deactivate(old, ListingStatus::Removed, &why).await?;
                        continue;
                    }
                    Detail::Live(raw) => match to_listing(&raw, self.now) {
                        Some(fresh) if fresh.id != old.id => {
                            // Stored under a non-canonical URL by an older
                            // scraper; the canonical document is kept instead.
                            self.deactivate(
                                old,
                                ListingStatus::Removed,
                                "superseded by canonical URL",
                            )
                            .await?;
                            continue;
                        }
                        Some(fresh) => {
                            self.report.verified_live += 1;
                            let (l, _) = merge(Some(old), fresh, self.now);
                            self.write(&l).await?;
                            continue;
                        }
                        None => {
                            self.deactivate(old, ListingStatus::Removed, "no longer relevant")
                                .await?;
                            continue;
                        }
                    },
                    Detail::Blocked | Detail::Failed(_) => {
                        if self.layout_broken() {
                            self.report.aborted = true;
                        }
                    }
                }
            }
            let Some(last) = old.last_seen_at else {
                // Written before lifecycle tracking existed: start its
                // staleness window now instead of expiring it on sight.
                let mut l = old.clone();
                l.last_seen_at = Some(self.now);
                self.write(&l).await?;
                continue;
            };
            if self.now - last > self.opts.stale_after {
                self.deactivate(
                    old,
                    ListingStatus::Expired,
                    "not seen within staleness window",
                )
                .await?;
            }
        }
        Ok(())
    }
}

/// Scrape one source end to end.
pub async fn run_source(
    store: &dyn ListingStore,
    source: &dyn Source,
    fetcher: &dyn Fetcher,
    opts: &RunOptions,
    now: DateTime<Utc>,
) -> anyhow::Result<RunReport> {
    let name = source.name();
    tracing::info!(source = name, "discovering listings");
    let discovery = source.discover(fetcher).await;

    let existing: HashMap<String, Listing> = store
        .by_source(name)
        .await?
        .into_iter()
        .map(|l| (l.id.clone(), l))
        .collect();

    let mut run = Run {
        store,
        source,
        fetcher,
        opts,
        now,
        report: RunReport {
            source: name.to_string(),
            discovered: discovery.cards.len(),
            discovery_complete: discovery.complete,
            blocked: discovery.blocked,
            ..Default::default()
        },
        detail_attempts: 0,
        blocked: discovery.blocked,
    };
    tracing::info!(
        source = name,
        cards = discovery.cards.len(),
        complete = discovery.complete,
        blocked = discovery.blocked,
        stored = existing.len(),
        "discovery finished"
    );

    let mut seen: HashSet<String> = HashSet::new();
    for card in discovery.cards {
        // Cheap pre-filter on the search card: obvious parts/rentals/wanted ads
        // are skipped without fetching their page.
        if !card.title.trim().is_empty()
            && card.title.split_whitespace().count() >= 2
            && classify(
                &card.title,
                card.body_hint.as_deref(),
                card.model.as_deref(),
            )
            .is_none()
            && !existing.contains_key(&doc_id_from_url(&card.source_url))
        {
            run.report.irrelevant += 1;
            continue;
        }
        let id = doc_id_from_url(&card.source_url);
        seen.insert(id.clone());
        let old = existing.get(&id);
        if let Err(e) = run.process_card(card, old).await {
            tracing::error!(source = name, error = %e, "failed to store listing");
        }
    }

    if run.report.aborted {
        tracing::error!(
            source = name,
            "run aborted before sweep; no listings were deactivated"
        );
    } else {
        run.sweep(&existing, &seen).await?;
    }
    run.report.blocked = run.blocked;
    Ok(run.report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(price: i64) -> Listing {
        let now = Utc::now();
        to_listing(
            &RawListing {
                source: "ikman".into(),
                source_url: "https://ikman.lk/en/ad/x".into(),
                title: "Toyota Hilux 2019".into(),
                price: Some(format!("Rs {price}")),
                ..Default::default()
            },
            now,
        )
        .unwrap()
    }

    #[test]
    fn merge_keeps_first_seen_and_detects_changes() {
        let t0 = Utc::now() - Duration::days(3);
        let mut old = listing(10_000_000);
        old.scraped_at = t0;
        old.updated_at = t0;
        old.description = Some("desc".into());
        let now = Utc::now();

        let (same, outcome) = merge(Some(&old), listing(10_000_000), now);
        assert_eq!(outcome, Outcome::Unchanged);
        assert_eq!(same.scraped_at, t0);
        assert_eq!(same.updated_at, t0);
        assert_eq!(
            same.description.as_deref(),
            Some("desc"),
            "card data must not erase detail data"
        );
        assert_eq!(same.last_seen_at, Some(now));

        let (changed, outcome) = merge(Some(&old), listing(9_000_000), now);
        assert_eq!(outcome, Outcome::Updated);
        assert_eq!(changed.updated_at, now);

        old.mark_inactive(ListingStatus::Expired, t0);
        let (back, outcome) = merge(Some(&old), listing(10_000_000), now);
        assert_eq!(outcome, Outcome::Reactivated);
        assert!(back.is_active && back.removed_at.is_none());
    }
}
