//! Firestore implementation of [`ListingStore`].
//!
//! Field names and types match the documents written by the original Python
//! scraper, so existing data keeps working after the migration.

use std::path::PathBuf;

use anyhow::Context;
use async_trait::async_trait;
use base64::Engine;
use chrono::{DateTime, Utc};
use firestore::{FirestoreDb, FirestoreDbOptions, FirestoreInstant};
use serde::{Deserialize, Serialize};
use sl70_core::{Listing, ListingStatus};

use crate::{upgrade_legacy, ListingStore, LISTINGS_COLLECTION};

/// How to reach Firestore.
#[derive(Debug, Clone, Default)]
pub struct FirestoreConfig {
    /// `GOOGLE_CLOUD_PROJECT`.
    pub project_id: Option<String>,
    /// `GOOGLE_APPLICATION_CREDENTIALS_JSON`: base64-encoded service-account JSON.
    pub credentials_json_b64: Option<String>,
    /// `GOOGLE_APPLICATION_CREDENTIALS`: a path to the key file, or (a common
    /// misconfiguration on hosting dashboards) the base64 JSON itself.
    pub credentials: Option<String>,
}

impl FirestoreConfig {
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Self {
            project_id: var("GOOGLE_CLOUD_PROJECT").or_else(|| var("GCLOUD_PROJECT")),
            credentials_json_b64: var("GOOGLE_APPLICATION_CREDENTIALS_JSON"),
            credentials: var("GOOGLE_APPLICATION_CREDENTIALS"),
        }
    }
}

/// Decode base64 service-account JSON, returning the JSON text.
fn decode_b64_key(raw: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw.trim())
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?;
    Some(text)
}

fn project_from_key(json: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()?
        .get("project_id")?
        .as_str()
        .map(str::to_string)
}

/// Write key material to a private temp file (the client wants a path).
fn write_key_file(json: &str) -> anyhow::Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("sl70-sa-{}.json", std::process::id()));
    std::fs::write(&path, json).context("writing service account key")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(path)
}

pub struct FirestoreStore {
    db: FirestoreDb,
}

impl FirestoreStore {
    pub async fn connect(cfg: FirestoreConfig) -> anyhow::Result<Self> {
        let emulator = std::env::var("FIRESTORE_EMULATOR_HOST").is_ok();

        // Resolve key material: explicit base64 env, base64 mistakenly put in
        // GOOGLE_APPLICATION_CREDENTIALS, or a key file path.
        let key_json = cfg
            .credentials_json_b64
            .as_deref()
            .and_then(decode_b64_key)
            .or_else(|| cfg.credentials.as_deref().and_then(decode_b64_key));
        let key_path = match (&key_json, &cfg.credentials) {
            (Some(json), _) => Some(write_key_file(json)?),
            (None, Some(p)) if std::path::Path::new(p).is_file() => Some(PathBuf::from(p)),
            _ => None,
        };

        let project_id = cfg
            .project_id
            .clone()
            .or_else(|| key_json.as_deref().and_then(project_from_key))
            .or_else(|| {
                key_path
                    .as_ref()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|j| project_from_key(&j))
            });

        let db = match (project_id, key_path) {
            (Some(pid), Some(path)) if !emulator => {
                FirestoreDb::with_options_service_account_key_file(
                    FirestoreDbOptions::new(pid),
                    path,
                )
                .await
                .context("connecting to Firestore with service account key")?
            }
            (Some(pid), _) => FirestoreDb::new(pid)
                .await
                .context("connecting to Firestore")?,
            (None, _) => FirestoreDb::for_default_project_id()
                .await
                .context("connecting to Firestore (set GOOGLE_CLOUD_PROJECT)")?,
        };
        Ok(Self { db })
    }
}

/// On-the-wire document shape. Timestamps are stored as Firestore
/// `Timestamp` values (as the Python Admin SDK did).
#[derive(Debug, Serialize, Deserialize)]
struct Doc {
    #[serde(alias = "_firestore_id", default, skip_serializing)]
    id: Option<String>,
    source: String,
    source_url: String,
    #[serde(default)]
    source_id: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body_type: Option<String>,
    #[serde(default)]
    make: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    year: Option<i64>,
    #[serde(default)]
    price_lkr: Option<i64>,
    #[serde(default)]
    mileage_km: Option<i64>,
    #[serde(default)]
    fuel_type: Option<String>,
    #[serde(default)]
    transmission: Option<String>,
    #[serde(default)]
    condition: Option<String>,
    #[serde(default)]
    district: Option<String>,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    image_urls: Vec<String>,
    #[serde(default)]
    content_hash: String,
    #[serde(with = "firestore::serialize_as_timestamp")]
    scraped_at: FirestoreInstant,
    #[serde(with = "firestore::serialize_as_timestamp")]
    updated_at: FirestoreInstant,
    #[serde(default, with = "firestore::serialize_as_optional_timestamp")]
    last_seen_at: Option<FirestoreInstant>,
    #[serde(default, with = "firestore::serialize_as_optional_timestamp")]
    posted_at: Option<FirestoreInstant>,
    #[serde(default, with = "firestore::serialize_as_optional_timestamp")]
    expires_at: Option<FirestoreInstant>,
    #[serde(default, with = "firestore::serialize_as_optional_timestamp")]
    removed_at: Option<FirestoreInstant>,
    #[serde(default)]
    is_active: bool,
    #[serde(default)]
    status: Option<ListingStatus>,
}

impl Doc {
    fn into_listing(self, fallback_id: &str) -> Listing {
        let legacy_status = self.status.is_none();
        let l = Listing {
            id: self.id.unwrap_or_else(|| fallback_id.to_string()),
            source: self.source,
            source_url: self.source_url,
            source_id: self.source_id,
            title: self.title,
            body_type: self.body_type,
            make: self.make,
            model: self.model,
            year: self.year,
            price_lkr: self.price_lkr,
            mileage_km: self.mileage_km,
            fuel_type: self.fuel_type,
            transmission: self.transmission,
            condition: self.condition,
            district: self.district,
            location: self.location,
            description: self.description,
            image_urls: self.image_urls,
            content_hash: self.content_hash,
            scraped_at: to_chrono(self.scraped_at),
            updated_at: to_chrono(self.updated_at),
            last_seen_at: self.last_seen_at.map(to_chrono),
            posted_at: self.posted_at.map(to_chrono),
            expires_at: self.expires_at.map(to_chrono),
            removed_at: self.removed_at.map(to_chrono),
            is_active: self.is_active,
            status: self.status.unwrap_or(if self.is_active {
                ListingStatus::Active
            } else {
                ListingStatus::Removed
            }),
        };
        if legacy_status {
            l
        } else {
            upgrade_legacy(l)
        }
    }

    fn from_listing(l: &Listing) -> Self {
        Self {
            id: None,
            source: l.source.clone(),
            source_url: l.source_url.clone(),
            source_id: l.source_id.clone(),
            title: l.title.clone(),
            body_type: l.body_type.clone(),
            make: l.make.clone(),
            model: l.model.clone(),
            year: l.year,
            price_lkr: l.price_lkr,
            mileage_km: l.mileage_km,
            fuel_type: l.fuel_type.clone(),
            transmission: l.transmission.clone(),
            condition: l.condition.clone(),
            district: l.district.clone(),
            location: l.location.clone(),
            description: l.description.clone(),
            image_urls: l.image_urls.clone(),
            content_hash: l.content_hash.clone(),
            scraped_at: to_instant(l.scraped_at),
            updated_at: to_instant(l.updated_at),
            last_seen_at: l.last_seen_at.map(to_instant),
            posted_at: l.posted_at.map(to_instant),
            expires_at: l.expires_at.map(to_instant),
            removed_at: l.removed_at.map(to_instant),
            is_active: l.is_active,
            status: Some(l.status),
        }
    }
}

fn to_chrono(ts: FirestoreInstant) -> DateTime<Utc> {
    DateTime::from_timestamp(ts.as_second(), ts.subsec_nanosecond().max(0) as u32)
        .unwrap_or_default()
}

fn to_instant(dt: DateTime<Utc>) -> FirestoreInstant {
    // Firestore keeps microsecond precision.
    FirestoreInstant::new(dt.timestamp(), (dt.timestamp_subsec_micros() * 1000) as i32)
        .unwrap_or_default()
}

fn to_listings(docs: Vec<Doc>) -> Vec<Listing> {
    docs.into_iter()
        .map(|d| {
            let id = d.id.clone().unwrap_or_default();
            d.into_listing(&id)
        })
        .collect()
}

#[async_trait]
impl ListingStore for FirestoreStore {
    async fn get(&self, id: &str) -> anyhow::Result<Option<Listing>> {
        let doc: Option<Doc> = self
            .db
            .fluent()
            .select()
            .by_id_in(LISTINGS_COLLECTION)
            .obj()
            .one(id)
            .await?;
        Ok(doc.map(|d| d.into_listing(id)))
    }

    async fn put(&self, listing: &Listing) -> anyhow::Result<()> {
        let doc = Doc::from_listing(listing);
        let _: Doc = self
            .db
            .fluent()
            .update()
            .in_col(LISTINGS_COLLECTION)
            .document_id(&listing.id)
            .object(&doc)
            .execute()
            .await?;
        Ok(())
    }

    async fn delete(&self, id: &str) -> anyhow::Result<()> {
        self.db
            .fluent()
            .delete()
            .from(LISTINGS_COLLECTION)
            .document_id(id)
            .execute()
            .await?;
        Ok(())
    }

    async fn active(&self, body_type: Option<&str>) -> anyhow::Result<Vec<Listing>> {
        let body_type = body_type.map(str::to_string);
        let docs: Vec<Doc> = self
            .db
            .fluent()
            .select()
            .from(LISTINGS_COLLECTION)
            .filter(|q| {
                q.for_all([
                    q.field("is_active").eq(true),
                    body_type
                        .as_ref()
                        .and_then(|b| q.field("body_type").eq(b.as_str())),
                ])
            })
            .obj()
            .query()
            .await?;
        Ok(to_listings(docs))
    }

    async fn by_source(&self, source: &str) -> anyhow::Result<Vec<Listing>> {
        let docs: Vec<Doc> = self
            .db
            .fluent()
            .select()
            .from(LISTINGS_COLLECTION)
            .filter(|q| q.for_all([q.field("source").eq(source)]))
            .obj()
            .query()
            .await?;
        Ok(to_listings(docs))
    }

    async fn all(&self) -> anyhow::Result<Vec<Listing>> {
        let docs: Vec<Doc> = self
            .db
            .fluent()
            .select()
            .from(LISTINGS_COLLECTION)
            .obj()
            .query()
            .await?;
        Ok(to_listings(docs))
    }

    async fn ping(&self) -> anyhow::Result<()> {
        let _: Vec<Doc> = self
            .db
            .fluent()
            .select()
            .from(LISTINGS_COLLECTION)
            .limit(1)
            .obj()
            .query()
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_keys_only_when_json() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(r#"{"project_id":"p1"}"#);
        let json = decode_b64_key(&b64).unwrap();
        assert_eq!(project_from_key(&json).as_deref(), Some("p1"));
        assert!(decode_b64_key("./service-account.json").is_none());
    }

    #[test]
    fn legacy_inactive_docs_become_removed() {
        let now = Utc::now();
        let doc = Doc {
            id: Some("abc".into()),
            source: "ikman".into(),
            source_url: "https://ikman.lk/en/ad/x".into(),
            source_id: None,
            title: "t".into(),
            body_type: None,
            make: None,
            model: None,
            year: None,
            price_lkr: None,
            mileage_km: None,
            fuel_type: None,
            transmission: None,
            condition: None,
            district: None,
            location: None,
            description: None,
            image_urls: vec![],
            content_hash: String::new(),
            scraped_at: to_instant(now),
            updated_at: to_instant(now),
            last_seen_at: None,
            posted_at: None,
            expires_at: None,
            removed_at: None,
            is_active: false,
            status: None,
        };
        let l = doc.into_listing("abc");
        assert_eq!(l.status, ListingStatus::Removed);
        assert_eq!(l.id, "abc");
    }
}
