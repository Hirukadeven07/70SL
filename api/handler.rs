//! Vercel Function entry point for the 70SL API.
//!
//! Built by Vercel's Rust runtime (`@vercel/rust`) as the `handler` binary of
//! `crates/vercel`. It serves the same axum router as the `sl70-api` server;
//! `vercel.json` routes every path to this one function.

use std::sync::Arc;

use sl70_api::{router, AppState, Config};
use sl70_store::{FirestoreConfig, FirestoreStore};
use sl70_vercel::with_restored_path;
use tower::ServiceBuilder;
use vercel_runtime::axum::VercelLayer;
use vercel_runtime::Error;

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .with_target(false)
        .with_ansi(false)
        .init();

    let store = FirestoreStore::connect(FirestoreConfig::from_env()).await?;
    let config = Config::from_env();
    let app = with_restored_path(router(AppState::new(Arc::new(store), config)));

    let service = ServiceBuilder::new().layer(VercelLayer::new()).service(app);
    vercel_runtime::run(service).await
}
