//! The current installer images, news and security advisories.

use std::{
    sync::{Arc, RwLock},
    time::Duration,
};

use reqwest::{Client, header};
use url::Url;

use crate::{content, upstream::SITE};

const IMAGES: &str = "https://cdimage.debian.org/debian-cd/current";
const ARCHITECTURES: [(&str, &str); 6] = [
    ("amd64", "64-bit PC (Intel, AMD)"),
    ("arm64", "64-bit ARM"),
    ("armhf", "32-bit ARM"),
    ("riscv64", "64-bit RISC-V"),
    ("ppc64el", "POWER"),
    ("s390x", "IBM Z"),
];

#[derive(Clone)]
pub struct Image {
    pub architecture: &'static str,
    pub computer: &'static str,
    pub file: String,
    pub sha256: String,
    pub size: Option<u64>,
}

impl Image {
    pub fn folder(&self) -> String {
        format!("{IMAGES}/{}/iso-cd/", self.architecture)
    }

    pub fn url(&self) -> String {
        self.folder() + &self.file
    }

    /// "13.8" for debian-13.8.0-amd64-netinst.iso.
    pub fn version(&self) -> &str {
        let version = self.file.split('-').nth(1).unwrap_or_default();
        version.strip_suffix(".0").unwrap_or(version)
    }
}

#[derive(Clone)]
pub struct Item {
    pub title: String,
    pub href: String,
    pub date: String,
}

#[derive(Clone, Default)]
pub struct Current {
    /// The PC image comes first. Empty while unknown.
    pub images: Vec<Image>,
    pub codename: String,
    pub news: Vec<Item>,
    pub advisories: Vec<Item>,
}

#[derive(Default)]
pub struct Release(RwLock<Arc<Current>>);

impl Release {
    pub fn current(&self) -> Arc<Current> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub async fn keep_current(self: Arc<Self>, client: Client) {
        loop {
            let (images, codename, news, advisories) = tokio::join!(
                images(&client),
                codename(&client),
                feed(&client, "/News/news"),
                feed(&client, "/security/dsa"),
            );
            // Keep the last known part when a new one could not be read.
            let mut current = (*self.current()).clone();
            if images
                .first()
                .is_some_and(|image| image.architecture == "amd64")
            {
                current.images = images;
            }
            current.codename = codename.unwrap_or(current.codename);
            current.news = news.unwrap_or(current.news);
            current.advisories = advisories.unwrap_or(current.advisories);
            let complete = !(current.images.is_empty()
                || current.news.is_empty()
                || current.advisories.is_empty());
            *self.0.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(current);
            tokio::time::sleep(Duration::from_secs(if complete { 30 * 60 } else { 60 })).await;
        }
    }
}

async fn read(client: &Client, url: &str) -> Option<String> {
    let answer = async {
        client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await
    };
    answer
        .await
        .inspect_err(|error| eprintln!("{url}: {error}"))
        .ok()
}

async fn images(client: &Client) -> Vec<Image> {
    let tasks: Vec<_> = ARCHITECTURES
        .into_iter()
        .map(|(architecture, computer)| {
            let client = client.clone();
            tokio::spawn(async move { image(&client, architecture, computer).await })
        })
        .collect();
    let mut found = Vec::new();
    for task in tasks {
        found.extend(task.await.ok().flatten());
    }
    found
}

async fn image(
    client: &Client,
    architecture: &'static str,
    computer: &'static str,
) -> Option<Image> {
    let sums = read(
        client,
        &format!("{IMAGES}/{architecture}/iso-cd/SHA256SUMS"),
    )
    .await?;
    let (sha256, file) = netinst(&sums)?;
    let mut image = Image {
        architecture,
        computer,
        file,
        sha256,
        size: None,
    };
    let answer = client.head(image.url()).send().await.ok()?;
    image.size = answer
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse().ok());
    Some(image)
}

/// Checksum and name of the plain network installer, not of the variants for Macs or schools.
fn netinst(sums: &str) -> Option<(String, String)> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once("  ")?;
        let plain = file
            .strip_prefix("debian-")?
            .starts_with(|c: char| c.is_ascii_digit());
        (plain && file.ends_with("-netinst.iso")).then(|| (sum.to_owned(), file.to_owned()))
    })
}

async fn codename(client: &Client) -> Option<String> {
    let release = read(client, "https://deb.debian.org/debian/dists/stable/Release").await?;
    Some(
        release
            .lines()
            .find_map(|line| line.strip_prefix("Codename: "))?
            .to_owned(),
    )
}

async fn feed(client: &Client, path: &str) -> Option<Vec<Item>> {
    let items = items(&read(client, &format!("{SITE}{path}")).await?);
    (!items.is_empty()).then_some(items)
}

fn items(feed: &str) -> Vec<Item> {
    let base = Url::parse(SITE).expect("valid address");
    let tag = |item: &str, name: &str| {
        let (_, rest) = item.split_once(&format!("<{name}>"))?;
        Some(content::plain(rest.split_once(&format!("</{name}>"))?.0))
    };
    feed.split("<item ")
        .skip(1)
        .filter_map(|item| {
            Some(Item {
                // Nearly every advisory ends like this.
                title: tag(item, "title")?
                    .trim_end_matches(" - security update")
                    .to_owned(),
                href: content::rewrite(&base, &tag(item, "link")?)?,
                date: tag(item, "dc:date")?.get(..10)?.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_plain_installer() {
        let sums = "aa  debian-edu-13.8.0-amd64-netinst.iso\nbb  debian-13.8.0-amd64-netinst.iso\n";
        assert_eq!(
            netinst(sums),
            Some(("bb".into(), "debian-13.8.0-amd64-netinst.iso".into()))
        );
    }

    #[test]
    fn reads_a_feed() {
        let feed = "<channel><title>Debian News</title></channel><item rdf:about=\"x\">
            <title>A &amp; B</title><link>https://www.debian.org/News/2026/1</link>
            <dc:date>2026-11-21</dc:date></item>";
        let items = items(feed);
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].title.as_str(), items[0].href.as_str()),
            ("A & B", "/News/2026/1")
        );
    }
}
