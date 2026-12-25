//! All HTML of this site.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};

use maud::{DOCTYPE, Markup, PreEscaped, html};
use url::Url;

use crate::{
    content::Document,
    packages::{Package, SUITES, Suite, relations},
    release::{Current, Item},
    upstream::SITE,
};

const STYLE: &str = include_str!("../static/style.css");
const SCRIPT: &str = include_str!("../static/app.js");
const SWIRL: &str = include_str!("../static/swirl.svg");

const MENU: [(&str, &str); 6] = [
    ("/download", "Download"),
    ("/packages", "Packages"),
    ("/doc/", "Docs"),
    ("/News/", "News"),
    ("/security/", "Security"),
    ("/intro/about", "About"),
];

pub fn asset(file: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match file {
        "style.css" => ("text/css; charset=utf-8", STYLE.as_bytes()),
        "app.js" => ("text/javascript; charset=utf-8", SCRIPT.as_bytes()),
        "swirl.svg" => ("image/svg+xml", SWIRL.as_bytes()),
        "hanken-latin.woff2" => ("font/woff2", include_bytes!("../static/hanken-latin.woff2")),
        "hanken-latin-ext.woff2" => (
            "font/woff2",
            include_bytes!("../static/hanken-latin-ext.woff2"),
        ),
        _ => return None,
    })
}

/// Assets are cached forever, so their address changes with their content.
fn versioned(file: &str) -> String {
    static VERSION: LazyLock<u64> = LazyLock::new(|| {
        let mut hasher = DefaultHasher::new();
        (STYLE, SCRIPT, SWIRL).hash(&mut hasher);
        hasher.finish()
    });
    format!("/_static/{file}?v={:x}", *VERSION)
}

struct Frame<'a> {
    title: &'a str,
    /// Path of the page, to mark it in the menu.
    path: &'a str,
    /// The same page on Debian's own site.
    original: Option<&'a str>,
    poster: bool,
}

fn frame(frame: Frame, body: Markup) -> Markup {
    let title = match frame.title {
        "" => "Debian, the universal operating system".to_owned(),
        title => format!("{title} · Debian"),
    };
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                meta name="theme-color" content="#8f172b";
                title { (title) }
                @if let Some(original) = frame.original { link rel="canonical" href=(original); }
                link rel="icon" type="image/svg+xml" href=(versioned("swirl.svg"));
                link rel="preload" as="font" type="font/woff2" href="/_static/hanken-latin.woff2" crossorigin;
                link rel="stylesheet" href=(versioned("style.css"));
                script defer src=(versioned("app.js")) {}
            }
            body.poster[frame.poster] {
                a.skip href="#main" { "Skip to content" }
                header.bar {
                    a.brand href="/" { (swirl()) "Debian" }
                    nav aria-label="Main" {
                        @for (href, label) in MENU {
                            @let here = frame.path.starts_with(href.trim_end_matches('/'));
                            a href=(href) aria-current=[here.then_some("page")] { (label) }
                        }
                    }
                }
                (body)
                footer {
                    nav aria-label="More" {
                        a href="/support" { "Support" }
                        a href="https://wiki.debian.org/" { "Wiki" }
                        a href="/Bugs/" { "Bugs" }
                        a href="/MailingLists/" { "Mailing lists" }
                        a href="https://search.debian.org/" { "Search the site" }
                        a href="/sitemap" { "Site map" }
                    }
                    p {
                        "An unofficial frontend, not affiliated with the Debian Project. Content comes live from "
                        a href=(frame.original.unwrap_or(SITE)) { @if frame.original.is_some() { "the original page" } @else { "debian.org" } }
                        " under its " a href="/license" { "license" }
                        ". Debian and its logo are "
                        a href="/trademark" { "trademarks" } " of Software in the Public Interest, Inc."
                    }
                }
            }
        }
    }
}

fn swirl() -> Markup {
    static INLINE: LazyLock<String> = LazyLock::new(|| {
        SWIRL.trim().replace(
            "fill=\"#a80030\"",
            "class=\"swirl\" fill=\"currentColor\" aria-hidden=\"true\"",
        )
    });
    PreEscaped(INLINE.clone())
}

fn megabytes(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        size if size < 0.1 => format!("{:.0} kB", bytes as f64 / 1e3),
        size if size < 10.0 => format!("{size:.1} MB"),
        size => format!("{size:.0} MB"),
    }
}

fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// "2026-11-21" as "21 Nov 2026".
fn date(iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = iso
        .split('-')
        .map(|part| part.parse::<usize>().unwrap_or(0));
    match (parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month @ 1..=12), Some(day)) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => iso.to_owned(),
    }
}

pub fn home(current: &Current, packages: Option<usize>) -> Markup {
    let body = html! {
        main #main {
            section.hero {
                (swirl())
                h1 { "Debian" }
                p { "The universal operating system." }
                @if let Some(image) = current.images.first() {
                    a.button href=(image.url()) { "Download " (image.version()) }
                    p.small {
                        (image.computer)
                        @if let Some(size) = image.size { ", " (megabytes(size)) }
                        " · " a href="/download" { "Other computers" }
                    }
                } @else {
                    a.button href="/download" { "Download" }
                }
            }
            div.wide {
                section.find {
                    h2 { @if let Some(count) = packages { (thousands(count)) " packages, free to install" } @else { "Find software" } }
                    (search_form("", SUITES[0], false))
                }
                div.columns {
                    (feed("News", "/News/", &current.news))
                    (feed("Security updates", "/security/", &current.advisories))
                }
                nav.paths aria-label="Get started" {
                    @for (href, title, text) in [
                        ("/intro/why_debian", "Why Debian", "What makes it different"),
                        ("/releases/stable/installmanual", "Install it", "The step-by-step guide"),
                        ("/support", "Get help", "Docs, chat and forums"),
                        ("/devel/join/", "Contribute", "Join the community"),
                    ] {
                        a href=(href) { strong { (title) } span { (text) } }
                    }
                }
            }
        }
    };
    frame(
        Frame {
            title: "",
            path: "/",
            original: Some(SITE),
            poster: true,
        },
        body,
    )
}

fn feed(title: &str, more: &str, items: &[Item]) -> Markup {
    html! {
        section {
            h2 { a href=(more) { (title) } }
            @if items.is_empty() { p.quiet { "Not available right now." } }
            ul.feed {
                @for item in items.iter().take(5) {
                    li { a href=(item.href) { (item.title) } time datetime=(item.date) { (date(&item.date)) } }
                }
            }
        }
    }
}

pub fn download(current: &Current) -> Markup {
    let Some(image) = current.images.first() else {
        return html! {};
    };
    let body = html! {
        main #main.page {
            h1 { "Download Debian " (image.version()) }
            p.lead {
                "The current stable release, codenamed " em { (current.codename) }
                ". This small installer fetches the rest over the internet."
            }
            p { a.button href=(image.url()) { "Download for 64-bit PC" } }
            p.quiet { (image.file) @if let Some(size) = image.size { ", " (megabytes(size)) } }

            h2 { "Other computers" }
            table {
                tbody {
                    @for image in &current.images[1..] {
                        tr {
                            td { (image.computer) }
                            td { a href=(image.url()) { (image.architecture) } }
                            td { @if let Some(size) = image.size { (megabytes(size)) } }
                        }
                    }
                }
            }

            h2 { "Install it" }
            ol {
                li { "Write the file to a USB stick. " a href="/CD/faq/#write-usb" { "How to do it" } }
                li { "Start the computer from the stick." }
                li { "Follow the installer. The " a href="/releases/stable/installmanual" { "installation guide" } " explains every step." }
            }

            h2 { "Check the file" }
            p { "Run this in the download folder. It prints OK when the file is intact." }
            pre { code { "echo \"" (image.sha256) "  " (image.file) "\" | sha256sum -c" } }
            p {
                "To check who made it as well, use the signed "
                a href={ (image.folder()) "SHA256SUMS" } { "checksums" } " and their "
                a href={ (image.folder()) "SHA256SUMS.sign" } { "signature" } ". "
                a href="/CD/verify" { "How to verify" }
            }

            h2 { "Something else" }
            ul {
                li { a href="/CD/live/" { "Live images" } " to try Debian without installing" }
                li { a href="/CD/http-ftp/" { "Complete images" } " to install without internet" }
                li { a href="https://cloud.debian.org/images/cloud/" { "Cloud images" } }
                li { a href="/distrib/" { "All ways to get Debian" } }
            }
        }
    };
    let original = format!("{SITE}/download");
    frame(
        Frame {
            title: "Download",
            path: "/download",
            original: Some(&original),
            poster: false,
        },
        body,
    )
}

fn search_form(query: &str, suite: &str, full: bool) -> Markup {
    html! {
        form.search action="/packages" role="search" {
            input type="search" name="q" value=(query) placeholder="Search packages" aria-label="Search packages"
                autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="100" autofocus[full && query.is_empty()];
            button.button { "Search" }
            @if full {
                fieldset {
                    legend.hidden { "Release" }
                    @for name in SUITES {
                        label { input type="radio" name="suite" value=(name) checked[name == suite]; span { (name) } }
                    }
                }
            }
        }
    }
}

pub fn search(query: &str, suite: &str, results: Markup) -> Markup {
    let body = html! {
        main #main.page {
            h1 { "Packages" }
            (search_form(query, suite, true))
            div #results aria-live="polite" { (results) }
        }
    };
    let title = if query.is_empty() {
        "Packages".to_owned()
    } else {
        format!("{query} · Packages")
    };
    frame(
        Frame {
            title: &title,
            path: "/packages",
            original: None,
            poster: false,
        },
        body,
    )
}

pub fn results(
    query: &str,
    suite: &str,
    page: usize,
    per_page: usize,
    found: Option<(Vec<&Package>, usize)>,
) -> Markup {
    let Some((packages, total)) = found else {
        return html! { p.quiet { "The package list is still loading. Try again shortly." } };
    };
    if query.is_empty() {
        return html! { p.quiet { "Type a name, or what the program should do." } };
    }
    if total == 0 {
        return html! { p.quiet { "Nothing found for “" (query) "” in " (suite) "." } };
    }
    let link = |page: usize| {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([("q", query), ("suite", suite), ("page", &page.to_string())])
            .finish();
        format!("/packages?{query}")
    };
    html! {
        p.quiet { (thousands(total)) @if total == 1 { " package" } @else { " packages" } }
        ul.packages {
            @for package in packages {
                li {
                    a href=(package_link(suite, &package.name)) {
                        strong { (package.name) } span.version { (package.version) }
                        span { (package.summary) }
                    }
                }
            }
        }
        @if total > per_page {
            nav.pages aria-label="Pages" {
                @if page > 1 { a rel="prev" href=(link(page - 1)) { "Previous" } }
                span { "Page " (page) " of " (total.div_ceil(per_page)) }
                @if page * per_page < total { a rel="next" href=(link(page + 1)) { "Next" } }
            }
        }
    }
}

fn package_link(suite: &str, name: &str) -> String {
    // "+" is common in names (g++) and safe in a path.
    format!("/packages/{suite}/{name}")
}

pub fn package(
    package: &Package,
    suite: &str,
    index: &Suite,
    versions: &[(&str, String)],
    description: Option<&str>,
) -> Markup {
    let name = &*package.name;
    let source = &*package.source;
    let list = |title: &str, field: &str| {
        html! {
            @if !field.is_empty() {
                details {
                    summary { (title) " " span.quiet { (relations(field).len()) } }
                    ul.relations {
                        @for group in relations(field) {
                            li {
                                @for (at, (name, rest)) in group.iter().enumerate() {
                                    @if at > 0 { " or " }
                                    @if index.get(name).is_some() { a href=(package_link(suite, name)) { (name) } } @else { (name) }
                                    span.quiet { (rest) }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    let body = html! {
        main #main.page {
            p.quiet { a href="/packages" { "Packages" } " / " (suite) " / " (package.section) }
            h1 { (name) }
            p.lead { (package.summary) }
            pre { code { "sudo apt install " (name) } }
            @if package.component != "main" {
                p.note { "This package is in " strong { (package.component) } ", which is not part of Debian itself and may have to be enabled first." }
            }
            @if let Some(description) = description { div.prose { (PreEscaped(description)) } }

            dl.facts {
                div { dt { "Version" } dd { (package.version) @if package.security { " (security update)" } } }
                div { dt { "Download" } dd { a href=(package.file_url()) { (megabytes(package.size)) " .deb" } " for amd64" } }
                div { dt { "Installed" } dd { (megabytes(package.installed * 1024)) } }
                @if package.homepage.starts_with("http") {
                    div { dt { "Homepage" } dd { a rel="noopener nofollow" href=(package.homepage) { (package.homepage.split("//").nth(1).unwrap_or_default().trim_end_matches('/')) } } }
                }
                div { dt { "Maintainer" } dd { (package.maintainer.split(" <").next().unwrap_or_default()) } }
                div {
                    dt { "Releases" }
                    dd {
                        @for (at, (other, version)) in versions.iter().enumerate() {
                            @if at > 0 { br; }
                            @if *other == suite { (other) } @else { a href=(package_link(other, name)) { (other) } }
                            " " span.quiet { (version) }
                        }
                    }
                }
            }
            (list("Depends on", &package.depends))
            (list("Recommends", &package.recommends))
            p.links {
                a href={ "https://bugs.debian.org/" (name) } { "Bugs" }
                a href={ "https://tracker.debian.org/pkg/" (source) } { "Development" }
                a href={ "https://sources.debian.org/src/" (source) "/" } { "Source code" }
                a href={ "https://packages.debian.org/" (suite) "/" (name) } { "Other architectures" }
            }
        }
    };
    let original = format!("https://packages.debian.org/{suite}/{name}");
    frame(
        Frame {
            title: name,
            path: "/packages",
            original: Some(&original),
            poster: false,
        },
        body,
    )
}

pub fn document(document: &Document, url: &Url) -> Markup {
    let right_to_left = matches!(document.language.as_str(), "ar" | "fa" | "he");
    let body = html! {
        main #main.page {
            @if !document.translations.is_empty() {
                details.languages {
                    summary { "Language" }
                    ul {
                        @for item in &document.translations {
                            li { a href=(item.href) lang=(item.language) hreflang=(item.language) { (item.name) } }
                        }
                    }
                }
            }
            article.prose lang=(document.language) dir=[right_to_left.then_some("rtl")] { (PreEscaped(&document.html)) }
        }
    };
    frame(
        Frame {
            title: &document.title,
            path: url.path(),
            original: Some(url.as_str()),
            poster: false,
        },
        body,
    )
}

pub fn message(title: &str, text: &str, original: Option<&str>) -> Markup {
    let body = html! {
        main #main.page {
            h1 { (title) }
            p.lead { (text) }
            p.links {
                a href="/" { "Home" }
                a href="/packages" { "Find a package" }
                @if let Some(original) = original { a href=(original) { "Open it on debian.org" } }
            }
        }
    };
    frame(
        Frame {
            title,
            path: "",
            original: None,
            poster: false,
        },
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_and_dates() {
        assert_eq!(
            (thousands(999), thousands(68123)),
            ("999".into(), "68,123".into())
        );
        assert_eq!(
            (megabytes(794_820_608), megabytes(1_500_792)),
            ("795 MB".into(), "1.5 MB".into())
        );
        assert_eq!(date("2026-11-21"), "21 Nov 2026");
        assert_eq!(date("soon"), "soon");
    }
}
