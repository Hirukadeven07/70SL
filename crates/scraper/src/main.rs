//! `sl70-scraper` — Cloud Run Job / CLI entrypoint.
//!
//! ```text
//! sl70-scraper scrape [--source ikman|riyasewana|sarathiads] [--dry-run]
//! sl70-scraper cleanup [--dry-run] [--hard]
//! sl70-scraper seed [--wipe]
//! ```
//! For backwards compatibility with existing Cloud Run Job definitions,
//! `sl70-scraper --source ikman` (no subcommand) runs `scrape`.

use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use sl70_scraper::http::HttpFetcher;
use sl70_scraper::maintenance;
use sl70_scraper::pipeline::{run_source, RunOptions};
use sl70_scraper::sources::all_sources;
use sl70_store::{FirestoreConfig, FirestoreStore, ListingStore, MemoryStore};

#[derive(Parser)]
#[command(
    name = "sl70-scraper",
    about = "Scrape Sri Lankan 4x4 / SUV / double-cab listings"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Shorthand for `scrape --source <SOURCE>`.
    #[arg(long, global = true)]
    source: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Scrape one or all sources and update listing lifecycles.
    Scrape {
        /// Log what would change without writing to the database.
        #[arg(long)]
        dry_run: bool,
        /// Use an in-memory store instead of Firestore (implies nothing is saved).
        #[arg(long)]
        memory: bool,
        /// Seconds between requests to the same site.
        #[arg(long, env = "SCRAPER_DELAY_SECS", default_value_t = 3.0)]
        delay: f64,
        /// Max search result pages per query.
        #[arg(long, env = "SCRAPER_MAX_PAGES", default_value_t = 20)]
        max_pages: u32,
        /// Max detail pages for discovered ads per run.
        #[arg(long, env = "SCRAPER_MAX_DETAILS", default_value_t = 400)]
        max_details: usize,
        /// Max unseen ads re-checked per run.
        #[arg(long, env = "SCRAPER_VERIFY_BUDGET", default_value_t = 300)]
        verify_budget: usize,
        /// Days without confirmation after which an ad is marked expired.
        #[arg(long, env = "SCRAPER_STALE_DAYS", default_value_t = 14)]
        stale_days: i64,
    },
    /// Deactivate (or delete) stored listings that are parts, rentals, wanted ads, etc.
    Cleanup {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        hard: bool,
    },
    /// Insert (or with --wipe remove) sample listings for local development.
    Seed {
        #[arg(long)]
        wipe: bool,
    },
}

async fn firestore() -> anyhow::Result<FirestoreStore> {
    FirestoreStore::connect(FirestoreConfig::from_env()).await
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sl70_scraper=info".into()),
        )
        .with_target(false)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();

    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) => {
            tracing::error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let command = cli.command.unwrap_or(Command::Scrape {
        dry_run: false,
        memory: false,
        delay: std::env::var("SCRAPER_DELAY_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3.0),
        max_pages: std::env::var("SCRAPER_MAX_PAGES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20),
        max_details: std::env::var("SCRAPER_MAX_DETAILS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(400),
        verify_budget: std::env::var("SCRAPER_VERIFY_BUDGET")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300),
        stale_days: std::env::var("SCRAPER_STALE_DAYS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(14),
    });

    match command {
        Command::Scrape {
            dry_run,
            memory,
            delay,
            max_pages,
            max_details,
            verify_budget,
            stale_days,
        } => {
            if let Some(name) = &cli.source {
                if !all_sources(1).iter().any(|s| s.name() == name) {
                    anyhow::bail!(
                        "unknown source {name:?} (expected ikman, riyasewana or sarathiads)"
                    );
                }
            }
            let store: Box<dyn ListingStore> = if memory {
                Box::new(MemoryStore::new())
            } else {
                Box::new(firestore().await?)
            };
            let opts = RunOptions {
                max_details,
                verify_budget,
                stale_after: chrono::Duration::days(stale_days),
                dry_run,
                ..Default::default()
            };
            let sources = all_sources(max_pages);
            if let Some(name) = &cli.source {
                if !sources.iter().any(|s| s.name() == name) {
                    anyhow::bail!(
                        "unknown source {name:?} (expected ikman, riyasewana or sarathiads)"
                    );
                }
            }
            let mut failed = false;
            for source in sources
                .iter()
                .filter(|s| cli.source.as_deref().is_none_or(|n| n == s.name()))
            {
                // A fresh client per source keeps cookies and pacing separate.
                let fetcher = HttpFetcher::new(Duration::from_secs_f64(delay.max(0.0)))?;
                match run_source(
                    store.as_ref(),
                    source.as_ref(),
                    &fetcher,
                    &opts,
                    chrono::Utc::now(),
                )
                .await
                {
                    Ok(report) => {
                        tracing::info!(?report, "source finished");
                        if report.aborted || (report.discovered == 0 && !report.blocked) {
                            failed = true;
                        }
                    }
                    Err(e) => {
                        tracing::error!(source = source.name(), "{e:#}");
                        failed = true;
                    }
                }
            }
            if memory {
                // Print what was collected so a local run can be inspected.
                let mut all = store.all().await?;
                all.sort_by_key(|l| std::cmp::Reverse(l.freshness()));
                for l in all {
                    println!(
                        "{:<8} {:<10} {:<12} {:>12} {:<10} {}",
                        format!("{:?}", l.status).to_lowercase(),
                        l.body_type.as_deref().unwrap_or("-"),
                        l.district.as_deref().unwrap_or("-"),
                        l.price_lkr
                            .map(|p| p.to_string())
                            .unwrap_or_else(|| "-".into()),
                        l.posted_at
                            .map(|p| p.format("%Y-%m-%d").to_string())
                            .unwrap_or_else(|| "-".into()),
                        l.title
                    );
                }
            }
            Ok(if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Command::Cleanup { dry_run, hard } => {
            let store = firestore().await?;
            let r = maintenance::cleanup(&store, dry_run, hard).await?;
            tracing::info!(
                scanned = r.scanned,
                junk = r.junk,
                dry_run,
                hard,
                "cleanup finished"
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Seed { wipe } => {
            let store = firestore().await?;
            let n = maintenance::seed(&store, wipe).await?;
            tracing::info!(count = n, wipe, "seed finished");
            Ok(ExitCode::SUCCESS)
        }
    }
}
