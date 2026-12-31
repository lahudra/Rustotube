//! Static stylesheets only; images go through the normal image policy.
use super::*;
use crate::engine::{
    css::media,
    html::{Token, Tokens, attrs, decode},
};
use std::net::ToSocketAddrs;

pub(super) fn collect(
    source: &str,
    url: &Url,
    req: &Handle,
    width: i32,
    vector: bool,
    active: impl Fn() -> Result<()> + Copy,
) -> PageStyles {
    let mut out = PageStyles {
        cosmetic: crate::ubo::for_url(url),
        width,
        vector,
        sheets: Vec::new(),
    };
    let mut policies = photos::headers(req).unwrap_or_else(|| vec!["style-src 'none'".into()]);
    for token in Tokens(source) {
        if let Token::Open(t, raw) = token
            && t.eq_ignore_ascii_case("meta")
        {
            let a = attrs(raw);
            if a.http_equiv.eq_ignore_ascii_case("content-security-policy") {
                if policies.len() >= 12 || a.content.is_empty() {
                    policies = vec!["style-src 'none'".into()];
                    break;
                }
                policies.push(decode(a.content).into_owned());
            }
        }
    }
    let mut left = 768 * 1024;
    let start = Instant::now();
    let valid = || {
        active()?;
        if start.elapsed() > Duration::from_millis(3000) {
            Err(String::new())
        } else {
            Ok(())
        }
    };
    let mut client = None;
    let mut seen = Vec::new();
    for t in Tokens(source) {
        if out.sheets.len() >= 256 || left == 0 {
            break;
        }
        let text = match t {
            Token::Raw("style", raw, css)
                if css.len() <= left && media(&attrs(raw).media.to_ascii_lowercase(), width) =>
            {
                css.to_owned()
            }
            Token::Open(tag, raw)
                if tag.eq_ignore_ascii_case("link") && seen.len() < 6 && valid().is_ok() =>
            {
                let a = attrs(raw);
                if a.integrity
                    || a.href.is_empty()
                    || !a.rel.trim().eq_ignore_ascii_case("stylesheet")
                    || !media(&a.media.to_ascii_lowercase(), width)
                {
                    continue;
                }
                let Ok(mut link) = web(&decode(a.href), Some(url)) else {
                    continue;
                };
                link.set_fragment(None);
                if seen.contains(&link)
                    || !photos::allowed(url, &link)
                    || crate::ubo::blocked(url, &link, "stylesheet")
                    || !policies
                        .iter()
                        .flat_map(|p| p.split(','))
                        .all(|p| photos::resource_permitted(p, url, &link, "style-src"))
                {
                    continue;
                }
                seen.push(link.clone());
                if link.origin() != url.origin() {
                    let Some(host) = link.domain() else { continue };
                    let Ok(mut addrs) = (host, 443).to_socket_addrs() else {
                        continue;
                    };
                    if !addrs.next().is_some_and(|a| photos::public(a.ip()))
                        || !addrs.all(|a| photos::public(a.ip()))
                    {
                        continue;
                    }
                }
                if client.is_none() {
                    client = session(1300).ok()
                }
                let Some(ref h) = client else { continue };
                let Ok(r) = request(link, Fetch::Css(h), valid) else {
                    continue;
                };
                if r.status != "200" || r.mime != "text/css" {
                    continue;
                }
                let Ok(bytes) = read_body(&r.req, left.min(512 * 1024), valid) else {
                    continue;
                };
                let Ok(css) = String::from_utf8(bytes) else {
                    continue;
                };
                let Some(css) = resolve_urls(&css, &r.url, left) else {
                    continue;
                };
                css
            }
            _ => continue,
        };
        left -= text.len();
        out.sheets.push(text);
    }
    out
}

// Resolve simple url(...) tokens relative to their stylesheet, before cascading.
// Do not allow expansion to exceed the page budget or introduce CSS syntax.
fn resolve_urls(css: &str, base: &Url, limit: usize) -> Option<String> {
    let lower = css.to_ascii_lowercase();
    let mut out = String::with_capacity(css.len());
    let mut pos = 0;
    while let Some(off) = lower[pos..].find("url(") {
        let start = pos + off + 4;
        let Some(stop) = lower[start..].find(')').map(|n| start + n) else {
            break;
        };
        out.push_str(&css[pos..start]);
        let token = css[start..stop].trim().trim_matches(['\'', '"']);
        if token.is_empty() || token.starts_with('#') || token.contains(['(', ';', '{', '}']) {
            out.push_str(&css[start..stop])
        } else if let Ok(url) = web(token, Some(base))
            && !url.as_str().contains(['(', ')', ';', '{', '}', '\'', '"'])
        {
            out.push_str(url.as_str())
        }
        if out.len() > limit {
            return None;
        }
        pos = stop;
    }
    out.push_str(&css[pos..]);
    (out.len() <= limit).then_some(out)
}
#[test]
fn relative_css_images() {
    let u = Url::parse("https://example.org/css/site/main.css").unwrap();
    assert_eq!(
        resolve_urls("url('../Ab.png')", &u, 64).unwrap(),
        "url(https://example.org/css/Ab.png)"
    );
    assert!(resolve_urls("url(x)", &u, 9).is_none());
}
