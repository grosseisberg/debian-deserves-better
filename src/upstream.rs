//! Reads pages from Debian's servers and keeps them in memory.
//!
//! A page older than `FRESH` is still served at once while a new copy is fetched in the
//! background, so visitors rarely wait and Debian's servers see few requests.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use moka::future::Cache;
use reqwest::{Client, StatusCode, header, redirect::Policy};
use tokio::sync::Semaphore;
use url::Url;

use crate::content::{self, Document};

pub const SITE: &str = "https://www.debian.org";
const FRESH: Duration = Duration::from_secs(10 * 60);
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_CACHE: u64 = 128 * 1024 * 1024;

pub enum Page {
    Document(Document),
    Image {
        kind: String,
        bytes: axum::body::Bytes,
    },
    /// Another address, already rewritten for this site.
    Redirect(String),
    /// Something this site does not show itself, such as a PDF or a feed.
    Original,
    Missing,
}

impl Page {
    fn weight(&self) -> u32 {
        let size = match self {
            Page::Document(document) => document.html.len(),
            Page::Image { bytes, .. } => bytes.len(),
            _ => 0,
        };
        (size + 512).try_into().unwrap_or(u32::MAX)
    }
}

pub struct Entry {
    pub page: Page,
    fetched: Instant,
    refreshing: AtomicBool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    url: Url,
    language: &'static str,
}

pub struct Upstream {
    client: Client,
    pages: Cache<Key, Arc<Entry>>,
    slots: Semaphore,
}

pub fn client(redirects: Policy) -> reqwest::Result<Client> {
    Client::builder()
        .user_agent("debian-frontend/0.1")
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .https_only(true)
        .redirect(redirects)
        .build()
}

impl Upstream {
    pub fn new() -> reqwest::Result<Self> {
        Ok(Self {
            client: client(Policy::none())?,
            pages: Cache::builder()
                .weigher(|_, entry: &Arc<Entry>| entry.page.weight())
                .max_capacity(MAX_CACHE)
                .time_to_live(KEEP)
                .build(),
            slots: Semaphore::new(12),
        })
    }

    pub async fn page(
        self: &Arc<Self>,
        url: Url,
        language: &'static str,
    ) -> Result<Arc<Entry>, String> {
        let key = Key { url, language };
        if let Some(entry) = self.pages.get(&key).await {
            if entry.fetched.elapsed() > FRESH && !entry.refreshing.swap(true, Ordering::Relaxed) {
                let (this, old) = (self.clone(), entry.clone());
                tokio::spawn(async move {
                    match this.fetch(&key).await {
                        Ok(new) => this.pages.insert(key, new).await,
                        Err(error) => {
                            eprintln!("refresh {}: {error}", key.url);
                            old.refreshing.store(false, Ordering::Relaxed);
                        }
                    }
                });
            }
            return Ok(entry);
        }
        self.pages
            .try_get_with(key.clone(), self.fetch(&key))
            .await
            .map_err(|error| error.to_string())
    }

    async fn fetch(&self, key: &Key) -> Result<Arc<Entry>, String> {
        let page = tokio::time::timeout(Duration::from_secs(25), self.read(key))
            .await
            .map_err(|_| "timed out".to_owned())??;
        Ok(Arc::new(Entry {
            page,
            fetched: Instant::now(),
            refreshing: AtomicBool::new(false),
        }))
    }

    async fn read(&self, key: &Key) -> Result<Page, String> {
        let _slot = self.slots.acquire().await.map_err(|e| e.to_string())?;
        let mut response = self
            .client
            .get(key.url.clone())
            .header(
                header::ACCEPT_LANGUAGE,
                format!("{}, en;q=0.5", key.language),
            )
            .send()
            .await
            .map_err(|e| e.to_string())?;

        let status = response.status();
        let text = |name| {
            let value = response.headers().get(name)?;
            Some(value.to_str().ok()?.to_owned())
        };
        if status.is_redirection() {
            let target = text(header::LOCATION)
                .and_then(|location| content::rewrite(&key.url, &location))
                .ok_or("redirect without a usable address")?;
            return Ok(Page::Redirect(target));
        }
        if matches!(
            status,
            StatusCode::NOT_FOUND | StatusCode::GONE | StatusCode::FORBIDDEN
        ) {
            return Ok(Page::Missing);
        }
        if !status.is_success() {
            return Err(format!("answered {status}"));
        }

        let kind = text(header::CONTENT_TYPE).unwrap_or_default();
        let is_html = kind.starts_with("text/html");
        if !is_html && !kind.starts_with("image/") {
            return Ok(Page::Original);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if body.len() + chunk.len() > MAX_BODY {
                return Ok(Page::Original);
            }
            body.extend_from_slice(&chunk);
        }
        if !is_html {
            return Ok(Page::Image {
                kind,
                bytes: body.into(),
            });
        }
        let url = key.url.clone();
        tokio::task::spawn_blocking(move || {
            Page::Document(content::parse(&String::from_utf8_lossy(&body), &url))
        })
        .await
        .map_err(|e| e.to_string())
    }
}
