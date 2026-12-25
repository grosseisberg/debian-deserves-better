//! Takes the content out of a Debian page: without its old frame, sanitized, and with links
//! that stay on this site.

use std::{borrow::Cow, sync::LazyLock};

use ammonia::Builder;
use scraper::{ElementRef, Html, Selector};
use url::Url;

pub struct Document {
    pub title: String,
    pub language: String,
    pub html: String,
    pub translations: Vec<Translation>,
}

pub struct Translation {
    pub href: String,
    pub language: String,
    pub name: String,
}

macro_rules! selector {
    ($css:literal) => {{
        static SELECTOR: LazyLock<Selector> =
            LazyLock::new(|| Selector::parse($css).expect("valid selector"));
        &*SELECTOR
    }};
}

pub fn text(element: ElementRef) -> String {
    let text: String = element.text().collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Plain text of a piece of HTML.
pub fn plain(html: &str) -> String {
    text(Html::parse_fragment(html).root_element())
}

pub fn parse(source: &str, url: &Url) -> Document {
    let mut page = Html::parse_document(source);

    let translations = page
        .select(selector!(
            "#langContainer option[lang], #langSelector a[lang]"
        ))
        .filter_map(|item| {
            let target = item.attr("value").or(item.attr("href"))?;
            Some(Translation {
                href: rewrite(url, target)?,
                language: item.attr("lang")?.to_owned(),
                name: text(item),
            })
        })
        .collect();
    let title = page
        .select(selector!("title"))
        .next()
        .map(text)
        .unwrap_or_default();
    let title = title.trim_start_matches("Debian --").trim().to_owned();
    let language = page.root_element().attr("lang").unwrap_or("en").to_owned();

    // The frame of the old site, for pages without a #content element.
    let frame: Vec<_> = page
        .select(selector!(
            "#header, #footer, .rss_logo, .clr, script, style"
        ))
        .map(|element| element.id())
        .collect();
    for id in frame {
        if let Some(mut node) = page.tree.get_mut(id) {
            node.detach();
        }
    }
    // A manual can have an inner #content of its own; the outermost one comes first.
    let html = page
        .select(selector!("#content"))
        .next()
        .or_else(|| page.select(selector!("body")).next())
        .map(|element| element.inner_html())
        .unwrap_or_default();

    Document {
        title,
        language,
        html: sanitize(&html, url),
        translations,
    }
}

/// The long description from a page of packages.debian.org.
pub fn package_description(source: &str, url: &Url) -> Option<String> {
    let mut page = Html::parse_document(source);
    let heading = page
        .select(selector!("#pdesc h2"))
        .next()
        .map(|element| element.id());
    if let Some(mut node) = heading.and_then(|id| page.tree.get_mut(id)) {
        node.detach();
    }
    let description = page.select(selector!("#pdesc")).next()?.inner_html();
    Some(sanitize(&description, url))
}

/// Resolves a link. Addresses of www.debian.org become paths on this site.
pub fn rewrite(base: &Url, link: &str) -> Option<String> {
    if link.starts_with('#') {
        return Some(link.to_owned());
    }
    let url = base.join(link.trim()).ok()?;
    match url.scheme() {
        "http" | "https" => {}
        "mailto" | "ftp" | "irc" | "ircs" => return Some(url.into()),
        _ => return None,
    }
    if !matches!(url.host_str(), Some("www.debian.org" | "debian.org")) {
        return Some(url.into());
    }
    // More than one slash at the start would point to another host.
    let mut path = format!("/{}", url.path().trim_start_matches('/'));
    if let Some(query) = url.query() {
        path = format!("{path}?{query}");
    }
    if let Some(fragment) = url.fragment() {
        path = format!("{path}#{fragment}");
    }
    Some(path)
}

fn sanitize(html: &str, base: &Url) -> String {
    let base = base.clone();
    Builder::default()
        .add_tags([
            "form", "input", "select", "option", "optgroup", "label", "textarea", "button",
            "fieldset", "legend",
        ])
        .add_generic_attributes(["id", "dir"])
        .add_tag_attributes("a", ["name"])
        .add_tag_attributes("form", ["action", "method"])
        .add_tag_attributes(
            "input",
            ["type", "name", "value", "checked", "size", "placeholder"],
        )
        .add_tag_attributes("select", ["name"])
        .add_tag_attributes("option", ["value", "selected"])
        .add_tag_attributes("textarea", ["name", "rows"])
        .add_tag_attributes("button", ["type", "name", "value"])
        .add_tag_attributes("label", ["for"])
        .add_allowed_classes("ul", ["toc"])
        .add_url_schemes(["ftp", "irc", "ircs"])
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                // Images only from here: a visitor's browser talks to no third party.
                ("img", "src") => rewrite(&base, value)
                    .filter(|url| url.starts_with('/'))
                    .map(Cow::Owned),
                (_, "href" | "action" | "src" | "cite") => rewrite(&base, value).map(Cow::Owned),
                _ => Some(value.into()),
            },
        )
        .clean(html)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://www.debian.org/intro/about").unwrap()
    }

    #[test]
    fn links_stay_on_this_site() {
        let link = |raw| rewrite(&base(), raw);
        assert_eq!(link("free#x").as_deref(), Some("/intro/free#x"));
        assert_eq!(
            link("http://www.debian.org/News/").as_deref(),
            Some("/News/")
        );
        assert_eq!(link("#what").as_deref(), Some("#what"));
        assert_eq!(
            link("https://wiki.debian.org/").as_deref(),
            Some("https://wiki.debian.org/")
        );
        assert_eq!(
            link("https://www.debian.org//evil.example/").as_deref(),
            Some("/evil.example/")
        );
        assert_eq!(link("javascript:alert(1)"), None);
    }

    #[test]
    fn keeps_the_content_and_drops_frame_and_scripts() {
        let page = parse(
            r##"<html lang="fr"><title>Debian -- À propos </title><body>
            <div id="header">old</div>
            <div id="content"><h1 id="t" onclick="x()">Hi</h1><script>bad()</script>
            <a href="../News/">n</a><img src="../Pics/a.png"><img src="https://evil.example/t.gif">
            <a href="javascript:bad()">j</a></div>
            <div id="footer"><div id="langContainer"><select>
            <option value="about.en.html" lang="en">English</option></select></div></div>"##,
            &base(),
        );
        assert_eq!(
            (page.title.as_str(), page.language.as_str()),
            ("À propos", "fr")
        );
        assert!(
            page.html.contains(r#"href="/News/""#) && page.html.contains(r#"src="/Pics/a.png""#)
        );
        for bad in ["old", "bad()", "x()", "evil.example"] {
            assert!(!page.html.contains(bad), "{bad} in {}", page.html);
        }
        assert_eq!(page.translations[0].href, "/intro/about.en.html");
    }
}
