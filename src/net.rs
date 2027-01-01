//! Shared HTTP transport. Each subresource kind has its own access and size policy.
mod frames;
mod index;
pub mod photos;
mod styles;
mod verify;
use crate::engine::PageStyles;
use crate::{engine::Document, script::Program};
use std::{
    ffi::c_void,
    io,
    ptr::{null, null_mut},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use url::{Position, Url};
use windows_sys::{
    Win32::{
        Networking::WinHttp::*,
        UI::WindowsAndMessaging::{PostMessageW, WM_APP},
    },
    core::w,
};

pub const READY: u32 = WM_APP + 1;
mod compatibility;
pub const COMPAT: &str = "Interactive";
pub const HOME: &str = "rustotube:home";
pub const GUIDE: &str = "rustotube:guide";
pub const MAX_URL: usize = 8192;
const MAX_BODY: usize = 4 * 1024 * 1024;
const INVALID: &str = "Проверьте адрес. Поддерживаются только HTTP и HTTPS без логина и пароля.";
type Result<T> = std::result::Result<T, String>;

pub(crate) fn web(s: &str, base: Option<&Url>) -> Result<Url> {
    if s.len() > MAX_URL || s.chars().any(char::is_control) {
        return Err(INVALID.into());
    }
    let u = Url::options()
        .base_url(base)
        .parse(s)
        .map_err(|_| INVALID)?;
    if !matches!(u.scheme(), "http" | "https")
        || u.host().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.as_str().len() > MAX_URL
        || u.port() == Some(0)
    {
        return Err(INVALID.into());
    }
    Ok(u)
}

pub fn resolve(base: &str, href: &str) -> Option<String> {
    if base.split('#').next() == Some(GUIDE) && href.starts_with('#') && href.len() <= 256 {
        return Some(format!("{GUIDE}{href}"));
    }
    let u = Url::parse(base).ok()?;
    let target = web(href.trim(), Some(&u)).ok()?;
    result_target(target).map(Into::into)
}
// DuckDuckGo Lite returns a script-driven redirect. Only unwrap a real
// result endpoint, once, and re-apply the normal destination policy.
fn result_target(url: Url) -> Option<Url> {
    if url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.domain(),
            Some(
                "duckduckgo.com"
                    | "www.duckduckgo.com"
                    | "lite.duckduckgo.com"
                    | "html.duckduckgo.com"
            )
        )
        && matches!(url.path(), "/l" | "/l/")
        && let Some((_, dest)) = url.query_pairs().find(|(key, _)| key == "uddg")
    {
        return web(&dest, None).ok();
    }
    Some(url)
}
#[test]
fn search_destination_is_validated_and_decoded_once() {
    let base = "https://lite.duckduckgo.com/lite/?q=hello";
    let link =
        "//duckduckgo.com/l/?uddg=https%3A%2F%2Fsite.test%2Fa%2520b%3Fx%3D1%26y%3D2%23here&rut=x";
    assert_eq!(
        resolve(base, link).as_deref(),
        Some("https://site.test/a%20b?x=1&y=2#here")
    );
    for bad in [
        "javascript:alert(1)",
        "file:///x",
        "https://x@site.test/",
        "https://site.test/%0a",
        "//site.test/",
    ] {
        assert!(resolve(base, &format!("//duckduckgo.com/l/?uddg={bad}")).is_none());
    }
    assert_eq!(
        address(&link[2..]).unwrap(),
        "https://site.test/a%20b?x=1&y=2#here"
    );
    let other = "https://fake.test/l/?uddg=https://site.test/";
    assert_eq!(resolve(base, other).as_deref(), Some(other));
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Provider {
    Google,
    Duck,
    #[default]
    Lite,
}
impl Provider {
    pub const ALL: [Self; 3] = [Self::Google, Self::Duck, Self::Lite];
    pub fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Duck => "DuckDuckGo",
            Self::Lite => "DuckDuckGo Lite",
        }
    }
    fn endpoint(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search",
            Self::Duck => "https://html.duckduckgo.com/html/",
            Self::Lite => "https://lite.duckduckgo.com/lite/",
        }
    }
}
#[cfg(test)]
pub fn address(input: &str) -> Result<String> {
    destination(input, Provider::Lite, &mut false)
}
pub fn destination(input: &str, provider: Provider, query: &mut bool) -> Result<String> {
    *query = false;
    let s = input.trim();
    if s.len() > MAX_URL || s.chars().any(char::is_control) {
        return Err(INVALID.into());
    }
    if matches!(s, HOME | GUIDE) || s.is_empty() || s.starts_with("rustotube:guide#") {
        return Ok(if s.is_empty() { HOME } else { s }.into());
    }
    if matches!(s, "yt" | "ютуб" | "youtube") {
        return Ok("https://www.youtube.com/".into());
    }
    if let Some(q) = s
        .strip_prefix("yt ")
        .or_else(|| s.strip_prefix("ютуб "))
        .or_else(|| s.strip_prefix("youtube "))
    {
        *query = true;
        return web(&crate::engine::youtube::search(q.trim()), None).map(Into::into);
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or_default();
    let bare_host = if host.starts_with('[') {
        host.split_once(']').map_or(host, |(ip, _)| &ip[1..])
    } else {
        host.split(':').next().unwrap_or_default()
    };
    let local = bare_host.eq_ignore_ascii_case("localhost")
        || bare_host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let numeric_port = host
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    if host.contains(':') && !numeric_port && !host.starts_with('[') {
        return result_target(web(s, None)?)
            .map(Into::into)
            .ok_or_else(|| INVALID.into());
    }
    if !s.contains(char::is_whitespace)
        && (local || host.contains('.') || host.starts_with('[') || numeric_port)
    {
        let scheme = if local { "http" } else { "https" };
        return result_target(web(&format!("{scheme}://{s}"), None)?)
            .map(Into::into)
            .ok_or_else(|| INVALID.into());
    }
    *query = true;
    let mut search = Url::parse(provider.endpoint()).unwrap();
    search.query_pairs_mut().append_pair("q", s);
    web(search.as_str(), None).map(Into::into)
}

use crate::engine::youtube::comments;
pub enum Resource {
    Comments(Option<comments::Batch>),
    Refresh(Option<Box<Document>>, Box<Program>),
    Page(Box<Document>, Option<Box<Program>>),
    Media(&'static str),
}
pub type Response = Result<(String, Resource)>;
fn media_type(t: &str) -> Option<&'static str> {
    Some(match t {
        "video/mp4" | "video/x-m4v" => "video/mp4",
        "video/webm" => "video/webm",
        "video/quicktime" => "video/quicktime",
        "audio/mp4" | "audio/x-m4a" => "audio/mp4",
        "audio/mpeg" | "audio/mp3" => "audio/mpeg",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "audio/wav",
        "audio/aac" => "audio/aac",
        "audio/flac" | "audio/x-flac" => "audio/flac",
        _ => return None,
    })
}
// One worker, one pending navigation, one result. Replace stale work, never queue pages.
enum Task {
    Comments(comments::Cursor),
    Navigate(String, bool, i32),
    Click(Box<Program>),
    Verify(String, Option<String>, i32),
}
#[derive(Default)]
pub struct Loader {
    epoch: AtomicU64,
    pending: Mutex<Option<(u64, Task)>>,
    wake: Condvar,
    result: Mutex<Option<Response>>,
}
impl Loader {
    pub fn start(hwnd: isize) -> io::Result<Arc<Self>> {
        let loader = Arc::new(Self::default());
        let worker = loader.clone();
        std::thread::Builder::new()
            .name("http".into())
            .spawn(move || {
                // Session handles stay on this worker. Only the immediately following explicit
                // submission may use the jar; expiry is enforced even while idle.
                let mut manual: Option<verify::Pending> = None;
                let mut generation = 0u64;
                loop {
                    let (id, task) = {
                        let mut pending = worker.pending.lock().unwrap();
                        while pending.is_none() {
                            pending = if let Some(form) = &manual {
                                let (guard, result) =
                                    worker.wake.wait_timeout(pending, form.remaining()).unwrap();
                                if result.timed_out() {
                                    manual = None;
                                }
                                guard
                            } else {
                                worker.wake.wait(pending).unwrap()
                            };
                        }
                        pending.take().unwrap()
                    };
                    if id != generation.wrapping_add(1)
                        || !matches!(task, Task::Verify(_, Some(_), _))
                    {
                        manual = None;
                    }
                    generation = id;
                    let cancelled = || worker.epoch.load(Ordering::Acquire) != id;
                    let response = match task {
                        Task::Comments(cursor) => Ok((
                            String::new(),
                            Resource::Comments(load_comments(cursor, cancelled)),
                        )),
                        Task::Verify(url, answer, width) => {
                            verify::run(&url, answer, &mut manual, width, cancelled)
                        }
                        Task::Navigate(s, js, width) => navigate(&s, js, width, cancelled),
                        Task::Click(mut program) => {
                            let url = program.url.to_string();
                            let doc = program.update(cancelled).then(|| {
                                let mut d = render(
                                    &program.source,
                                    &program.url,
                                    Some(&program),
                                    &program.styles,
                                );
                                photos::prepare(&mut d, &program.url, None, &program.source);
                                Box::new(d)
                            });
                            Ok((url, Resource::Refresh(doc, program)))
                        }
                    };
                    let mut slot = worker.result.lock().unwrap();
                    if worker.epoch.load(Ordering::Acquire) == id {
                        *slot = Some(response);
                        // No pointers in messages: the UI owns all window state.
                        unsafe {
                            PostMessageW(hwnd as _, READY, 0, 0);
                        }
                    }
                }
            })?;
        Ok(loader)
    }
    pub fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.pending.lock().unwrap().take();
        self.result.lock().unwrap().take();
    }
    pub fn load(&self, s: &str, js: bool, width: i32) {
        self.submit(Task::Navigate(s.into(), js, width))
    }
    pub fn verify(&self, url: &str, answer: Option<String>, width: i32) {
        self.submit(Task::Verify(url.into(), answer, width))
    }
    pub fn comments(&self, cursor: comments::Cursor) {
        self.submit(Task::Comments(cursor))
    }
    pub fn click(&self, p: Box<Program>) {
        self.submit(Task::Click(p))
    }
    fn submit(&self, task: Task) {
        self.cancel();
        *self.pending.lock().unwrap() = Some((self.epoch.load(Ordering::Acquire), task));
        self.wake.notify_one();
    }
    pub fn take(&self) -> Option<Response> {
        self.result.lock().unwrap().take()
    }
}

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
impl Handle {
    fn new(h: *mut c_void) -> Result<Self> {
        if h.is_null() {
            Err(error())
        } else {
            Ok(Self(h))
        }
    }
    fn set(&self, option: u32, value: u32) -> Result<()> {
        check(unsafe { WinHttpSetOption(self.0, option, (&value as *const u32).cast(), 4) })
    }
    // An unknown policy is more restrictive than a missing policy. Skip JS on
    // any CSP rather than attempting to emulate nonces and hash policies.
    fn allows_scripts(&self) -> bool {
        self.absent(w!("Content-Security-Policy"))
    }
    fn absent(&self, name: *const u16) -> bool {
        let mut n = 0;
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                WINHTTP_QUERY_CUSTOM,
                name,
                null_mut(),
                &mut n,
                null_mut(),
            ) == 0
                && windows_sys::Win32::Foundation::GetLastError() == ERROR_WINHTTP_HEADER_NOT_FOUND
        }
    }
    fn header(&self, id: u32) -> Option<String> {
        self.query(id, null())
    }
    fn query(&self, id: u32, name: *const u16) -> Option<String> {
        let mut buf = [0u16; MAX_URL + 1];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let ok = unsafe {
            WinHttpQueryHeaders(
                self.0,
                id,
                name,
                buf.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            )
        };
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..size as usize / 2]))
    }
}
fn error() -> String {
    format!(
        "Не удалось загрузить страницу. Ошибка Windows: {}",
        io::Error::last_os_error()
    )
}
fn check(ok: i32) -> Result<()> {
    if ok == 0 { Err(error()) } else { Ok(()) }
}
fn redirect(from: &Url, location: &str) -> Result<Url> {
    let next = web(location, Some(from))?;
    if from.scheme() == "https" && next.scheme() == "http" {
        return Err("Переход с HTTPS на незащищённый HTTP заблокирован.".into());
    }
    Ok(next)
}
// Handles are closed in request -> connection -> session order.
struct Request {
    req: Handle,
    _connection: Handle,
    _session: Option<Handle>,
    url: Url,
    status: String,
    mime: String,
}
enum Fetch<'a> {
    Agent,
    AgentPost(&'a [u8]),
    Page,
    Script,
    Css(&'a Handle),
    Media(u64),
    Caption,
    Verify(&'a Handle, Option<&'a [u8]>),
    Player(&'a [u8]),
    Photo(&'a Handle),
}
fn session(timeout: i32) -> Result<Handle> {
    // All handles are synchronous and thread-local; all buffers live through the calls.
    let session = unsafe {
        Handle::new(WinHttpOpen(
            w!("Rustotube/0.13"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?
    };
    check(unsafe {
        if timeout > 0 {
            WinHttpSetTimeouts(session.0, 1200, timeout, timeout, timeout)
        } else {
            WinHttpSetTimeouts(session.0, 4000, 5000, 5000, 8000)
        }
    })?;
    session.set(
        WINHTTP_OPTION_SECURE_PROTOCOLS,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    )?;
    Ok(session)
}
pub(crate) fn video_cdn(u: &Url) -> bool {
    u.scheme() == "https"
        && u.port().is_none()
        && u.domain().is_some_and(|d| d.ends_with(".googlevideo.com"))
        && u.path() == "/videoplayback"
        && u.fragment().is_none()
        && u.username().is_empty()
        && u.password().is_none()
}
fn request(mut url: Url, kind: Fetch<'_>, active: impl Fn() -> Result<()>) -> Result<Request> {
    let owned = match kind {
        Fetch::Photo(_) | Fetch::Css(_) | Fetch::Verify(..) => None,
        Fetch::Script => Some(session(1500)?),
        _ => Some(session(0)?),
    };
    let session = match kind {
        Fetch::Photo(h) | Fetch::Css(h) | Fetch::Verify(h, _) => h,
        _ => owned.as_ref().unwrap(),
    };
    for _ in 0..=5 {
        active()?;
        let host = crate::wide(url.host_str().ok_or(INVALID)?);
        let path = crate::wide(&url[Position::BeforePath..Position::AfterQuery]);
        let tls = if url.scheme() == "https" {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let connection = unsafe {
            Handle::new(WinHttpConnect(
                session.0,
                host.as_ptr(),
                url.port_or_known_default().ok_or(INVALID)?,
                0,
            ))?
        };
        let req = unsafe {
            Handle::new(WinHttpOpenRequest(
                connection.0,
                if matches!(
                    kind,
                    Fetch::Player(_) | Fetch::Verify(_, Some(_)) | Fetch::AgentPost(_)
                ) {
                    w!("POST")
                } else {
                    w!("GET")
                },
                path.as_ptr(),
                null(),
                null(),
                null(),
                tls | WINHTTP_FLAG_ESCAPE_DISABLE,
            ))?
        };
        req.set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_AUTHENTICATION
                | if matches!(kind, Fetch::Verify(..)) {
                    0
                } else {
                    WINHTTP_DISABLE_COOKIES
                },
        )?;
        let headers = if let Fetch::Media(start) = kind {
            let end = if video_cdn(&url) {
                let size = url
                    .query_pairs()
                    .find(|(k, _)| k == "clen")
                    .and_then(|(_, n)| n.parse::<u64>().ok())
                    .filter(|n| *n > start)
                    .unwrap_or(u64::MAX);
                (start + 1024 * 1024 - 1).min(size - 1).to_string()
            } else {
                String::new()
            };
            crate::wide(&format!(
                "Accept: audio/*, video/*\r\nRange: bytes={start}-{end}\r\nAccept-Encoding: identity\r\n"
            ))
        } else {
            req.set(
                WINHTTP_OPTION_DECOMPRESSION,
                WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
            )?;
            if matches!(kind, Fetch::Player(_)) {
                crate::wide("Content-Type: application/json\r\nAccept: application/json\r\n")
            } else if matches!(kind, Fetch::Verify(_, Some(_)) | Fetch::AgentPost(_)) {
                crate::wide(&format!(
                    "Content-Type: application/x-www-form-urlencoded\r\nOrigin: {}\r\nAccept: text/html\r\n",
                    url.origin().ascii_serialization()
                ))
            } else if matches!(kind, Fetch::Photo(_)) {
                crate::wide(
                    "Accept: image/jpeg, image/png, image/webp, image/gif, image/svg+xml\r\n",
                )
            } else if matches!(kind, Fetch::Css(_)) {
                crate::wide("Accept: text/css\r\n")
            } else if matches!(kind, Fetch::Caption) {
                crate::wide("Accept: text/vtt, text/plain\r\n")
            } else if matches!(kind, Fetch::Script) {
                crate::wide("Accept: text/javascript, application/javascript\r\n")
            } else {
                crate::wide(
                    "Accept: text/html, text/plain;q=0.9, application/xhtml+xml;q=0.8, video/*;q=0.7, audio/*;q=0.7\r\n",
                )
            }
        };
        let (body, len) = match kind {
            Fetch::Player(data) | Fetch::AgentPost(data) | Fetch::Verify(_, Some(data)) => {
                (data.as_ptr().cast(), data.len() as u32)
            }
            _ => (null(), 0),
        };
        unsafe {
            check(WinHttpSendRequest(
                req.0,
                headers.as_ptr(),
                u32::MAX,
                body,
                len,
                len,
                0,
            ))?;
            check(WinHttpReceiveResponse(req.0, null_mut()))?;
        }
        let status = req
            .header(WINHTTP_QUERY_STATUS_CODE)
            .ok_or("Нет статуса HTTP.")?;
        if !matches!(kind, Fetch::Verify(..))
            && matches!(status.as_str(), "301" | "302" | "303" | "307" | "308")
        {
            if matches!(
                kind,
                Fetch::Agent
                    | Fetch::AgentPost(_)
                    | Fetch::Script
                    | Fetch::Photo(_)
                    | Fetch::Css(_)
                    | Fetch::Caption
                    | Fetch::Player(_)
            ) {
                return Err(INVALID.into());
            }
            let next = redirect(
                &url,
                &req.header(WINHTTP_QUERY_LOCATION)
                    .ok_or("Нет адреса для перенаправления.")?,
            )?;
            if matches!(kind, Fetch::Media(_)) && !(video_cdn(&url) && video_cdn(&next)) {
                return Err(INVALID.into());
            }
            if matches!(kind, Fetch::Page) && google_account(&next) {
                return Ok(Request {
                    req,
                    _connection: connection,
                    _session: owned,
                    url: next,
                    status,
                    mime: String::new(),
                });
            }
            url = next;
            continue;
        }
        let mime = req
            .header(WINHTTP_QUERY_CONTENT_TYPE)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mime = mime.split(';').next().unwrap_or_default().trim().to_owned();
        return Ok(Request {
            req,
            _connection: connection,
            _session: owned,
            url,
            status,
            mime,
        });
    }
    Err("Слишком много перенаправлений.".into())
}
fn read_body(req: &Handle, limit: usize, active: impl Fn() -> Result<()>) -> Result<Vec<u8>> {
    let expected = req
        .header(WINHTTP_QUERY_CONTENT_LENGTH)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        .min(limit);
    let mut body = Vec::with_capacity(expected);
    let mut chunk = [0u8; 16384];
    loop {
        active()?;
        let mut n = 0;
        check(unsafe {
            WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n)
        })?;
        if n == 0 {
            break;
        }
        if body.len() + n as usize > limit {
            return Err(if limit == MAX_BODY {
                "Страница превышает лимит в 4 МиБ.".into()
            } else if limit == photos::MAX_BYTES {
                "Изображение превышает лимит в 3 МиБ.".into()
            } else {
                "Скрипт слишком большой".into()
            });
        }
        if body.len() + n as usize > body.capacity() {
            let next = (body.capacity() * 2)
                .max(body.len() + n as usize)
                .min(limit);
            body.reserve_exact(next - body.len());
        }
        body.extend_from_slice(&chunk[..n as usize]);
    }
    Ok(body)
}
// Read only, anonymous and pinned to the YouTube JSON endpoint. No replay on redirect.
fn load_comments(
    cursor: comments::Cursor,
    cancelled: impl Fn() -> bool,
) -> Option<comments::Batch> {
    let active = || {
        if cancelled() {
            Err(String::new())
        } else {
            Ok(())
        }
    };
    let endpoint = web(
        "https://www.youtube.com/youtubei/v1/next?prettyPrint=false",
        None,
    )
    .ok()?;
    let reply = request(endpoint, Fetch::Player(cursor.body().as_bytes()), active).ok()?;
    if reply.status != "200" || reply.mime != "application/json" {
        return None;
    }
    let raw = read_body(&reply.req, 1024 * 1024, active).ok()?;
    comments::parse(&raw)
}
// Only the media worker can request a player response. Never forward a POST on redirect.
pub(crate) fn youtube_player(id: &str) -> Result<serde_json::Value> {
    let data = serde_json::json!({"context":{"client":{"clientName":"IOS","clientVersion":"21.02.3","deviceModel":"iPhone16,2","osName":"iPhone","osVersion":"18.3.2.22D82","hl":"en"}},"videoId":id}).to_string();
    let url = web(
        "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
        None,
    )?;
    let r = request(url, Fetch::Player(data.as_bytes()), || Ok(()))?;
    if r.status != "200" || r.mime != "application/json" {
        return Err(format!("YouTube: плеер недоступен (HTTP {}).", r.status));
    }
    let body = read_body(&r.req, 512 * 1024, || Ok(()))
        .map_err(|_| "Не удалось прочитать ответ YouTube.")?;
    serde_json::from_slice(&body).map_err(|_| "Неверный ответ YouTube.".into())
}
pub(crate) fn caption_url(u: &Url) -> bool {
    u.origin().ascii_serialization() == "https://www.youtube.com"
        && u.path() == "/api/timedtext"
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
        && u.as_str().len() <= MAX_URL
}
pub(crate) fn caption(u: Url) -> Option<String> {
    if !caption_url(&u) {
        return None;
    }
    let r = request(u, Fetch::Caption, || Ok(())).ok()?;
    if r.status != "200"
        || !matches!(
            r.mime.as_str(),
            "text/vtt" | "text/plain" | "application/octet-stream"
        )
    {
        return None;
    }
    String::from_utf8(read_body(&r.req, crate::media::captions::MAX, || Ok(())).ok()?).ok()
}
fn external_script(
    src: Url,
    limit: usize,
    active: impl Fn() -> Result<()> + Copy,
) -> Option<String> {
    let response = request(src, Fetch::Script, active).ok()?;
    if response.status != "200"
        || !matches!(
            response.mime.as_str(),
            "text/javascript"
                | "application/javascript"
                | "application/ecmascript"
                | "text/ecmascript"
        )
    {
        return None;
    }
    String::from_utf8(read_body(&response.req, limit, active).ok()?).ok()
}
#[cfg(test)]
fn fetch(s: &str, cancelled: impl Fn() -> bool) -> Response {
    navigate(s, false, 1280, cancelled)
}
// The native loader must not consume single-use sign-in redirects or render a
// partial account form. This applies only to top-level interactive navigation.
pub fn google_account(url: &Url) -> bool {
    url.scheme() == "https"
        && url.domain() == Some("accounts.google.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}
// Never issue a speculative native GET for a Steam sign-in step: it can
// contain one-use state and still render an otherwise readable footer.
pub(crate) fn steam_login(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.domain(),
            Some(
                "steamcommunity.com"
                    | "www.steamcommunity.com"
                    | "store.steampowered.com"
                    | "login.steampowered.com"
            )
        )
        && matches!(
            url.path().split('/').nth(1),
            Some("oauth" | "openid" | "login")
        )
}
fn steam_entry(url: Url) -> Response {
    let mut doc = Document::message(
        "Steam",
        "Для входа откройте официальную страницу Steam в интерактивном режиме.",
    );
    doc.widget = Some(COMPAT.into());
    Ok((url.into(), Resource::page(doc, None)))
}
// The FACEIT home route is an app shell. Avoid downloading and parsing it
// twice before the interactive view starts. Keep unrelated paths native.
fn faceit_home(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.domain(), Some("www.faceit.com" | "faceit.com"))
        && matches!(url.path().trim_end_matches('/'), "" | "/en" | "/ru")
}
#[test]
fn faceit_home_only_skips_the_redundant_native_load() {
    for path in [
        "https://www.faceit.com/en",
        "https://faceit.com/ru/",
        "https://www.faceit.com/",
    ] {
        assert!(faceit_home(&Url::parse(path).unwrap()));
    }
    for path in [
        "http://faceit.com/en",
        "https://www.faceit.com:8080/en",
        "https://faceit.com.example.org/en",
        "https://faceit.com/manual.pdf",
    ] {
        assert!(!faceit_home(&Url::parse(path).unwrap()));
    }
}
fn navigate(s: &str, js: bool, width: i32, cancelled: impl Fn() -> bool) -> Response {
    let url = web(s, None)?;
    if js && faceit_home(&url) {
        let mut doc = Document::message(
            "FACEIT",
            "Для FACEIT нужен интерактивный режим. Для постоянного входа выберите «Открыть с профилем сайта» в меню браузера.",
        );
        doc.widget = Some(COMPAT.into());
        return Ok((url.into(), Resource::page(doc, None)));
    }
    if steam_login(&url) {
        return steam_entry(url);
    }
    let start = Instant::now();
    let active = || {
        if cancelled() || start.elapsed() > Duration::from_secs(25) {
            Err("Время ожидания истекло.".to_string())
        } else {
            Ok(())
        }
    };
    let response = request(url, Fetch::Page, active)?;
    if steam_login(&response.url) {
        return steam_entry(response.url);
    }
    if google_account(&response.url) {
        return Ok((
            response.url.into(),
            Resource::page(Document::message("Google", "Открываем форму входа…"), None),
        ));
    }
    display(response, js, width, active)
}
fn display(
    response: Request,
    js: bool,
    width: i32,
    active: impl Fn() -> Result<()> + Copy,
) -> Response {
    let Request {
        req,
        url,
        status,
        mime,
        ..
    } = &response;
    if status == "200"
        && let Some(kind) = media_type(mime)
    {
        return Ok((url.to_string(), Resource::Media(kind)));
    }
    if status == "200" && photos::supported(mime) {
        let mut doc = Document::photo(url.as_str());
        doc.title = url
            .path_segments()
            .and_then(|mut p| p.next_back())
            .unwrap_or("Фото")
            .chars()
            .take(120)
            .collect();
        doc.pictures[0].encoded = Some(read_body(req, photos::MAX_BYTES, active)?);
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    let plain = match mime.split(';').next().unwrap_or_default().trim() {
        "text/html" | "application/xhtml+xml" => false,
        "text/plain" | "application/json" | "text/markdown" | "" => true,
        _ => return Err("Этот тип файла не поддерживается. Откройте HTML или текст.".into()),
    };
    let body = read_body(req, MAX_BODY, active)?;
    if body.is_empty() {
        return Err(format!("Сервер не вернул содержимое (HTTP {status})."));
    }
    let source = std::str::from_utf8(&body)
        .map_err(|_| "Поддерживается только кодировка UTF-8.")?
        .trim_start_matches('\u{feff}');
    if !plain && google_shell(url, source) {
        let mut doc = Document::message(
            "Поиск Google",
            "Сервер запросил JavaScript. Откройте результаты во временной панели или выберите DuckDuckGo Lite в адресной строке.",
        );
        doc.widget = Some("Google".into());
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    let widget = if plain {
        None
    } else {
        verify::provider(
            source,
            url,
            req.query(WINHTTP_QUERY_CUSTOM, w!("cf-mitigated"))
                .is_some_and(|s| s.eq_ignore_ascii_case("challenge")),
        )
    };
    if let Some(name) = widget
        && verify::interstitial(source, url, status, name)
    {
        let mut doc = Document::message(
            &format!("Проверка · {name}"),
            &format!(
                "{} запрашивает интерактивную проверку. На сайтах HTTPS можно открыть исходную страницу во временной панели WebView2. Завершите проверку и отправьте форму в самой панели. После закрытия сеанс не сохраняется.",
                url.host_str().unwrap_or_default()
            ),
        );
        doc.widget = Some(name.to_owned());
        doc.retry();
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    if !plain && widget.is_none() && verify::offered(req, source, url) {
        return Ok((
            url.to_string(),
            Resource::page(
                Document::verification(url.host_str().unwrap_or_default()),
                None,
            ),
        ));
    }
    if widget.is_none()
        && !plain
        && status == "200"
        && let Some(mut doc) = crate::engine::showcase::page(url, source, width)
    {
        photos::prepare(&mut doc, url, Some(req), source);
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    if widget.is_none()
        && !plain
        && status == "200"
        && let Some(doc) = crate::engine::lite::page(url, source, width)
    {
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    if widget.is_none()
        && !plain
        && let Some(mut doc) = crate::engine::youtube::page(url, source, status)
    {
        photos::prepare(&mut doc, url, Some(req), source);
        return Ok((url.to_string(), Resource::page(doc, None)));
    }
    let wiki = !plain
        && status == "200"
        && url.domain().is_some_and(|h| h.ends_with(".wikipedia.org"))
        && source.contains("skin-vector");
    let styles = if plain {
        PageStyles::default()
    } else {
        styles::collect(source, url, req, width, wiki, active)
    };
    let script_start = Instant::now();
    let scripts_active = || {
        active()?;
        if script_start.elapsed() > Duration::from_secs(3) {
            Err("Тайм-аут JavaScript".into())
        } else {
            Ok(())
        }
    };
    let mut program = if !plain
        && !wiki
        && js
        && status == "200"
        && req.allows_scripts()
        && source.len() <= crate::isolation::MIB
        && crate::script::policy_ok(source)
    {
        let children = frames::collect(source, url, scripts_active);
        Program::prepare(
            source,
            url,
            |src, max| {
                if crate::ubo::blocked(url, &src, "script") {
                    return None;
                }
                external_script(src, max, scripts_active)
            },
            children,
            || scripts_active().is_err(),
        )
    } else {
        None
    };
    active()?;
    let mut doc = if plain {
        Document::plain(source)
    } else {
        render(source, url, program.as_deref(), &styles)
    };
    if js
        && !plain
        && widget.is_none()
        && status == "200"
        && compatibility::needed(url, source, &doc)
    {
        // Do not retain an idle QuickJS child or start fetching native images behind the panel.
        let mut page = Document::message(
            if doc.title.is_empty() {
                url.host_str().unwrap_or_default()
            } else {
                &doc.title
            },
            "Для этой страницы нужен интерактивный режим. Откройте её во временном профиле внутри вкладки.",
        );
        page.widget = Some(COMPAT.into());
        return Ok((url.to_string(), Resource::page(page, None)));
    }
    photos::prepare(&mut doc, url, Some(req), source);
    if let Some(p) = program.as_mut() {
        p.styles = styles;
        p.widget = widget;
    }
    doc.widget = widget.map(String::from);
    if status != "200" {
        doc.title = format!("HTTP {status} · {}", doc.title)
    }
    Ok((url.to_string(), Resource::page(doc, program)))
}
fn google_shell(url: &Url, html: &str) -> bool {
    url.origin().ascii_serialization() == "https://www.google.com"
        && url.path() == "/search"
        && url.query_pairs().any(|(k, _)| k == "q")
        && html.contains("/httpservice/retry/enablejs")
}
#[test]
fn search_panel_requires_google_and_js_interstitial() {
    let shell = "/httpservice/retry/enablejs";
    let target = Url::parse("https://www.google.com/search?q=rust").unwrap();
    assert!(google_shell(&target, shell));
    assert!(!google_shell(&target, "results"));
    assert!(!google_shell(
        &Url::parse("https://www.google.com.example.org/search?q=rust").unwrap(),
        shell
    ));
}
impl Resource {
    fn page(doc: Document, program: Option<Box<Program>>) -> Self {
        Self::Page(Box::new(doc), program)
    }
}
fn render(source: &str, url: &Url, program: Option<&Program>, styles: &PageStyles) -> Document {
    let snapshot = program.map(|p| &p.main.snapshot);
    let html = snapshot
        .as_ref()
        .map(|s| s.html.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(source);
    let sources = crate::media::discover::scan(source, url, snapshot);
    let mut doc = Document::web(html, &sources, styles);
    if let Some(form) = doc.form.as_mut() {
        if let Ok(dest) = web(&form.action, Some(url))
            && dest.origin() == url.origin()
        {
            form.action = dest.to_string()
        } else {
            doc.form = None
        }
    }
    if let Some(page) = snapshot {
        photos::restrict_snapshot(&mut doc, source);
        doc.title = page.title.clone();
    }
    if let Some(p) = program {
        doc.widget = p.widget.map(String::from);
        for (i, (url, child)) in p.frames.iter().enumerate() {
            doc.frame(url, &child.snapshot.html, i + 1);
        }
    }
    doc
}

// Seek on demand via Range; neither the browser nor the worker downloads to disk.
pub struct Remote {
    request: Request,
    pub length: u64,
    offset: u64,
    end: u64,
    prefix: Vec<u8>,
    tail: Vec<u8>,
}
// WinHTTP synchronous request handles are not thread-affine. COM calls are serialized by Mutex.
unsafe impl Send for Remote {}
impl Remote {
    fn open(s: &str, offset: u64) -> Result<Self> {
        let r = request(web(s, None)?, Fetch::Media(offset), || Ok(()))?;
        if media_type(&r.mime).is_none() {
            return Err(format!("Сервер не вернул медиа (HTTP {}).", r.status));
        }
        let (length, end) = match r.status.as_str() {
            "200" if offset == 0 => r
                .req
                .header(WINHTTP_QUERY_CONTENT_LENGTH)
                .and_then(|n| n.parse().ok())
                .map(|n| (n, n)),
            "206" => r
                .req
                .header(WINHTTP_QUERY_CONTENT_RANGE)
                .and_then(|s| parse_range(&s, offset)),
            _ => None,
        }
        .filter(|(n, _)| *n > offset && *n <= 128 * 1024 * 1024 * 1024)
        .ok_or("Нужен файл известной длины и поддержка Range.")?;
        Ok(Self {
            request: r,
            length,
            offset,
            end,
            prefix: Vec::new(),
            tail: Vec::new(),
        })
    }
    pub fn connect(s: &str, mime: &str) -> Result<Self> {
        let mut r = Self::open(s, 0)?;
        if media_type(&r.request.mime) != Some(mime) {
            return Err(INVALID.into());
        }
        if video_cdn(&r.request.url) && mime.ends_with("/mp4") {
            let mut scratch = [0u8; 16384];
            while r.prefix.len() < 65536 && (r.prefix.len() as u64) < r.length {
                if r.read_at(r.prefix.len() as u64, &mut scratch)? == 0 {
                    break;
                }
            }
            r.tail = index::trailer(&r.prefix, r.length).unwrap_or_default();
        }
        Ok(r)
    }
    pub fn trailer(&self) -> u64 {
        self.tail.len() as u64
    }
    pub fn read_at(&mut self, position: u64, buf: &mut [u8]) -> Result<usize> {
        if position >= self.length && position < self.length + self.trailer() {
            let at = (position - self.length) as usize;
            let n = buf.len().min(self.tail.len() - at);
            buf[..n].copy_from_slice(&self.tail[at..at + n]);
            return Ok(n);
        }
        if position >= self.length || buf.is_empty() {
            return Ok(0);
        }
        // The resolver probes the same initial bytes several times. Reuse at most
        // 64 KiB, not the full media file, across those probes and subsequent seeks.
        if position < self.prefix.len() as u64 {
            let bytes = &self.prefix[position as usize..];
            let n = bytes.len().min(buf.len());
            buf[..n].copy_from_slice(&bytes[..n]);
            return Ok(n);
        }
        // Retry the uncommitted bytes only. Reuse neither a failed response nor its cursor.
        for attempt in 0..=2 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(120 * attempt));
            }
            match self.read_chunk(position, buf, attempt != 0) {
                Err(e) if attempt < 2 && e != INVALID => continue,
                result => return result,
            }
        }
        unreachable!()
    }
    fn read_chunk(&mut self, position: u64, buf: &mut [u8], reconnect: bool) -> Result<usize> {
        if reconnect || self.offset != position || self.offset == self.end {
            let mut next = Self::open(self.request.url.as_str(), position)?;
            if next.length != self.length || next.request.mime != self.request.mime {
                return Err(INVALID.into());
            }
            next.tail = std::mem::take(&mut self.tail);
            next.prefix = std::mem::take(&mut self.prefix);
            *self = next;
        }
        let count = buf.len().min(64 * 1024).min((self.end - position) as usize);
        let mut n = 0;
        check(unsafe {
            WinHttpReadData(
                self.request.req.0,
                buf.as_mut_ptr().cast(),
                count as u32,
                &mut n,
            )
        })?;
        if n == 0 {
            return Err("Неожиданный конец потока".into());
        }
        let prefix_limit = if self.trailer() != 0 { 262144 } else { 65536 };
        if position == self.prefix.len() as u64 && self.prefix.len() < prefix_limit {
            self.prefix
                .extend_from_slice(&buf[..(n as usize).min(prefix_limit - self.prefix.len())]);
        }
        self.offset += n as u64;
        Ok(n as usize)
    }
}
fn parse_range(value: &str, offset: u64) -> Option<(u64, u64)> {
    let (bounds, len) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (a, b) = bounds.split_once('-')?;
    let len = len.parse::<u64>().ok()?;
    let end = b.parse::<u64>().ok()?.checked_add(1)?;
    (a.parse::<u64>().ok()? == offset && end > offset && end <= len).then_some((len, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inputs() {
        assert_eq!(
            address("yt x&y").unwrap(),
            "https://www.youtube.com/results?search_query=x%26y"
        );
        assert_eq!(address("example.org").unwrap(), "https://example.org/");
        assert_eq!(
            address("127.example.org").unwrap(),
            "https://127.example.org/"
        );
        assert_eq!(address("[::1]:8080").unwrap(), "http://[::1]:8080/");
        assert_eq!(address("localhost:8080").unwrap(), "http://localhost:8080/");
        assert!(
            address("поиск & тест")
                .unwrap()
                .ends_with("%D0%BF%D0%BE%D0%B8%D1%81%D0%BA+%26+%D1%82%D0%B5%D1%81%D1%82")
        );
        assert_eq!(
            resolve("https://a.test/b/", "../c?q=z#top").unwrap(),
            "https://a.test/c?q=z#top"
        );
    }
    #[test]
    fn range_limits() {
        assert_eq!(parse_range("bytes 100-199/300", 100), Some((300, 200)));
        assert_eq!(parse_range("bytes 99-299/300", 100), None);
        assert_eq!(parse_range("bytes 100-399/300", 100), None);
        assert_eq!(parse_range("bytes 100-18446744073709551615/300", 100), None);
        assert_eq!(parse_range("bytes 200-100/300", 200), None);
    }
    #[test]
    fn boundaries() {
        assert_eq!(
            resolve(GUIDE, "#keys").as_deref(),
            Some("rustotube:guide#keys")
        );
        assert!(resolve("https://example.org/", GUIDE).is_none());
        for s in [
            "file:///C:/Windows/",
            "javascript:alert(1)",
            "data:text/plain,x",
            "http://u:p@a.test",
            "https://a.test/\r\nx",
            "rustotube:home",
        ] {
            assert!(resolve("https://a.test", s).is_none(), "{s}")
        }
        assert!(redirect(&web("https://a.test", None).unwrap(), "http://a.test").is_err());
        assert!(address(&"a".repeat(MAX_URL + 1)).is_err());
    }
}

#[cfg(test)]
mod loopback {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    // Exercise the real WinHTTP adapter, not a mock. No outside service needed.
    fn serve(responses: Vec<Vec<u8>>) -> (String, thread::JoinHandle<Vec<String>>) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let task = thread::spawn(move || {
            let mut requests = Vec::new();
            for reply in responses {
                let (mut stream, _) = socket.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                // Closing with unread POST bytes can reset the socket on Windows, losing
                // the 303 response when headers and body arrived in separate TCP packets.
                let mut reader = BufReader::new(&stream);
                let head = reader
                    .by_ref()
                    .lines()
                    .map_while(std::result::Result::ok)
                    .take_while(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let size = head
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, v)| v.trim().parse::<usize>().unwrap());
                assert!(size <= 64 * 1024);
                reader.read_exact(&mut vec![0; size]).unwrap();
                requests.push(head);
                let _ = stream.write_all(&reply);
            }
            requests
        });
        (base, task)
    }
    #[test]
    fn agent_form_post_does_not_follow_redirects_or_send_cookies() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target =
            Url::parse(&format!("http://{}/submit", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut head = String::new();
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                head += &line;
            }
            let mut body = [0; 10];
            std::io::Read::read_exact(&mut reader, &mut body).unwrap();
            stream.write_all(b"HTTP/1.1 303 See Other\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            (head.to_lowercase(), body)
        });
        let response = request(target, Fetch::AgentPost(b"name=a%2Bb"), || Ok(()));
        let (head, body) = server.join().unwrap();
        assert_eq!(response.err().as_deref(), Some(INVALID));
        assert_eq!(&body, b"name=a%2Bb");
        assert!(
            head.starts_with("post /submit ")
                && head.contains("application/x-www-form-urlencoded")
                && !head.contains("cookie:")
                && !head.contains("authorization:")
        );
    }
    #[test]
    fn frame_restrictions() {
        let origin = Url::parse("https://example.test/").unwrap();
        for markup in [
            "<iframe sandbox srcdoc='text'></iframe>",
            "<iframe src='http://localhost/foo'></iframe>",
            "<iframe hidden srcdoc='abc'></iframe>",
            "<iframe srcdoc='&lt;meta http-equiv=Content-Security-Policy&gt;'></iframe>",
        ] {
            assert!(frames::collect(markup, &origin, || Ok(())).is_empty())
        }
        let (base,server)=serve(vec![b"HTTP/1.1 200 OK\r\nX-Frame-Options: DENY\r\nContent-Type: text/html\r\nConnection: close\r\n\r\nhello".to_vec()]);
        assert!(
            frames::collect(
                "<iframe src='/a'></iframe>",
                &Url::parse(&base).unwrap(),
                || Ok(())
            )
            .is_empty()
        );
        server.join().unwrap();
    }
    #[test]
    fn manual_verification_scopes_cookie_and_response() {
        let (base,task)=serve(vec![
            b"HTTP/1.1 200 OK\r\nSet-Cookie: sid=once; Path=/; HttpOnly\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<form method=post action='/check'><img src='/pic'><input name='captcha'></form>".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nConnection: close\r\n\r\nGIF89a".to_vec(),
            b"HTTP/1.1 303 See Other\r\nLocation: /ok\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>Success</title>".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nNew page".to_vec()]);
        let mut pending = None;
        let (_, view) = verify::run(&base, None, &mut pending, 1200, || false).unwrap();
        assert!(
            matches!(view,Resource::Page(d,None) if d.check==Some(crate::engine::Check::Answer))
        );
        let (url, view) =
            verify::run(&base, Some("test".into()), &mut pending, 1200, || false).unwrap();
        assert_eq!(url, format!("{base}/ok"));
        assert!(matches!(view,Resource::Page(d,None) if d.title=="Success"));
        assert!(pending.is_none());
        fetch(&base, || false).unwrap();
        let requests = task.join().unwrap();
        assert!(requests[2].starts_with("POST /check HTTP/"));
        assert!(requests[1..4].iter().all(|s| s.contains("sid=once")));
        assert!(!requests[4].contains("sid=once"));
    }
    #[test]
    fn challenge_header_without_script() {
        let (base,task)=serve(vec![b"HTTP/1.1 403 Forbidden\r\nCf-Mitigated: challenge\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>Please wait</title>".to_vec()]);
        let (_, view) = fetch(&base, || false).unwrap();
        assert!(
            matches!(view,Resource::Page(d,None) if d.title.contains("Cloudflare") && d.check==Some(crate::engine::Check::Retry))
        );
        task.join().unwrap();
    }
    #[test]
    fn csp_prevents_external_scripts() {
        let (base,task)=serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: script-src 'none'\r\nConnection: close\r\n\r\n<title>Static</title><script src=/a.js></script>".to_vec()]);
        let response = request(Url::parse(&base).unwrap(), Fetch::Page, || Ok(())).unwrap();
        assert!(!response.req.allows_scripts());
        task.join().unwrap();
    }
    #[test]
    fn redirect_is_stateless() {
        let (base,task)=serve(vec![
            b"HTTP/1.1 302 Found\r\nSet-Cookie: test=one\r\nLocation: /final?x=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<title>Страница</title><p>OK</p>".as_bytes().to_vec()]);
        let (url, d) = fetch(&format!("{base}/first#fragment"), || false).unwrap();
        assert_eq!(url, format!("{base}/final?x=1"));
        let Resource::Page(d, _) = d else { panic!() };
        assert_eq!(d.title, "Страница");
        let req = task.join().unwrap();
        assert!(req[0].starts_with("GET /first HTTP/"));
        assert!(req[1].starts_with("GET /final?x=1 HTTP/"));
        assert!(!req[1].to_ascii_lowercase().contains("cookie:"));
    }
    #[test]
    fn recover_short_response_at_exact_byte() {
        let (base,task)=serve(vec![
            b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Range: bytes 0-7/8\r\nContent-Length: 8\r\nConnection: close\r\n\r\nABCD".to_vec(),
            b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Range: bytes 4-7/8\r\nContent-Length: 4\r\nConnection: close\r\n\r\nEFGH".to_vec()]);
        let mut input = Remote::connect(&base, "audio/mpeg").unwrap();
        let mut data = [0; 8];
        assert_eq!(input.read_at(0, &mut data[..4]).unwrap(), 4);
        assert_eq!(input.read_at(4, &mut data[4..]).unwrap(), 4);
        assert_eq!(&data, b"ABCDEFGH");
        assert!(task.join().unwrap()[1].contains("Range: bytes=4-"));
    }
    #[test]
    fn read_media_slices_and_reuse_prefix() {
        let (base,task)=serve(vec![
            b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Range: bytes 0-3/12\r\nContent-Length: 4\r\nConnection: close\r\n\r\nABCD".to_vec(),
            b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Range: bytes 8-11/12\r\nContent-Length: 4\r\nConnection: close\r\n\r\nIJKL".to_vec()]);
        let mut input = Remote::connect(&format!("{base}/a"), "audio/mpeg").unwrap();
        let mut out = [0; 4];
        assert_eq!(input.read_at(0, &mut out).unwrap(), 4);
        assert_eq!(&out, b"ABCD");
        assert_eq!(input.read_at(1, &mut out).unwrap(), 3);
        assert_eq!(&out[..3], b"BCD");
        assert_eq!(input.read_at(8, &mut out).unwrap(), 4);
        assert_eq!(&out, b"IJKL");
        assert_eq!(input.read_at(12, &mut out).unwrap(), 0);
        let req = task.join().unwrap();
        assert!(req[1].contains("Range: bytes=8-"));
    }
    #[test]
    fn mime_selects_player_not_html() {
        let (base,task)=serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: Video/MP4; codecs=avc1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()]);
        assert!(matches!(
            fetch(&base, || false),
            Ok((_, Resource::Media("video/mp4")))
        ));
        task.join().unwrap();
    }
    #[test]
    fn image_policy_and_requests() {
        let (base, task)=serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: img-src 'self'\r\nConnection: close\r\n\r\n<img src=/one><img src=https://other.test/file>".to_vec(), b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\n\r\nmock".to_vec()]);
        let (_, Resource::Page(doc, _)) = fetch(&base, || false).unwrap() else {
            panic!()
        };
        assert_eq!(doc.pictures[0].src, format!("{base}/one"));
        assert!(doc.pictures[1].src.is_empty());
        assert_eq!(
            photos::Client::new()
                .unwrap()
                .load(&doc.pictures[0].src, &base, || false)
                .unwrap(),
            b"mock"
        );
        let req = task.join().unwrap();
        assert_eq!(req.len(), 2);
        assert!(!req[1].contains("Referer:"));
        assert!(req[1].contains("image/jpeg"));
    }
    #[test]
    fn reject_large_response() {
        let mut bytes =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n".to_vec();
        bytes.resize(bytes.len() + MAX_BODY + 1, b'x');
        let (base, task) = serve(vec![bytes]);
        assert!(fetch(&base, || false).is_err_and(|s| s.contains("4 МиБ")));
        task.join().unwrap();
    }
    #[test]
    fn refuse_file_redirect() {
        let (base,task)=serve(vec![b"HTTP/1.1 301 Moved\r\nLocation: file:///C:/temp/foo.txt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()]);
        assert!(fetch(&base, || false).is_err_and(|s| s == INVALID));
        task.join().unwrap();
    }
    #[test]
    fn linked_sheet_order_and_get_search() {
        let (base,task)=serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<style>p{color:red}</style><link rel=stylesheet href=/site.css><style>p{font-weight:bold}</style><p>content</p><form action=/find><input type=search name=q></form>".to_vec(),b"HTTP/1.1 200 OK\r\nContent-Type: text/css; charset=utf-8\r\nConnection: close\r\n\r\np{color:#123456}".to_vec()]);
        let (_, Resource::Page(doc, _)) = fetch(&base, || false).unwrap() else {
            panic!()
        };
        let crate::engine::Item::Span { style, .. } = doc.items[0] else {
            panic!()
        };
        assert_eq!(style.fg, 0x123456);
        assert_ne!(style.font.flags & crate::engine::BOLD, 0);
        assert_eq!(doc.form.unwrap().action, format!("{base}/find"));
        let req = task.join().unwrap();
        assert!(req[1].starts_with("GET /site.css HTTP/"));
        assert!(req[1].contains("Accept: text/css"));
    }
    #[test]
    fn blocked_css_and_cross_origin_search() {
        let (base,task)=serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: style-src-elem 'none'\r\nConnection: close\r\n\r\n<link rel=stylesheet href=/blocked.css><form action=https://other.test><input type=search name=q></form>".to_vec()]);
        let (_, Resource::Page(doc, _)) = fetch(&base, || false).unwrap() else {
            panic!()
        };
        assert!(doc.form.is_none());
        assert_eq!(task.join().unwrap().len(), 1);
        let url = Url::parse(&base).unwrap();
        assert!(!photos::resource_permitted(
            "default-src *;style-src-elem 'none'",
            &url,
            &url,
            "style-src"
        ));
    }
}

/// Isolated MCP request. No autoplay, shared cookies, authentication, redirects or adapters.
pub(crate) fn agent(
    url: Url,
    post: Option<&[u8]>,
) -> Result<(Document, Option<crate::script::Live>)> {
    use std::net::ToSocketAddrs;
    let host = url.domain().ok_or(INVALID)?;
    let mut ips = (host, 443)
        .to_socket_addrs()
        .map_err(|_| INVALID)?
        .peekable();
    if ips.peek().is_none() || !ips.all(|addr| photos::public(addr.ip())) {
        return Err("Non-public host".into());
    }
    let start = std::time::Instant::now();
    let live = || {
        if start.elapsed().as_secs() < 12 {
            Ok(())
        } else {
            Err("Timeout".into())
        }
    };
    let r = request(url, post.map_or(Fetch::Agent, Fetch::AgentPost), live)?;
    if !matches!(r.status.as_str(), "200" | "201" | "204") {
        return Err(format!("HTTP {} (redirects are not followed)", r.status));
    }
    if r.status == "204" {
        return Ok((Document::plain("HTTP 204"), None));
    }
    let data = read_body(&r.req, 1024 * 1024, live)?;
    let page = std::str::from_utf8(&data).map_err(|_| "Not UTF-8")?;
    match r.mime.as_str() {
        "text/plain" | "text/markdown" | "application/json" => Ok((Document::plain(page), None)),
        "text/html" | "application/xhtml+xml" => {
            if verify::provider(
                page,
                &r.url,
                r.req
                    .query(WINHTTP_QUERY_CUSTOM, w!("cf-mitigated"))
                    .is_some(),
            )
            .is_some()
                || verify::form_present(page, &r.url)
            {
                return Err("Human verification required".into());
            }
            let passive = !r.req.allows_scripts() || !crate::script::policy_ok(page);
            let scripts = if passive {
                vec![]
            } else {
                crate::script::scripts(page, &r.url, |src, max| {
                    if src.origin() != r.url.origin() || crate::ubo::blocked(&r.url, &src, "script")
                    {
                        return None;
                    }
                    external_script(src, max, live)
                })
            };
            let mut vm = crate::script::Live::start(
                page,
                &r.url,
                &scripts,
                serde_json::json!({"agent":true,"passive":passive}),
                || live().is_err(),
            );
            let doc = if let Some(vm) = vm.as_mut() {
                if vm.snapshot.html.is_empty() {
                    vm.snapshot.html = page.into()
                }
                let mut doc = Document::filtered(&vm.snapshot.html, &r.url);
                doc.title.clone_from(&vm.snapshot.title);
                doc
            } else {
                Document::filtered(page, &r.url)
            };
            Ok((doc, vm))
        }
        _ => Err("Only HTML and text are supported".into()),
    }
}
// Optional network smoke test using a locally saved public page (never an account profile).
#[test]
#[ignore = "set RUSTOTUBE_WATCH_FIXTURE to the public HTML for jNQXAC9IVRw; needs YouTube"]
fn public_comments_live() {
    let source =
        std::fs::read_to_string(std::env::var_os("RUSTOTUBE_WATCH_FIXTURE").unwrap()).unwrap();
    let url = Url::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw&hl=en").unwrap();
    let mut doc = crate::engine::youtube::page(&url, &source, "200").unwrap();
    let cursor = doc.discussion.as_mut().unwrap().begin(false).unwrap();
    let batch = load_comments(cursor, || false).expect("no public comment response");
    comments::append(&mut doc, Some(batch));
    let count = doc.discussion.as_ref().unwrap().loaded;
    println!("{count} public comments rendered");
    assert!((1..=20).contains(&count));
}
