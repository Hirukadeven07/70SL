//! Listing persistence.
//!
//! [`ListingStore`] abstracts the database so the scraper pipeline and the API
//! can be exercised against [`MemoryStore`] in tests and [`FirestoreStore`] in
//! production.

mod firestore_store;
mod memory;

use async_trait::async_trait;
use sl70_core::Listing;

pub use firestore_store::{FirestoreConfig, FirestoreStore};
pub use memory::MemoryStore;

pub const LISTINGS_COLLECTION: &str = "listings";

#[async_trait]
pub trait ListingStore: Send + Sync {
    /// Fetch one listing by document ID.
    async fn get(&self, id: &str) -> anyhow::Result<Option<Listing>>;

    /// Create or fully replace a listing.
    async fn put(&self, listing: &Listing) -> anyhow::Result<()>;

    /// Permanently delete a listing.
    async fn delete(&self, id: &str) -> anyhow::Result<()>;

    /// All active listings, optionally restricted to one body type.
    async fn active(&self, body_type: Option<&str>) -> anyhow::Result<Vec<Listing>>;

    /// All listings scraped from `source` (active and inactive).
    async fn by_source(&self, source: &str) -> anyhow::Result<Vec<Listing>>;

    /// Every listing in the collection.
    async fn all(&self) -> anyhow::Result<Vec<Listing>>;

    /// Cheap connectivity check used by `/health`.
    async fn ping(&self) -> anyhow::Result<()>;
}

/// Repair documents written by older versions that predate `status`.
pub(crate) fn upgrade_legacy(mut l: Listing) -> Listing {
    use sl70_core::ListingStatus;
    if !l.is_active && l.status.is_active() {
        l.status = ListingStatus::Removed;
    }
    if l.is_active && !l.status.is_active() {
        l.is_active = false;
    }
    l
}
