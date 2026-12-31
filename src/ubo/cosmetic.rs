//! Static element hiding only. No injected JavaScript or page-controlled rules.
use crate::engine::css::Sheet;
use std::collections::HashSet;
use url::Url;

fn applies(domains: &str, host: &str) -> bool {
    if domains.is_empty() {
        return true;
    }
    let mut positive = false;
    let mut matched = false;
    for raw in domains.split(',') {
        let neg = raw.starts_with('~');
        let domain = raw.trim_start_matches('~');
        positive |= !neg;
        if host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.')) {
            if neg {
                return false;
            }
            matched = true;
        }
    }
    !positive || matched
}
fn compile(list: &str, host: &str) -> Sheet {
    let mut rules = HashSet::new();
    let mut exceptions = HashSet::new();
    for line in list.lines().filter(|l| !l.starts_with('!')) {
        let (split, set) = if line.contains("#@#") {
            ("#@#", &mut exceptions)
        } else {
            ("##", &mut rules)
        };
        if let Some((domains, key)) = line.split_once(split)
            && applies(domains, host)
        {
            set.insert(key);
        }
    }
    let mut result = Sheet::default();
    for selector in rules.difference(&exceptions) {
        result.add(&format!("{selector}{{display:none}}"), 1024)
    }
    result
}
pub fn for_url(url: &Url) -> Option<Box<Sheet>> {
    super::ENABLED.load(super::Relaxed).then(|| {
        Box::new(compile(
            concat!(include_str!("generic.txt"), include_str!("cosmetic.txt")),
            url.domain().unwrap_or("").trim_end_matches('.'),
        ))
    })
}
#[test]
fn hides_before_layout() {
    use crate::engine::{Document, PageStyles};
    let rules = "##.banner\nsite.test#@#.banner\nsite.test,~safe.site.test##.wrap > #ad";
    let markup = "<div class=banner>ok</div><div class=wrap><div id=ad style='display:block!important;height:200px'><img src='ad.png'><a href='/ad'>promo</a></div></div><p>article</p>";
    let page = |host| {
        Document::web(
            markup,
            &[],
            &PageStyles {
                cosmetic: Some(Box::new(compile(rules, host))),
                ..Default::default()
            },
        )
    };
    let d = page("www.site.test");
    assert!(d.pictures.is_empty() && d.links.is_empty());
    assert_eq!(String::from_utf16_lossy(&d.text), "ok\narticle\n");
    assert_eq!(page("safe.site.test").pictures.len(), 1);
    assert!(!String::from_utf16_lossy(&page("notsite.test").text).contains("ok"));
}
