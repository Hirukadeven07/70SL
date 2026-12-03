//! Small helpers on top of the `scraper` crate.

use scraper::{ElementRef, Html, Node, Selector};

pub fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap_or_else(|e| panic!("bad selector {s}: {e:?}"))
}

/// Whitespace-normalised text content.
pub fn text(el: ElementRef<'_>) -> String {
    el.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn first_text(doc: &Html, selector: &str) -> Option<String> {
    doc.select(&sel(selector)).map(text).find(|t| !t.is_empty())
}

pub fn first_attr(doc: &Html, selector: &str, attr: &str) -> Option<String> {
    doc.select(&sel(selector))
        .filter_map(|e| e.value().attr(attr))
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
}

/// Text content that keeps line breaks from `<br>` and block elements.
pub fn multiline_text(el: ElementRef<'_>) -> String {
    fn walk(node: ego_tree::NodeRef<'_, Node>, out: &mut String) {
        match node.value() {
            Node::Text(t) => out.push_str(t),
            Node::Element(e) => {
                let name = e.name();
                if name == "br" {
                    out.push('\n');
                    return;
                }
                if matches!(name, "script" | "style") {
                    return;
                }
                let block = matches!(name, "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4");
                if block {
                    out.push('\n');
                }
                for c in node.children() {
                    walk(c, out);
                }
                if block {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    for c in el.children() {
        walk(c, &mut out);
    }
    out
}

/// Resolve `href` against `base` (handles `//host/path` and `/path`).
pub fn absolutize(base: &str, href: &str) -> Option<String> {
    let base = url::Url::parse(base).ok()?;
    let mut u = base.join(href.trim()).ok()?;
    u.set_fragment(None);
    Some(u.to_string())
}
