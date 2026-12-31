//! Opt-in, user-entered image challenges. No script access, automation or shared cookie jar.
use super::*;
use crate::engine::html::{Token, Tokens, attrs, decode};

const CHANGED: &str = "Форма изменилась или срок её действия истёк. Обновите страницу (F5).";
const BLOCKED: &str = "Форма проверки недоступна. Ответ можно отправить только на тот же сайт.";

// Match actual widget elements, not pages merely mentioning a vendor.
pub(super) fn provider(source: &str, url: &Url, mitigated: bool) -> Option<&'static str> {
    if mitigated {
        return Some("Cloudflare");
    }
    if url
        .domain()
        .is_some_and(|d| matches!(d, "google.com" | "www.google.com"))
        && url.path().starts_with("/sorry/")
    {
        return Some("reCAPTCHA");
    }
    if ![
        "captcha",
        "turnstile",
        "_cf_chl",
        "challenge-platform",
        "arkoselabs",
        "smartcaptcha",
        "geetest",
        "friendly-challenge",
    ]
    .iter()
    .any(|s| source.contains(s))
    {
        return None;
    }
    let mut api = None;
    let mut mount = false;
    for token in Tokens(source).take(100_000) {
        match token {
            Token::Open(_, raw) => {
                let a = attrs(raw);
                mount |= a.dataset.iter().flatten().any(|(key, value)| {
                    key.eq_ignore_ascii_case("data-sitekey") && !value.is_empty()
                });
                for c in a.class.split_ascii_whitespace() {
                    match c {
                        "g-recaptcha" => return Some("reCAPTCHA"),
                        "cf-turnstile" => return Some("Cloudflare Turnstile"),
                        "h-captcha" => return Some("hCaptcha"),
                        "smart-captcha" | "smartcaptcha" => return Some("Yandex SmartCaptcha"),
                        "frc-captcha" => return Some("Friendly Captcha"),
                        "geetest_panel" => return Some("GeeTest"),
                        _ => {}
                    }
                }
            }
            Token::Raw("script", _, body) if body.contains("window._cf_chl_opt") => {
                return Some("Cloudflare");
            }
            Token::Raw("script", raw, body) => {
                // Loading a passive analytics or invisible captcha library alone
                // is not a reason to switch engines. Look for a widget mount.
                mount |= [
                    "turnstile.render(",
                    "grecaptcha.render(",
                    "hcaptcha.render(",
                ]
                .iter()
                .any(|p| body.contains(p));
                let a = attrs(raw);
                if !a.src.is_empty()
                    && let Ok(src) = web(a.src, Some(url))
                    && src.scheme() == "https"
                {
                    api = match (src.domain().unwrap_or_default(), src.path()) {
                        ("challenges.cloudflare.com", "/turnstile/v0/api.js") => {
                            Some("Cloudflare Turnstile")
                        }
                        ("js.hcaptcha.com" | "hcaptcha.com", "/1/api.js") => Some("hCaptcha"),
                        (
                            "www.google.com" | "www.recaptcha.net",
                            "/recaptcha/api.js" | "/recaptcha/enterprise.js",
                        ) => Some("reCAPTCHA"),
                        _ => api,
                    }
                }
            }
            Token::Raw("iframe", raw, _) => {
                let Ok(src) = web(attrs(raw).src, Some(url)) else {
                    continue;
                };
                match src.domain().unwrap_or_default() {
                    "www.google.com" | "www.recaptcha.net"
                        if src.path().starts_with("/recaptcha/") =>
                    {
                        return Some("reCAPTCHA");
                    }
                    "challenges.cloudflare.com" => return Some("Cloudflare Turnstile"),
                    "newassets.hcaptcha.com" | "assets.hcaptcha.com" => return Some("hCaptcha"),
                    "smartcaptcha.yandexcloud.net" | "smartcaptcha.cloud.yandex.ru" => {
                        return Some("Yandex SmartCaptcha");
                    }
                    d if d.ends_with(".arkoselabs.com") => return Some("Arkose Labs"),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    api.filter(|_| mount)
}

pub(super) fn interstitial(source: &str, url: &Url, status: &str, provider: &str) -> bool {
    provider == "Cloudflare"
        || status != "200"
        || url.path().starts_with("/sorry/")
        || source.contains("<title>Just a moment...")
        || source.contains("<title>Attention Required!")
        || source.contains("<title>Security Check")
}
fn same(url: &Url, path: &str) -> Option<Url> {
    let mut target = web(&decode(path), Some(url)).ok()?;
    target.set_fragment(None);
    (target.origin() == url.origin()).then_some(target)
}
#[derive(Default)]
struct Form {
    post: Option<Url>,
    image: Option<Url>,
    prompt: String,
    choices: Vec<String>,
    submit: Option<(String, String)>,
    name: String,
    hidden: Vec<(String, String)>,
}
impl Form {
    fn answer(&self, typed: String) -> Option<String> {
        if self.choices.is_empty() {
            Some(typed)
        } else {
            self.choices
                .get(typed.parse::<usize>().ok()?.checked_sub(1)?)
                .cloned()
        }
    }
}
// Deliberately exclude sign-in, payment and other general-purpose forms.
fn form(source: &str, url: &Url) -> Option<Form> {
    if url.scheme() != "https"
        && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
    {
        return None;
    }
    if !source.contains("captcha") && !source.contains("Captcha") && !source.contains("CAPTCHA") {
        return None;
    }
    let mut form = None;
    for t in Tokens(source).take(80_000) {
        match t {
            Token::Open(tag, raw) if tag.eq_ignore_ascii_case("form") => {
                let a = attrs(raw);
                form = if a.method.eq_ignore_ascii_case("post") && !a.hidden {
                    Some(Form {
                        post: same(url, a.action),
                        ..Default::default()
                    })
                } else {
                    None
                };
            }
            Token::Close(tag) if tag.eq_ignore_ascii_case("form") => {
                if let Some(f) = form.take()
                    && f.post.is_some()
                    && (f.image.is_some() || f.prompt.contains('?') || !f.choices.is_empty())
                    && !f.name.is_empty()
                {
                    return Some(f);
                }
            }
            Token::Text(txt) if form.is_some() => {
                let f = form.as_mut()?;
                if f.prompt.len() < 720 && !txt.trim().is_empty() {
                    let text = decode(txt.trim());
                    f.prompt.push(' ');
                    f.prompt.extend(
                        text.chars()
                            .filter(|c| {
                                !c.is_control()
                                    && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                            })
                            .take(220),
                    );
                }
            }
            Token::Open(tag, raw) if form.is_some() => {
                let f = form.as_mut()?;
                let a = attrs(raw);
                if tag.eq_ignore_ascii_case("img") && !a.hidden && !a.src.is_empty() {
                    if f.image.is_some() {
                        form = None;
                        continue;
                    }
                    f.image = Some(same(url, a.src)?);
                } else if tag.eq_ignore_ascii_case("input") {
                    if a.name.len() > 96
                        || a.value.len() > 2048
                        || a.name.chars().any(char::is_control)
                    {
                        form = None;
                        continue;
                    }
                    let is_answer = a.name.to_ascii_lowercase().contains("captcha")
                        || (f.image.is_some()
                            && matches!(
                                a.name,
                                "code" | "answer" | "verify_code" | "security_code"
                            ));
                    match a.kind.to_ascii_lowercase().as_str() {
                        "hidden" if !a.name.is_empty() && f.hidden.len() < 8 => f
                            .hidden
                            .push((decode(a.name).into_owned(), decode(a.value).into_owned())),
                        "" | "text" | "tel" | "number"
                            if !a.hidden && f.name.is_empty() && is_answer =>
                        {
                            f.name = decode(a.name).into_owned()
                        }
                        "radio"
                            if is_answer
                                && !a.hidden
                                && !a.value.is_empty()
                                && f.choices.len() < 9
                                && (f.name.is_empty()
                                    || (!f.choices.is_empty() && f.name == a.name)) =>
                        {
                            f.name = decode(a.name).into_owned();
                            f.choices.push(decode(a.value).into_owned());
                            f.prompt.push_str(&format!("  [{}]", f.choices.len()));
                        }
                        "submit" if a.name.is_empty() => {}
                        "submit" if f.submit.is_none() => {
                            f.submit =
                                Some((decode(a.name).into_owned(), decode(a.value).into_owned()))
                        }
                        _ => form = None,
                    }
                } else if tag.eq_ignore_ascii_case("select") {
                    form = None
                }
            }
            Token::Raw("textarea", _, _) => form = None,
            _ => {}
        }
    }
    None
}
fn allowed(req: &Handle, source: &str) -> bool {
    req.allows_scripts() && !Tokens(source).take(100_000).any(|t|matches!(t,Token::Open(tag,a) if tag.eq_ignore_ascii_case("meta") && attrs(a).http_equiv.eq_ignore_ascii_case("Content-Security-Policy")))
}
pub(super) fn form_present(source: &str, url: &Url) -> bool {
    form(source, url).is_some()
}
pub(super) fn offered(req: &Handle, source: &str, url: &Url) -> bool {
    form(source, url).is_some() && allowed(req, source)
}
pub(super) struct Pending {
    session: Handle,
    url: Url,
    form: Form,
    since: Instant,
}
impl Pending {
    pub(super) fn remaining(&self) -> Duration {
        Duration::from_secs(180).saturating_sub(self.since.elapsed())
    }
}

pub(super) fn run(
    url: &str,
    answer: Option<String>,
    pending: &mut Option<Pending>,
    width: i32,
    cancelled: impl Fn() -> bool,
) -> Response {
    let url = web(url, None)?;
    let since = Instant::now();
    let active = || {
        if cancelled() || since.elapsed() > Duration::from_secs(20) {
            Err(CHANGED.to_string())
        } else {
            Ok(())
        }
    };
    if let Some(value) = answer {
        let Some(Pending {
            session,
            url: original,
            form,
            ..
        }) = pending.take().filter(|p| !p.remaining().is_zero())
        else {
            return Err(CHANGED.into());
        };
        if url != original
            || value.is_empty()
            || value.len() > 128
            || value.chars().any(char::is_control)
        {
            return Err(CHANGED.into());
        }
        let value = form.answer(value).ok_or(BLOCKED)?;
        let mut data = url::form_urlencoded::Serializer::new(String::new());
        data.extend_pairs(form.hidden)
            .extend_pairs(form.submit)
            .append_pair(&form.name, &value);
        let body = data.finish();
        let mut response = request(
            form.post.ok_or(BLOCKED)?,
            Fetch::Verify(&session, Some(body.as_bytes())),
            active,
        )?;
        // Only follow same-origin redirects that turn the submission into a GET. Never replay a POST.
        for _ in 0..3 {
            if !matches!(response.status.as_str(), "301" | "302" | "303") {
                break;
            }
            let to = web(
                &response.req.header(WINHTTP_QUERY_LOCATION).ok_or(BLOCKED)?,
                Some(&response.url),
            )?;
            if to.origin() != original.origin() {
                return Err(BLOCKED.into());
            }
            response = request(to, Fetch::Verify(&session, None), active)?;
        }
        if response.status.starts_with('3') {
            return Err(BLOCKED.into());
        }
        return display(response, false, width, active);
    }
    let session = session(4000)?;
    let page = request(url.clone(), Fetch::Verify(&session, None), active)?;
    if !matches!(page.mime.as_str(), "text/html" | "application/xhtml+xml")
        || page.status.starts_with('3')
    {
        return Err(CHANGED.into());
    }
    let body = read_body(&page.req, MAX_BODY, active)?;
    let src = std::str::from_utf8(&body).map_err(|_| CHANGED)?;
    if !allowed(&page.req, src) || provider(src, &url, false).is_some() {
        return Err(BLOCKED.into());
    }
    let mut form = form(src, &url).ok_or(CHANGED)?;
    let bytes = if let Some(pic_url) = form.image.take() {
        let pic = request(pic_url, Fetch::Verify(&session, None), active)?;
        if pic.status != "200"
            || !matches!(
                pic.mime.as_str(),
                "image/png" | "image/jpeg" | "image/gif" | "image/webp"
            )
        {
            return Err(CHANGED.into());
        }
        Some(read_body(&pic.req, 512 * 1024, active)?)
    } else {
        None
    };
    let doc = Document::challenge(
        url.host_str().unwrap_or_default(),
        bytes,
        &form.prompt,
        !form.choices.is_empty(),
    );
    *pending = Some(Pending {
        session,
        url: url.clone(),
        form,
        since,
    });
    Ok((url.into(), Resource::page(doc, None)))
}
#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = r#"<form action="/check" method="POST"><input type="hidden" name="csrf" value="x&amp;y"><img src="/image"><input name="captcha_code"></form>"#;
    #[test]
    fn manual_same_origin_only() {
        let u = web("https://site.test/start", None).unwrap();
        let f = form(SAMPLE, &u).unwrap();
        assert_eq!(f.hidden[0].1, "x&y");
        for src in [
            SAMPLE.replace("/image", "//other.test/img"),
            SAMPLE.replace("/check", "https://site.test:444/check"),
            SAMPLE.replace("/check", "http://site.test/check"),
            SAMPLE.replace("</form>", "<input type=password></form>"),
            SAMPLE.replace("POST", "GET"),
        ] {
            assert!(form(&src, &u).is_none())
        }
    }
    #[test]
    fn identifies_widgets_not_mentions() {
        let u = web("https://example.org/", None).unwrap();
        assert_eq!(
            provider("<div class='a cf-turnstile b'></div>", &u, false),
            Some("Cloudflare Turnstile")
        );
        assert_eq!(
            provider("<div class='h-captcha'></div>", &u, false),
            Some("hCaptcha")
        );
        assert_eq!(
            provider("<div class='g-recaptcha'></div>", &u, false),
            Some("reCAPTCHA")
        );
        assert_eq!(
            provider("<p>g-recaptcha and cf-turnstile</p>", &u, false),
            None
        );
        assert_eq!(provider("", &u, true), Some("Cloudflare"));
    }
}

#[test]
fn manual_questions() {
    let u = Url::parse("https://example.org/check").unwrap();
    let f=form("<form method=post>Choose?<input type=radio name=captcha value=a>One<input type=radio name=captcha value=b>Two</form>",&u).unwrap();
    assert_eq!(f.answer("2".into()).as_deref(), Some("b"));
    assert!(f.answer("3".into()).is_none());
    assert!(f.answer("0".into()).is_none());
    assert!(form("<form method=post>Question?<input name=captcha></form>", &u).is_some());
    assert!(
        form(
            "<form method=post>Question?<input name=captcha><input type=password></form>",
            &u
        )
        .is_none()
    );
    assert!(form("<form method=post>Question?<img src='https://else.example/a'><input name=captcha></form>",&u).is_none());
}

#[test]
fn dynamic_captcha_requires_loader_and_mount() {
    let url = Url::parse("https://site.test/").unwrap();
    for (script, expected) in [
        (
            "https://challenges.cloudflare.com/turnstile/v0/api.js",
            "Cloudflare Turnstile",
        ),
        ("https://js.hcaptcha.com/1/api.js", "hCaptcha"),
        ("https://www.google.com/recaptcha/api.js", "reCAPTCHA"),
    ] {
        let source = format!("<script src='{script}?render=explicit'></script>");
        assert!(provider(&source, &url, false).is_none());
        let full = format!("{source}<div data-sitekey='public'></div>");
        assert_eq!(provider(&full, &url, false), Some(expected));
        assert!(provider(&full.replace(".com/", ".com.test/"), &url, false).is_none());
    }
}
