//! Package search over the indexes APT itself uses.

use std::{
    cmp::Ordering,
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::Duration,
};

use reqwest::{Client, StatusCode, header};
use tokio::io::AsyncWriteExt;

pub const SUITES: [&str; 3] = ["stable", "testing", "unstable"];
const COMPONENTS: [&str; 4] = ["main", "contrib", "non-free", "non-free-firmware"];
const ARCHIVE: &str = "https://deb.debian.org/debian";
const SECURITY: &str = "https://deb.debian.org/debian-security";
const POPCON: &str = "https://popcon.debian.org/by_inst.gz";

#[derive(Default, Clone)]
pub struct Package {
    pub name: Box<str>,
    pub version: Box<str>,
    pub summary: Box<str>,
    pub section: Box<str>,
    pub source: Box<str>,
    pub homepage: Box<str>,
    pub maintainer: Box<str>,
    pub depends: Box<str>,
    pub recommends: Box<str>,
    pub component: &'static str,
    pub security: bool,
    /// Bytes to download.
    pub size: u64,
    /// Kibibytes on disk.
    pub installed: u64,
    filename: Box<str>,
    summary_lower: Box<str>,
    installs: u32,
}

impl Package {
    pub fn file_url(&self) -> String {
        format!(
            "{}/{}",
            if self.security { SECURITY } else { ARCHIVE },
            self.filename
        )
    }

    fn score(&self, terms: &[String]) -> Option<f32> {
        let mut score = 0.0;
        for term in terms {
            score += if *self.name == **term {
                1000.0
            } else if self.name.starts_with(&**term) {
                300.0
            } else if let Some(at) = self.name.find(&**term) {
                if self.name.as_bytes()[at - 1].is_ascii_alphanumeric() {
                    110.0
                } else {
                    200.0
                }
            } else if let Some(at) = self.summary_lower.find(&**term) {
                let inside =
                    at > 0 && self.summary_lower.as_bytes()[at - 1].is_ascii_alphanumeric();
                if inside { 20.0 } else { 80.0 }
            } else {
                return None;
            };
        }
        // Most people look for programs, not for the parts they are built from.
        let part = self.name.starts_with("lib")
            || ["-dev", "-doc", "-data", "-common", "-dbg"]
                .iter()
                .any(|end| self.name.ends_with(end));
        if part
            && !terms
                .iter()
                .any(|term| term.starts_with("lib") || term.contains('-'))
        {
            score -= 120.0;
        }
        Some(score / terms.len() as f32 + 22.0 * (1.0 + self.installs as f32).ln())
    }
}

#[derive(Default)]
pub struct Suite {
    packages: Vec<Package>,
    by_name: HashMap<Box<str>, usize>,
}

impl Suite {
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    pub fn get(&self, name: &str) -> Option<&Package> {
        self.by_name.get(name).map(|&at| &self.packages[at])
    }

    /// One page of matches, best first, and how many there are in total.
    pub fn search(&self, query: &str, skip: usize, take: usize) -> (Vec<&Package>, usize) {
        let terms: Vec<String> = query
            .split_whitespace()
            .take(8)
            .map(str::to_lowercase)
            .collect();
        if terms.is_empty() {
            return (Vec::new(), 0);
        }
        let mut found: Vec<_> = self
            .packages
            .iter()
            .filter_map(|package| Some((package.score(&terms)?, package)))
            .collect();
        found.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        let total = found.len();
        (
            found
                .into_iter()
                .skip(skip)
                .take(take)
                .map(|(_, package)| package)
                .collect(),
            total,
        )
    }

    fn add(&mut self, package: Package) {
        match self.by_name.get(&package.name) {
            Some(&at) => {
                if compare_versions(&package.version, &self.packages[at].version).is_gt() {
                    self.packages[at] = package;
                }
            }
            None => {
                self.by_name
                    .insert(package.name.clone(), self.packages.len());
                self.packages.push(package);
            }
        }
    }

    fn read(
        &mut self,
        input: impl BufRead,
        component: &'static str,
        security: bool,
    ) -> std::io::Result<()> {
        let mut package = Package::default();
        for line in input.lines() {
            let line = line?;
            if line.is_empty() {
                let mut done = std::mem::take(&mut package);
                if !done.name.is_empty() {
                    if done.source.is_empty() {
                        done.source = done.name.clone();
                    }
                    (done.component, done.security) = (component, security);
                    done.summary_lower = done.summary.to_lowercase().into();
                    self.add(done);
                }
                continue;
            }
            let Some((field, value)) = line.split_once(": ") else {
                continue;
            };
            match field {
                "Package" => package.name = value.into(),
                "Version" => package.version = value.into(),
                "Description" => package.summary = value.into(),
                "Section" => package.section = value.rsplit('/').next().unwrap_or(value).into(),
                "Source" => package.source = value.split(' ').next().unwrap_or(value).into(),
                "Homepage" => package.homepage = value.into(),
                "Maintainer" => package.maintainer = value.into(),
                "Depends" => package.depends = value.into(),
                "Recommends" => package.recommends = value.into(),
                "Filename" => package.filename = value.into(),
                "Size" => package.size = value.parse().unwrap_or(0),
                "Installed-Size" => package.installed = value.parse().unwrap_or(0),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Debian's version order (deb-version(7)).
fn compare_versions(a: &str, b: &str) -> Ordering {
    fn split(version: &str) -> (u64, &str, &str) {
        let (epoch, rest) = version.split_once(':').unwrap_or(("0", version));
        let (upstream, revision) = rest.rsplit_once('-').unwrap_or((rest, "0"));
        (epoch.parse().unwrap_or(0), upstream, revision)
    }
    fn weight(byte: Option<&u8>) -> i32 {
        match byte {
            Some(b'~') => -1,
            None => 0,
            Some(byte) if byte.is_ascii_digit() => 0,
            Some(byte) if byte.is_ascii_alphabetic() => i32::from(*byte),
            Some(byte) => i32::from(*byte) + 256,
        }
    }
    fn part(a: &str, b: &str) -> Ordering {
        let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
        while !a.is_empty() || !b.is_empty() {
            while a.first().is_some_and(|c| !c.is_ascii_digit())
                || b.first().is_some_and(|c| !c.is_ascii_digit())
            {
                let order = weight(a.first()).cmp(&weight(b.first()));
                if order.is_ne() {
                    return order;
                }
                (a, b) = (
                    a.get(1..).unwrap_or_default(),
                    b.get(1..).unwrap_or_default(),
                );
            }
            let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (left, right) = (a.split_at(digits(a)), b.split_at(digits(b)));
            let number = |s: &[u8]| {
                s.iter()
                    .skip_while(|c| **c == b'0')
                    .copied()
                    .collect::<Vec<_>>()
            };
            let (x, y) = (number(left.0), number(right.0));
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
            if order.is_ne() {
                return order;
            }
            (a, b) = (left.1, right.1);
        }
        Ordering::Equal
    }
    let (a, b) = (split(a), split(b));
    a.0.cmp(&b.0)
        .then_with(|| part(a.1, b.1))
        .then_with(|| part(a.2, b.2))
}

struct Source {
    file: String,
    url: String,
    component: &'static str,
    security: bool,
}

fn sources(suite: &str) -> Vec<Source> {
    let source = |component, security| Source {
        file: format!(
            "{}_{component}.xz",
            if security { "security" } else { suite }
        ),
        url: if security {
            format!("{SECURITY}/dists/stable-security/{component}/binary-amd64/Packages.xz")
        } else {
            format!("{ARCHIVE}/dists/{suite}/{component}/binary-amd64/Packages.xz")
        },
        component,
        security,
    };
    let mut all: Vec<_> = COMPONENTS.map(|component| source(component, false)).into();
    if suite == "stable" {
        all.extend(COMPONENTS.map(|component| source(component, true)));
    }
    all
}

#[derive(Default)]
pub struct Packages {
    suites: [RwLock<Option<Arc<Suite>>>; 3],
}

impl Packages {
    /// Nothing until the index has been loaded.
    pub fn suite(&self, name: &str) -> Option<Arc<Suite>> {
        let at = SUITES.iter().position(|suite| *suite == name)?;
        self.suites[at]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Loads what is on disk, then keeps it current.
    pub async fn keep_current(self: Arc<Self>, client: Client, folder: PathBuf) {
        if let Err(error) = tokio::fs::create_dir_all(&folder).await {
            eprintln!("packages: {}: {error}", folder.display());
            return;
        }
        for (at, suite) in SUITES.iter().enumerate() {
            if sources(suite)
                .iter()
                .all(|source| folder.join(&source.file).exists())
            {
                self.load(at, &folder).await;
            }
        }
        loop {
            let popcon = download(&client, POPCON, &folder.join("popcon.gz")).await;
            if let Err(error) = popcon {
                eprintln!("packages: popcon: {error}");
            }
            for (at, suite) in SUITES.iter().enumerate() {
                let mut changed = false;
                for source in sources(suite) {
                    match download(&client, &source.url, &folder.join(&source.file)).await {
                        Ok(new) => changed |= new,
                        Err(error) => eprintln!("packages: {}: {error}", source.file),
                    }
                }
                if changed || self.suite(suite).is_none() {
                    self.load(at, &folder).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
        }
    }

    async fn load(&self, at: usize, folder: &Path) {
        let folder = folder.to_owned();
        let suite = tokio::task::spawn_blocking(move || load(SUITES[at], &folder)).await;
        match suite {
            Ok(Ok(suite)) => {
                eprintln!("packages: {} has {}", SUITES[at], suite.len());
                *self.suites[at].write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(suite));
            }
            Ok(Err(error)) => eprintln!("packages: {}: {error}", SUITES[at]),
            Err(error) => eprintln!("packages: {}: {error}", SUITES[at]),
        }
    }
}

fn load(name: &str, folder: &Path) -> std::io::Result<Suite> {
    let mut suite = Suite::default();
    for source in sources(name) {
        let path = folder.join(&source.file);
        let file = match File::open(&path) {
            Ok(file) => file,
            // Security updates and the smaller components are extras; `main` is not.
            Err(error) if source.component == "main" && !source.security => return Err(error),
            Err(_) => continue,
        };
        let input = BufReader::new(liblzma::read::XzDecoder::new(file));
        if let Err(error) = suite.read(input, source.component, source.security) {
            // Download a broken file again instead of keeping it.
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
    }
    if let Ok(file) = File::open(folder.join("popcon.gz")) {
        let mut input = BufReader::new(flate2::read::GzDecoder::new(file));
        let mut line = Vec::new();
        // Lines are "rank name installs ..."; some names are not UTF-8.
        while input.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
            let text = String::from_utf8_lossy(&line);
            let mut words = text.split_whitespace().skip(1);
            if let (Some(name), Some(installs)) = (words.next(), words.next())
                && let Some(&at) = suite.by_name.get(name)
            {
                suite.packages[at].installs = installs.parse().unwrap_or(0);
            }
            line.clear();
        }
    }
    Ok(suite)
}

/// Downloads a file when it changed. Says whether it did.
async fn download(
    client: &Client,
    url: &str,
    path: &Path,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let stamp = path.with_added_extension("modified");
    let mut request = client.get(url);
    if path.exists()
        && let Ok(modified) = tokio::fs::read_to_string(&stamp).await
    {
        request = request.header(header::IF_MODIFIED_SINCE, modified.trim());
    }
    let mut response = request.send().await?.error_for_status()?;
    if response.status() == StatusCode::NOT_MODIFIED {
        return Ok(false);
    }
    let modified = response.headers().get(header::LAST_MODIFIED).cloned();
    let part = path.with_added_extension("part");
    let mut file = tokio::fs::File::create(&part).await?;
    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&part, path).await?;
    if let Some(modified) = modified {
        tokio::fs::write(&stamp, modified.as_bytes()).await?;
    }
    Ok(true)
}

/// Splits "a (>= 1) | b, c" into groups of alternatives: name and the rest.
pub fn relations(field: &str) -> Vec<Vec<(&str, &str)>> {
    field
        .split(", ")
        .filter(|group| !group.is_empty())
        .map(|group| {
            group
                .split(" | ")
                .map(|item| {
                    let end = item.find([' ', ':']).unwrap_or(item.len());
                    item.split_at(end)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_versions_like_dpkg() {
        for (low, high) in [
            ("1.0~rc1", "1.0"),
            ("1.9", "1.10"),
            ("2.0", "1:1.0"),
            ("1.0-1", "1.0-1+deb13u1"),
            ("1.0-1+deb13u2", "1.0-1+deb13u10"),
            ("1.0a", "1.0+"),
        ] {
            assert_eq!(
                compare_versions(low, high),
                Ordering::Less,
                "{low} < {high}"
            );
            assert_eq!(
                compare_versions(high, low),
                Ordering::Greater,
                "{high} > {low}"
            );
        }
        assert_eq!(compare_versions("1.01-0", "1.1"), Ordering::Equal);
    }

    #[test]
    fn reads_searches_and_prefers_newer_versions() {
        let mut suite = Suite::default();
        let main = "Package: gimp\nVersion: 3.0-1\nDescription: Image editor\n\n\
                    Package: gimp-data\nVersion: 3.0-1\nSource: gimp (3.0)\nDescription: Data files\n\n";
        suite.read(main.as_bytes(), "main", false).unwrap();
        suite
            .read(
                "Package: gimp\nVersion: 3.0-1+deb13u1\n\n".as_bytes(),
                "main",
                true,
            )
            .unwrap();
        assert_eq!(&*suite.get("gimp").unwrap().version, "3.0-1+deb13u1");
        assert_eq!(&*suite.get("gimp-data").unwrap().source, "gimp");
        let (found, total) = suite.search("GIMP", 0, 1);
        assert_eq!((&*found[0].name, total), ("gimp", 2));
        assert_eq!(suite.search("  ", 0, 9).1, 0);
    }

    #[test]
    fn splits_relations() {
        let groups = relations("libc6 (>= 2.38), python3:any, a | b (= 1)");
        assert_eq!(groups[0], [("libc6", " (>= 2.38)")]);
        assert_eq!(groups[1], [("python3", ":any")]);
        assert_eq!(groups[2], [("a", ""), ("b", " (= 1)")]);
    }
}
