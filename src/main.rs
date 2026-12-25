//! A modern frontend for Debian. Content, packages and downloads come live from Debian.

mod content;
mod packages;
mod release;
mod upstream;
mod views;

use std::{env, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Router,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use maud::Markup;
use packages::{Packages, SUITES};
use release::Release;
use reqwest::redirect::Policy;
use serde::Deserialize;
use tower_http::compression::CompressionLayer;
use upstream::{Page, SITE, Upstream};
use url::Url;

const PER_PAGE: usize = 30;
const POLICY: &str = "default-src 'none'; img-src 'self'; style-src 'self'; script-src 'self'; \
    font-src 'self'; connect-src 'self'; form-action 'self' https:; base-uri 'none'; frame-ancestors 'none'";

/// Languages of www.debian.org.
const LANGUAGES: [&str; 40] = [
    "en", "ar", "bg", "ca", "cs", "da", "de", "el", "eo", "es", "fa", "fi", "fr", "gl", "he", "hr",
    "hu", "hy", "id", "it", "ja", "ko", "lt", "nb", "nl", "pl", "pt", "pt-br", "ro", "ru", "sk",
    "sl", "sv", "ta", "tr", "uk", "vi", "zh-cn", "zh-hk", "zh-tw",
];

struct App {
    upstream: Arc<Upstream>,
    packages: Arc<Packages>,
    release: Arc<Release>,
    descriptions: moka::future::Cache<String, Option<Arc<str>>>,
    client: reqwest::Client,
}

type Shared = State<Arc<App>>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = upstream::client(Policy::limited(5))?;
    let app = Arc::new(App {
        upstream: Arc::new(Upstream::new()?),
        packages: Arc::default(),
        release: Arc::default(),
        descriptions: moka::future::Cache::builder()
            .max_capacity(5000)
            .time_to_live(Duration::from_secs(24 * 60 * 60))
            .build(),
        client: client.clone(),
    });
    tokio::spawn(app.release.clone().keep_current(client.clone()));
    tokio::spawn(app.packages.clone().keep_current(client, cache_folder()));

    let router = Router::new()
        .route("/", get(home))
        .route("/download", get(download))
        .route("/packages", get(search))
        .route("/packages/{suite}/{name}", get(package))
        .route("/_static/{file}", get(asset))
        .fallback(get(site))
        .with_state(app)
        .layer(middleware::from_fn(headers))
        .layer(CompressionLayer::new());

    let address = env::var("ADDRESS").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

fn cache_folder() -> PathBuf {
    let base = env::var_os("CACHE_DIR").map(PathBuf::from).or_else(|| {
        env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cache")))
            .map(|cache| cache.join("debian-deserves-better"))
    });
    base.unwrap_or_else(|| PathBuf::from("cache"))
}

async fn headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn html(markup: Markup) -> Response {
    Html(markup.into_string()).into_response()
}

async fn home(State(app): Shared) -> Response {
    let packages = app.packages.suite("stable").map(|suite| suite.len());
    html(views::home(&app.release.current(), packages))
}

async fn download(State(app): Shared, headers: HeaderMap) -> Response {
    let current = app.release.current();
    if current.images.is_empty() {
        // Debian's own download page still helps.
        return show(&app, "/download", language(&headers)).await;
    }
    html(views::download(&current))
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
    #[serde(default)]
    suite: String,
    #[serde(default)]
    page: usize,
    /// Only the results, for searching while typing.
    #[serde(default)]
    part: bool,
}

async fn search(State(app): Shared, Query(search): Query<Search>) -> Response {
    let query: String = search.q.trim().chars().take(100).collect();
    let suite = SUITES
        .into_iter()
        .find(|suite| *suite == search.suite)
        .unwrap_or(SUITES[0]);
    let page = search.page.clamp(1, 1000);
    let index = app.packages.suite(suite);
    let found = index
        .as_ref()
        .map(|index| index.search(&query, (page - 1) * PER_PAGE, PER_PAGE));
    let results = views::results(&query, suite, page, PER_PAGE, found);
    html(if search.part {
        results
    } else {
        views::search(&query, suite, results)
    })
}

async fn package(State(app): Shared, Path((suite, name)): Path<(String, String)>) -> Response {
    let Some(suite) = SUITES.into_iter().find(|known| *known == suite) else {
        return missing();
    };
    let Some(index) = app.packages.suite(suite) else {
        let page = views::message(
            "One moment",
            "The package list is still loading. Try again shortly.",
            None,
        );
        return (StatusCode::SERVICE_UNAVAILABLE, html(page)).into_response();
    };
    let Some(package) = index.get(&name) else {
        return missing();
    };
    let versions: Vec<_> = SUITES
        .into_iter()
        .filter_map(|suite| {
            Some((
                suite,
                app.packages.suite(suite)?.get(&name)?.version.to_string(),
            ))
        })
        .collect();
    let description = description(&app, suite, &name).await;
    html(views::package(
        package,
        suite,
        &index,
        &versions,
        description.as_deref(),
    ))
}

/// The index holds only one line about a package; packages.debian.org has the rest.
async fn description(app: &Arc<App>, suite: &str, name: &str) -> Option<Arc<str>> {
    let mut url = Url::parse("https://packages.debian.org/").ok()?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend([suite, name]);
    let app = app.clone();
    // The task goes on after the timeout, so the next visitor gets the description.
    let task = tokio::spawn(async move {
        let read = async {
            let answer = app.client.get(url.clone()).send().await.ok()?;
            let body = answer.error_for_status().ok()?.text().await.ok()?;
            Some(content::package_description(&body, &url).map(Arc::from))
        };
        app.descriptions
            .optionally_get_with(url.to_string(), read)
            .await
            .flatten()
    });
    tokio::time::timeout(Duration::from_millis(2500), task)
        .await
        .ok()?
        .ok()?
}

async fn asset(Path(file): Path<String>) -> Response {
    let Some((kind, bytes)) = views::asset(&file) else {
        return missing();
    };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
    ];
    (headers, bytes).into_response()
}

/// Every other address is a page of www.debian.org.
async fn site(State(app): Shared, uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    // "about.tr.html" is a choice of language: remember it for the next pages.
    let chosen = path
        .strip_suffix(".html")
        .and_then(|path| path.rsplit_once('.'))
        .and_then(|(_, code)| known_language(code));
    let mut response = show(&app, path, chosen.unwrap_or_else(|| language(&headers))).await;
    if let Some(chosen) = chosen
        && let Ok(cookie) =
            format!("language={chosen}; Path=/; Max-Age=31536000; SameSite=Lax").parse()
    {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

async fn show(app: &App, path: &str, language: &'static str) -> Response {
    let mut url = Url::parse(SITE).expect("valid address");
    url.set_path(path);
    let entry = match app.upstream.page(url.clone(), language).await {
        Ok(entry) => entry,
        Err(error) => {
            eprintln!("{url}: {error}");
            let page = views::message(
                "Debian did not answer",
                "Try again in a moment.",
                Some(url.as_str()),
            );
            return (StatusCode::BAD_GATEWAY, html(page)).into_response();
        }
    };
    match &entry.page {
        Page::Document(document) => {
            let headers = [
                (header::VARY, "Accept-Language, Cookie"),
                (header::CACHE_CONTROL, "private, max-age=60"),
            ];
            (headers, html(views::document(document, &url))).into_response()
        }
        Page::Image { kind, bytes } => {
            let headers = [
                (header::CONTENT_TYPE, kind.as_str()),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ];
            (headers, bytes.clone()).into_response()
        }
        Page::Redirect(target) => Redirect::temporary(target).into_response(),
        Page::Original => Redirect::temporary(url.as_str()).into_response(),
        Page::Missing => missing(),
    }
}

fn missing() -> Response {
    let page = views::message(
        "Page not found",
        "The address may be old or mistyped.",
        None,
    );
    (StatusCode::NOT_FOUND, html(page)).into_response()
}

fn known_language(code: &str) -> Option<&'static str> {
    LANGUAGES
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(code))
}

/// The visitor's choice, else the browser's first language that Debian has.
fn language(headers: &HeaderMap) -> &'static str {
    let text = |name| {
        headers
            .get(name)
            .and_then(|value: &HeaderValue| value.to_str().ok())
            .unwrap_or_default()
    };
    let chosen = text(header::COOKIE)
        .split(';')
        .find_map(|cookie| known_language(cookie.trim().strip_prefix("language=")?));
    chosen
        .or_else(|| {
            text(header::ACCEPT_LANGUAGE).split(',').find_map(|item| {
                let code = item.split(';').next()?.trim();
                known_language(code).or_else(|| known_language(code.split('-').next()?))
            })
        })
        .unwrap_or("en")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_a_language() {
        let mut headers = HeaderMap::new();
        assert_eq!(language(&headers), "en");
        headers.insert(
            header::ACCEPT_LANGUAGE,
            "xx, tr-TR;q=0.9, en;q=0.8".parse().unwrap(),
        );
        assert_eq!(language(&headers), "tr");
        headers.insert(header::COOKIE, "a=b; language=pt-br".parse().unwrap());
        assert_eq!(language(&headers), "pt-br");
        headers.insert(header::COOKIE, "language=evil".parse().unwrap());
        assert_eq!(language(&headers), "tr");
    }
}
