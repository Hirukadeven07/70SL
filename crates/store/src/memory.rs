use std::collections::BTreeMap;

use async_trait::async_trait;
use sl70_core::Listing;
use tokio::sync::RwLock;

use crate::ListingStore;

/// In-process store used by tests and local dry runs.
#[derive(Default)]
pub struct MemoryStore {
    docs: RwLock<BTreeMap<String, Listing>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn len(&self) -> usize {
        self.docs.read().await.len()
    }

    pub async fn is_empty(&self) -> bool {
        self.docs.read().await.is_empty()
    }
}

#[async_trait]
impl ListingStore for MemoryStore {
    async fn get(&self, id: &str) -> anyhow::Result<Option<Listing>> {
        Ok(self.docs.read().await.get(id).cloned())
    }

    async fn put(&self, listing: &Listing) -> anyhow::Result<()> {
        self.docs
            .write()
            .await
            .insert(listing.id.clone(), listing.clone());
        Ok(())
    }

    async fn delete(&self, id: &str) -> anyhow::Result<()> {
        self.docs.write().await.remove(id);
        Ok(())
    }

    async fn active(&self, body_type: Option<&str>) -> anyhow::Result<Vec<Listing>> {
        Ok(self
            .docs
            .read()
            .await
            .values()
            .filter(|l| l.is_active)
            .filter(|l| body_type.is_none() || l.body_type.as_deref() == body_type)
            .cloned()
            .collect())
    }

    async fn by_source(&self, source: &str) -> anyhow::Result<Vec<Listing>> {
        Ok(self
            .docs
            .read()
            .await
            .values()
            .filter(|l| l.source == source)
            .cloned()
            .collect())
    }

    async fn all(&self) -> anyhow::Result<Vec<Listing>> {
        Ok(self.docs.read().await.values().cloned().collect())
    }

    async fn ping(&self) -> anyhow::Result<()> {
        Ok(())
    }
}
