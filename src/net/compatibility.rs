//! Only for top-level browser HTML after native rendering, never the headless agent.
use crate::engine::{
    Document,
    html::{Token, Tokens, attrs},
};
use url::Url;

pub(super) fn needed(url: &Url, html: &str, doc: &Document) -> bool {
    if url.scheme() != "https"
        || url.port().is_some()
        || url.domain().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || doc.limited
        || doc.form.is_some()
        || !doc.links.is_empty()
        || doc.text.len() > 220
        || doc.pictures.len() > 1
    {
        return false;
    }
    // A short article with a tracking script is not an app. Require an empty
    // body or an actual loading / JS-required message and executable markup.
    if !doc.empty_body {
        let text = String::from_utf16_lossy(&doc.text).to_lowercase();
        let t = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '…' | '!'));
        if !matches!(t, "" | "loading" | "please wait" | "загрузка" | "подождите")
            && ![
                "enable javascript",
                "javascript is required",
                "requires javascript",
                "javascript disabled",
                "включите javascript",
                "необходим javascript",
            ]
            .iter()
            .any(|s| t.contains(s))
        {
            return false;
        }
    }
    Tokens(html).take(100_000).any(|t| match t {
        Token::Raw("script", raw, body) => {
            let a = attrs(raw);
            let kind = a.kind.trim();
            (kind.is_empty()
                || ["module", "text/javascript", "application/javascript"]
                    .iter()
                    .any(|k| kind.eq_ignore_ascii_case(k)))
                && (!a.src.is_empty() || !body.trim().is_empty())
        }
        Token::Raw("iframe", raw, _) => doc.empty_body && !attrs(raw).src.is_empty(),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(s: &str) -> bool {
        needed(
            &Url::parse("https://example.org/").unwrap(),
            s,
            &Document::html(s),
        )
    }
    #[test]
    fn shell_without_site_list() {
        assert!(check(
            "<title>App</title><div id=root></div><script type=module src='/boot.js'></script>"
        ));
        assert!(check("<div>Loading…</div><script>boot()</script>"));
        assert!(check(
            "<p>You need to enable JavaScript to run this app.</p><script src='app.js'></script>"
        ));
    }
    #[test]
    fn keep_readable_content_and_inert_pages_native() {
        for page in [
            "<p>Hello</p><script>track()</script>",
            "<p>Loading</p>",
            "<script type='application/ld+json'>{}</script>",
            "<a href='/go'>Loading</a><script>boot()</script>",
            "<title>Empty</title>",
        ] {
            assert!(!check(page), "{page}")
        }
    }
    #[test]
    fn no_unsafe_auto_upgrade() {
        let html = "<script>start()</script>";
        for url in [
            "http://example.org/",
            "https://example.org:1234/",
            "https://user@example.org/",
            "https://127.0.0.1/",
        ] {
            assert!(!needed(
                &Url::parse(url).unwrap(),
                html,
                &Document::html(html)
            ))
        }
    }
}
