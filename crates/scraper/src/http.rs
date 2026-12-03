//! Polite HTTP fetching with retries, plus a fixture-backed fetcher for tests.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;

/// A fetched page. Non-2xx responses are returned (not errors) so sources can
/// interpret 404/410 as "ad removed".
#[derive(Debug, Clone)]
pub struct Page {
    pub status: u16,
    /// URL after following redirects.
    pub final_url: String,
    pub body: String,
}

impl Page {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn gone(&self) -> bool {
        matches!(self.status, 404 | 410)
    }

    /// Anti-bot / rate-limit interstitials. We never try to get around these:
    /// the run stops for that source and is retried on the next schedule.
    pub fn blocked(&self) -> bool {
        if matches!(self.status, 403 | 429 | 503) {
            return true;
        }
        let head: String = self
            .body
            .chars()
            .take(4000)
            .collect::<String>()
            .to_lowercase();
        head.contains("attention required! | cloudflare")
            || head.contains("<title>just a moment...</title>")
            || head.contains("cf-error-details")
            || head.contains("rate limit exceeded")
            || head.contains("temporary ban")
    }
}

#[async_trait]
pub trait Fetcher: Send + Sync {
    async fn get(&self, url: &str) -> anyhow::Result<Page>;
}

pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Real HTTP client that waits `min_interval` between requests and retries
/// transient failures with exponential backoff.
pub struct HttpFetcher {
    client: reqwest::Client,
    min_interval: Duration,
    last: Mutex<Option<Instant>>,
    retries: u32,
}

impl HttpFetcher {
    pub fn new(min_interval: Duration) -> anyhow::Result<Self> {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".parse()?,
        );
        headers.insert(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9".parse()?);
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .cookie_store(true)
            .gzip(true)
            .brotli(true)
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()?;
        Ok(Self {
            client,
            min_interval,
            last: Mutex::new(None),
            retries: 3,
        })
    }

    async fn throttle(&self) {
        let wait = {
            let mut last = self.last.lock().unwrap();
            let now = Instant::now();
            let wait = last
                .map(|t| (t + self.min_interval).saturating_duration_since(now))
                .unwrap_or_default();
            *last = Some(now + wait);
            wait
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn get(&self, url: &str) -> anyhow::Result<Page> {
        let mut attempt = 0;
        loop {
            self.throttle().await;
            let result = self.client.get(url).send().await;
            let retryable = match &result {
                Ok(r) => r.status().is_server_error() && r.status().as_u16() != 503,
                Err(e) => e.is_timeout() || e.is_connect() || e.is_request(),
            };
            if retryable && attempt < self.retries {
                attempt += 1;
                let backoff = Duration::from_secs(2u64.pow(attempt));
                tracing::debug!(url, attempt, ?backoff, "retrying");
                tokio::time::sleep(backoff).await;
                continue;
            }
            let resp = result?;
            let status = resp.status().as_u16();
            let final_url = resp.url().to_string();
            let body = resp.text().await.unwrap_or_default();
            return Ok(Page {
                status,
                final_url,
                body,
            });
        }
    }
}

/// Serves canned pages; unknown URLs yield a connection error.
#[derive(Default)]
pub struct FixtureFetcher {
    pages: HashMap<String, Page>,
    pub requested: Mutex<Vec<String>>,
}

impl FixtureFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn page(mut self, url: &str, status: u16, body: impl Into<String>) -> Self {
        self.pages.insert(
            url.to_string(),
            Page {
                status,
                final_url: url.to_string(),
                body: body.into(),
            },
        );
        self
    }

    pub fn redirect(mut self, url: &str, to: &str, body: impl Into<String>) -> Self {
        self.pages.insert(
            url.to_string(),
            Page {
                status: 200,
                final_url: to.to_string(),
                body: body.into(),
            },
        );
        self
    }

    pub fn requests(&self) -> Vec<String> {
        self.requested.lock().unwrap().clone()
    }
}

#[async_trait]
impl Fetcher for FixtureFetcher {
    async fn get(&self, url: &str) -> anyhow::Result<Page> {
        self.requested.lock().unwrap().push(url.to_string());
        self.pages
            .get(url)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no fixture for {url}"))
    }
}
