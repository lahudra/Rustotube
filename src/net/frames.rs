//! Direct, declared child documents only. Fail closed on CSP, sandbox, XFO,
//! redirects and nested frames. No inherited network session or ambient credentials.
use super::*;
use crate::{
    engine::html::{Token, Tokens, attrs, decode},
    script::Live,
};
use std::net::ToSocketAddrs;

pub(super) fn collect(
    source: &str,
    base: &Url,
    active: impl Fn() -> Result<()> + Copy,
) -> Vec<(Url, Live)> {
    let mut frames = vec![];
    let mut external_budget = 2;
    // Stop at the first unsupported slot: an omitted child must never shift
    // the identities visible to window.frames and MessageEvent.source.
    for raw in Tokens(source)
        .filter_map(|t| {
            if let Token::Raw("iframe", raw, _) = t {
                Some(raw)
            } else {
                None
            }
        })
        .take(2)
    {
        let a = attrs(raw);
        if a.hidden || a.sandbox || a.width == "0" || a.height == "0" || active().is_err() {
            break;
        }
        let inline = !a.srcdoc.is_empty();
        let (url, html) = if inline && a.srcdoc.len() <= 192 * 1024 {
            (base.clone(), decode(a.srcdoc).into_owned())
        } else if !inline && !a.src.is_empty() {
            let Some(page) = load(base, &decode(a.src), active) else {
                break;
            };
            page
        } else {
            break;
        };
        if !crate::script::policy_ok(&html) {
            break;
        }
        let scripts = crate::script::scripts(&html, &url, |src, max| {
            if inline || external_budget == 0 || crate::ubo::blocked(&url, &src, "script") {
                return None;
            }
            external_budget -= 1;
            external_script(src, max.min(128 * 1024), active)
        });
        let Some(child) = Live::start(
            &html,
            &url,
            &scripts,
            serde_json::json!({"child":true}),
            || active().is_err(),
        ) else {
            break;
        };
        frames.push((url, child))
    }
    frames
}
fn load(base: &Url, src: &str, active: impl Fn() -> Result<()> + Copy) -> Option<(Url, String)> {
    let url = web(src, Some(base)).ok()?;
    if !photos::allowed(base, &url) || crate::ubo::blocked(base, &url, "sub_frame") {
        return None;
    }
    if base.origin() != url.origin() {
        let mut ips = (url.domain()?, 443).to_socket_addrs().ok()?.peekable();
        if ips.peek().is_none() || !ips.all(|i| photos::public(i.ip())) {
            return None;
        }
    }
    let r = request(url, Fetch::Agent, active).ok()?;
    if r.status != "200"
        || r.mime != "text/html"
        || !r.req.allows_scripts()
        || !r.req.absent(w!("X-Frame-Options"))
    {
        return None;
    }
    let body = read_body(&r.req, 192 * 1024, active).ok()?;
    Some((r.url, String::from_utf8(body).ok()?))
}
