//! Static, bounded image reads. No cookies, Referer, credentials or redirects.
use super::*;
use crate::engine::html::{Token, Tokens, attrs, decode};
use std::net::{IpAddr, ToSocketAddrs};

pub const MAX_BYTES: usize = 3 * 1024 * 1024;
pub fn supported(t: &str) -> bool {
    matches!(
        t,
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/svg+xml"
    )
}
pub(super) fn allowed(base: &Url, u: &Url) -> bool {
    if base.origin() == u.origin() {
        return true;
    }
    u.scheme() == "https"
        && u.port().is_none()
        && u.domain().is_some_and(|h| {
            let h = h.trim_end_matches('.');
            h.contains('.')
                && ![
                    ".local",
                    ".internal",
                    ".localhost",
                    ".lan",
                    ".home",
                    ".arpa",
                ]
                .iter()
                .any(|s| h.ends_with(s))
        })
}
pub(super) fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_broadcast()
                && !v.is_multicast()
                && !v.is_documentation()
                && v.octets()[0] != 0
                && v.octets()[0] < 240
                && !(v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]))
        }
        IpAddr::V6(v) => (v.segments()[0] & 0xe000) == 0x2000,
    }
}
// A conservative subset of CSP; unknown source expressions grant no permission.
fn permits(policy: &str, base: &Url, u: &Url) -> bool {
    resource_permitted(policy, base, u, "img-src")
}
pub(super) fn resource_permitted(policy: &str, base: &Url, u: &Url, kind: &str) -> bool {
    let directive = |key: &str| {
        policy.split(';').find_map(|s| {
            let mut fields = s.split_ascii_whitespace();
            fields.next()?.eq_ignore_ascii_case(key).then_some(fields)
        })
    };
    let Some(mut src) = (if kind == "style-src" {
        directive("style-src-elem")
    } else {
        None
    })
    .or_else(|| directive(kind))
    .or_else(|| directive("default-src")) else {
        return true;
    };
    src.any(|value| match value {
        "'self'" => base.origin() == u.origin(),
        "*" => true,
        "https:" => u.scheme() == "https",
        "http:" => true,
        host => {
            let host = host.trim_end_matches('/');
            let host = if let Some((scheme, h)) = host.split_once("://") {
                if scheme != u.scheme() {
                    return false;
                }
                h
            } else {
                host
            };
            u.port().is_none()
                && u.domain().is_some_and(|h| {
                    host.strip_prefix("*.")
                        .map_or(h.eq_ignore_ascii_case(host), |suffix| {
                            h.strip_suffix(suffix).is_some_and(|v| v.ends_with('.'))
                        })
                })
        }
    })
}
pub(super) fn headers(req: &Handle) -> Option<Vec<String>> {
    let mut policies = Vec::new();
    let mut idx = 0;
    for _ in 0..8 {
        let mut buf = [0u16; 12288];
        let mut len = std::mem::size_of_val(&buf) as u32;
        unsafe {
            if WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CUSTOM,
                w!("Content-Security-Policy"),
                buf.as_mut_ptr().cast(),
                &mut len,
                &mut idx,
            ) == 0
            {
                return (windows_sys::Win32::Foundation::GetLastError()
                    == ERROR_WINHTTP_HEADER_NOT_FOUND)
                    .then_some(policies);
            }
        }
        policies.push(String::from_utf16_lossy(&buf[..len as usize / 2]));
    }
    None
}
pub(super) fn prepare(doc: &mut Document, base: &Url, req: Option<&Handle>, source: &str) {
    if doc.pictures.is_empty() {
        return;
    }
    let mut policies = req
        .map(headers)
        .unwrap_or_else(|| Some(vec![]))
        .unwrap_or_else(|| vec!["img-src 'none'".into()]);
    for t in Tokens(source) {
        if let Token::Open(tag, raw) = t
            && tag.eq_ignore_ascii_case("meta")
        {
            let a = attrs(raw);
            if a.http_equiv.eq_ignore_ascii_case("content-security-policy") {
                if policies.len() >= 12 || a.content.is_empty() {
                    policies = vec!["img-src 'none'".into()];
                    break;
                }
                policies.push(decode(a.content).into_owned());
            }
        }
    }
    let mut seen = std::collections::HashMap::new();
    for (id, p) in doc.pictures.iter_mut().enumerate() {
        let src = std::mem::take(&mut p.src);
        if !src.is_empty()
            && let Ok(mut u) = web(&src, Some(base))
            && allowed(base, &u)
            && policies
                .iter()
                .flat_map(|s| s.split(','))
                .all(|s| permits(s, base, &u))
        {
            u.set_fragment(None);
            p.src = u.into();
            p.key = *seen
                .entry((p.src.as_str(), p.width, p.height))
                .or_insert(id as u16);
        }
    }
}
// The VM may change layout, but cannot introduce new network destinations
// through an <img> in the DOM snapshot, including after a button click.
pub(super) fn restrict_snapshot(doc: &mut Document, original: &str) {
    if doc.pictures.is_empty() {
        return;
    }
    let mut declared = std::collections::HashSet::new();
    for token in Tokens(original) {
        if let Token::Open(tag, raw) = token
            && tag.eq_ignore_ascii_case("img")
            && let Some((src, _, _)) = Document::photo_source(&attrs(raw))
            && !src.is_empty()
        {
            declared.insert(decode(src));
            if declared.len() >= 512 {
                break;
            }
        }
    }
    for image in &mut doc.pictures {
        if !declared.contains(image.src.as_str()) {
            image.src.clear();
        }
    }
}
pub struct Client(Handle);
impl Client {
    pub fn new() -> Option<Self> {
        Some(Self(session(3200).ok()?))
    }
    pub fn load(&self, src: &str, base: &str, cancel: impl Fn() -> bool) -> Option<Vec<u8>> {
        let start = Instant::now();
        let active = || {
            if cancel() || start.elapsed() > Duration::from_secs(7) {
                Err(String::new())
            } else {
                Ok(())
            }
        };
        let url = web(src, None).ok()?;
        let page = web(base, None).ok()?;
        if !allowed(&page, &url) || crate::ubo::blocked(&page, &url, "image") {
            return None;
        }
        if url.origin() != page.origin() {
            let mut addr = (url.domain()?, 443).to_socket_addrs().ok()?.peekable();
            addr.peek()?;
            if !addr.all(|a| public(a.ip())) {
                return None;
            }
        }
        let r = request(url, Fetch::Photo(&self.0), active).ok()?;
        if r.status != "200"
            || !supported(&r.mime)
            || r.req
                .header(WINHTTP_QUERY_CONTENT_LENGTH)
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n > MAX_BYTES as u64)
        {
            return None;
        }
        read_body(
            &r.req,
            if r.mime == "image/svg+xml" {
                crate::engine::svg::LIMIT
            } else {
                MAX_BYTES
            },
            active,
        )
        .ok()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vm_cannot_invent_image_urls() {
        let mut d = Document::html("<img src=/ok><img src=/new><img src=/ok>");
        restrict_snapshot(&mut d, "<img src=/ok>");
        prepare(&mut d, &Url::parse("https://site.test/").unwrap(), None, "");
        assert!(d.pictures[1].src.is_empty());
        assert_eq!(d.pictures[0].key, d.pictures[2].key);
    }
    #[test]
    fn no_private_or_mixed_subresources() {
        let base = Url::parse("https://a.test").unwrap();
        for url in [
            "https://127.0.0.1/x",
            "https://localhost/",
            "http://a.test/x",
            "https://a.local/",
            "https://x.test:123/",
        ] {
            assert!(!allowed(&base, &Url::parse(url).unwrap()));
        }
        for ip in [
            "127.1.2.3",
            "10.0.0.1",
            "169.254.169.254",
            "::1",
            "::ffff:192.168.5.3",
            "fe80::1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        let other = Url::parse("https://thumb.wikimedia.org/img").unwrap();
        assert!(permits("default-src 'self' *.wikimedia.org", &base, &other));
        assert!(!permits("default-src *; img-src 'self'", &base, &other));
        assert!(!permits("img-src 'none'", &base, &base));
    }
}
