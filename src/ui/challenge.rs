//! The panel owns an entire isolated page. No script injection,
//! host messages, cookie bridge, token handling or access from the MCP server.
mod handoff;
use super::*;
pub(crate) use handoff::manual_window;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Instant,
};
use url::Url;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND as Window, RECT as Bounds},
        System::Com::*,
    },
    core::{Interface, PCWSTR, PWSTR, Result as WinResult},
};
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, QueryFullProcessImageNameW,
    },
};

pub(super) const TIMER: usize = 73;
const START_TIMEOUT: u64 = 25;
const IDLE: u64 = 300;
const UNAVAILABLE: &str =
    "WebView2 недоступен. Проверьте установку Microsoft Edge WebView2 Runtime.";

fn allowed(uri: &str) -> Option<Url> {
    let url = net::web(uri, None).ok()?;
    (url.scheme() == "https" && url.port().is_none() && url.domain().is_some()).then_some(url)
}
fn permitted(origin: &url::Origin, uri: &str) -> bool {
    allowed(uri).is_some_and(|url| url.origin() == *origin)
}

// Each verification or guest iframe gets a distinct directory as well as InPrivate. The runtime
// can keep handles open for a short time after Controller.Close().
struct Profile(Option<tempfile::TempDir>);
impl Drop for Profile {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let worker = std::thread::Builder::new()
                .name("view-cleanup".into())
                .spawn(move || {
                    for _ in 0..60 {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        if std::fs::remove_dir_all(dir.path()).is_ok() {
                            break;
                        }
                    }
                });
            if let Ok(worker) = worker
                && let Ok(mut list) = CLEANUP.lock()
            {
                list.retain(|t| !t.is_finished());
                list.push(worker)
            }
        }
    }
}
static CLEANUP: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> =
    std::sync::Mutex::new(Vec::new());
pub fn finish() {
    // Browser window is already gone. Give WebView2 time to release profile
    // files before the process exits; never delay unrelated sessions.
    let start = Instant::now();
    while CLEANUP
        .lock()
        .is_ok_and(|list| list.iter().any(|t| !t.is_finished()))
        && start.elapsed().as_secs() < 3
    {
        std::thread::sleep(std::time::Duration::from_millis(40))
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
thread_local! {static COM:RefCell<Option<Apartment>>=const{RefCell::new(None)};}
pub(super) fn init() -> WinResult<()> {
    COM.with(|slot| {
        if slot.borrow().is_none() {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
            slot.replace(Some(Apartment));
        }
        Ok(())
    })
}

// Exact top-level sites only. In particular, do not trust arbitrary subdomains
// of googleusercontent.com (user content). Subresource requests are separate.
fn google_search(host: &str) -> bool {
    matches!(
        host,
        "google.com"
            | "www.google.com"
            | "ipv4.google.com"
            | "ipv6.google.com"
            | "sorry.google.com"
            | "consent.google.com"
    )
}
fn google_verification(host: &str) -> bool {
    google_search(host)
        || matches!(
            host,
            "accounts.google.com"
                | "recaptcha.google.com"
                | "www.recaptcha.net"
                | "recaptcha.net"
                | "www.gstatic.com"
                | "gstatic.com"
                | "googleusercontent.com"
        )
}
fn same_verifier(origin: &url::Origin, host: &str) -> bool {
    let url::Origin::Tuple(scheme, url::Host::Domain(from), 443) = origin else {
        return false;
    };
    if scheme != "https" {
        return false;
    }
    let hcaptcha = |s: &str| {
        matches!(
            s,
            "hcaptcha.com" | "www.hcaptcha.com" | "newassets.hcaptcha.com"
        )
    };
    let cloudflare = |s: &str| {
        matches!(
            s,
            "challenges.cloudflare.com" | "challenges-staging.cloudflare.com"
        )
    };
    (google_verification(from) && google_verification(host))
        || (hcaptcha(from) && hcaptcha(host))
        || (cloudflare(from) && cloudflare(host))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Purpose {
    App,
    SavedApp,
    Check,
    Search,
    Embed,
    YouTube,
    Discussion,
    Mail,
    Handoff,
}
// Explicit addresses and the exact account host reached via navigation.
pub(super) fn account_target(input: &str) -> Option<(Url, Purpose)> {
    let url = allowed(input)?;
    let purpose = match url.domain()? {
        "mail.google.com" | "accounts.google.com" | "myaccount.google.com" => Purpose::Mail,
        "gmail.com" | "www.gmail.com" => {
            return Some((allowed("https://mail.google.com/mail/u/0/")?, Purpose::Mail));
        }
        _ => return None,
    };
    // A pasted intermediate URL has no corresponding flow in this profile.
    // Start a fresh flow only on entry, never rewrite live WebView navigation.
    let mut url = url;
    if net::google_account(&url) {
        let entry = match url.path().trim_end_matches('/') {
            "/v3/signin/identifier" | "/signin/v2/identifier" => Some("/ServiceLogin"),
            "/lifecycle/steps/signup/unknownerror" => Some("/signup"),
            _ => None,
        };
        if let Some(path) = entry {
            let query = url
                .query_pairs()
                .filter(|(key, _)| {
                    matches!(key.as_ref(), "continue" | "hl" | "service" | "authuser")
                })
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect::<Vec<_>>();
            url.set_path(path);
            url.set_fragment(None);
            url.set_query(None);
            if !query.is_empty() {
                url.query_pairs_mut().extend_pairs(query);
            }
        }
    }
    Some((url, purpose))
}
pub(super) const SHORTS: &str = "YouTube Shorts";
// Only official HTTPS feed URLs can opt into the Google profile. Preserve the
// clip ID and locale; use the desktop feed so the page handles mouse wheels.
pub(super) fn shorts_url(uri: &str) -> Option<Url> {
    if !uri.contains("/shorts") {
        return None;
    }
    let mut url = allowed(uri)?;
    if !matches!(
        url.domain()?,
        "www.youtube.com" | "m.youtube.com" | "youtube.com"
    ) {
        return None;
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    if path != "/shorts"
        && !path
            .strip_prefix("/shorts/")
            .is_some_and(crate::engine::youtube::valid)
    {
        return None;
    }
    url.set_host(Some("www.youtube.com")).ok()?;
    Some(url)
}
// WebView2 already supplies its desktop Windows UA. Override explicit mobile
// routing only on YouTube itself, never rewrite nested OAuth return values.
pub(super) fn desktop_redirect(raw: &str) -> Option<String> {
    if !raw.contains("youtube.com") {
        return None;
    }
    let mut u = allowed(raw)?;
    if !matches!(
        u.domain()?,
        "m.youtube.com" | "youtube.com" | "www.youtube.com"
    ) {
        return None;
    }
    let mobile = u.query_pairs().any(|(k, v)| k == "app" && v == "m");
    if u.domain() == Some("www.youtube.com") && !mobile {
        return None;
    }
    u.set_host(Some("www.youtube.com")).ok()?;
    if mobile {
        let pairs: Vec<_> = u
            .query_pairs()
            .filter(|(k, _)| k != "app")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        u.query_pairs_mut()
            .clear()
            .extend_pairs(pairs)
            .append_pair("app", "desktop");
    }
    Some(u.into())
}
// Only a public video ID crosses from the account panel to the native loader.
fn watch_target(raw: &str) -> Option<String> {
    let u = allowed(raw)?;
    if !matches!(
        u.domain()?,
        "m.youtube.com" | "youtube.com" | "www.youtube.com"
    ) || u.path() != "/watch"
    {
        return None;
    }
    let (_, id) = u.query_pairs().find(|(k, _)| k == "v")?;
    crate::engine::youtube::valid(&id).then(|| format!("https://www.youtube.com/watch?v={id}"))
}
// A panel opened explicitly on a watch page (e.g. a members-only video)
// may render that one video with the site's own account privileges. A new
// selection in the same panel still goes to the public native player.
fn native_selection(original: &Url, raw: &str) -> Option<String> {
    let watch = watch_target(raw)?;
    (watch_target(original.as_str()).as_ref() != Some(&watch)).then_some(watch)
}
const EMBED_HOST: &str = "player.rustotube.example";
const EMBED_PAGE: &str = "https://player.rustotube.example/watch.html";
// A private local document for the standard, privacy-enhanced YouTube iframe.
// No URL parameters, profile files, page scripts or host bridge in this document.
fn player_html(watch: &Url, start: u32) -> Option<String> {
    if watch.origin().ascii_serialization() != "https://www.youtube.com" || watch.path() != "/watch"
    {
        return None;
    }
    let (_, id) = watch.query_pairs().find(|(key, _)| key == "v")?;
    crate::engine::youtube::valid(&id).then(||format!(r#"<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; frame-src https://www.youtube-nocookie.com; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'"><style>html,body,iframe{{margin:0;width:100%;height:100%;display:block;border:0;background:black}}</style></head><body><iframe title="YouTube" allow="autoplay; encrypted-media; fullscreen" referrerpolicy="strict-origin-when-cross-origin" src="https://www.youtube-nocookie.com/embed/{id}?playsinline=1&amp;autoplay=1&amp;start={start}" allowfullscreen></iframe></body></html>"#))
}
impl Purpose {
    // A private tab always uses an ephemeral environment.
    fn persistent(self, private: bool) -> Option<&'static str> {
        if private { None } else { self.profile() }
    }
    fn profile(self) -> Option<&'static str> {
        match self {
            Self::YouTube | Self::Discussion | Self::Mail => Some("Google"),
            Self::SavedApp => Some("Sites"),
            Self::Handoff | Self::App | Self::Search | Self::Check | Self::Embed => None,
        }
    }
    fn heavy(self) -> bool {
        self.interactive() || matches!(self, Self::YouTube | Self::Discussion | Self::Mail)
    }
    fn interactive(self) -> bool {
        matches!(self, Self::App | Self::SavedApp)
    }
    fn permits(self, origin: &url::Origin, uri: &str) -> bool {
        if self == Self::Embed {
            return uri == EMBED_PAGE;
        }
        if permitted(origin, uri) {
            return true;
        }
        let Some(url) = allowed(uri) else {
            return false;
        };
        let host = url.domain().unwrap_or_default();
        match self {
            Self::Handoff | Self::Embed => false,
            // Only the desktop interactive profile can navigate between sibling
            // HTTPS hosts. The PSL includes private tenants (e.g. github.io).
            Self::App | Self::SavedApp => {
                let url::Origin::Tuple(scheme, url::Host::Domain(from), 443) = origin else {
                    return false;
                };
                // FACEIT and its Steam OAuth redirects must remain in one controller.
                // Don't grant cross-site navigation to arbitrary apps or MCP.
                let steam_flow = matches!(
                    from.as_str(),
                    "faceit.com"
                        | "www.faceit.com"
                        | "accounts.faceit.com"
                        | "steamcommunity.com"
                        | "www.steamcommunity.com"
                        | "store.steampowered.com"
                        | "login.steampowered.com"
                ) && net::steam_login(&url);
                scheme == "https"
                    && (steam_flow
                        || psl::domain(from.as_bytes())
                            .is_some_and(|domain| Some(domain) == psl::domain(host.as_bytes())))
            }
            Self::Search | Self::Check => same_verifier(origin, host),
            Self::Mail | Self::YouTube | Self::Discussion if google_verification(host) => true,
            Self::YouTube | Self::Discussion => matches!(
                host,
                "www.youtube.com"
                    | "m.youtube.com"
                    | "accounts.youtube.com"
                    | "consent.youtube.com"
                    | "myaccount.google.com"
            ),
            Self::Mail => matches!(
                host,
                "mail.google.com" | "myaccount.google.com" | "workspace.google.com"
            ),
        }
    }
}
// A Google /sorry challenge can originate on a YouTube watch page. Only
// permit the advertised HTTPS YouTube origin, never an arbitrary continue=.
fn youtube_return(url: &Url) -> Option<url::Origin> {
    if !url.domain().is_some_and(google_search) || !url.path().starts_with("/sorry/") {
        return None;
    }
    let (_, dest) = url.query_pairs().find(|(k, _)| k == "continue")?;
    let target = allowed(&dest)?;
    matches!(
        target.domain()?,
        "youtube.com" | "www.youtube.com" | "m.youtube.com"
    )
    .then(|| target.origin())
}
#[derive(Default, Clone, Copy)]
struct FeedWheel {
    delta: i32,
    last: Option<Instant>,
}
impl FeedWheel {
    fn step(&mut self, delta: i32, now: Instant) -> Option<u16> {
        if self
            .last
            .is_some_and(|t| now.duration_since(t).as_millis() < 340)
        {
            return None;
        }
        if self.delta.signum() != delta.signum() {
            self.delta = 0;
        }
        self.delta += delta;
        if self.delta.abs() < 120 {
            return None;
        }
        self.delta = 0;
        self.last = Some(now);
        Some(if delta < 0 { VK_DOWN } else { VK_UP })
    }
}
#[test]
fn trackpad_deltas_make_single_feed_steps() {
    let mut wheel = FeedWheel::default();
    let now = Instant::now();
    assert_eq!(wheel.step(-40, now), None);
    assert_eq!(wheel.step(-80, now), Some(VK_DOWN));
    assert_eq!(wheel.step(-120, now), None);
    assert_eq!(
        wheel.step(240, now + std::time::Duration::from_millis(400)),
        Some(VK_UP)
    );
}
pub(super) struct View {
    return_origin: RefCell<Option<url::Origin>>,
    purpose: Purpose,
    original: Url,
    current: RefCell<String>,
    blocked: Cell<bool>,
    follow: RefCell<Option<String>>,
    fullscreen: Cell<Option<bool>>,
    in_full: Cell<bool>,
    touched: Cell<Instant>,
    hwnd: HWND,
    bounds: Cell<Bounds>,
    frame_host: HWND,
    dark: Cell<bool>,
    controller: RefCell<Option<ICoreWebView2Controller>>,
    started: Instant,
    signal: Cell<Option<&'static str>>,
    profile: Rc<Profile>,
    // Invalidate on WebView's process-list event. Only query resident bytes on ordinary ticks.
    processes: RefCell<Vec<std::os::windows::io::OwnedHandle>>,
    refresh: Cell<u8>,
    configured: RefCell<Vec<(u32, usize)>>,
    wheel: Cell<FeedWheel>,
}
impl Drop for View {
    fn drop(&mut self) {
        if let Some(c) = self.controller.get_mut().take() {
            unsafe {
                let _ = c.Close();
            }
        }
        if !self.frame_host.is_null() {
            unsafe {
                DestroyWindow(self.frame_host);
            }
        }
    }
}
impl View {
    fn create(
        hwnd: HWND,
        s: Screen,
        url: Url,
        purpose: Purpose,
        start: u32,
        private: bool,
    ) -> WinResult<Rc<Self>> {
        init()?;
        let (folder, temporary) = if let Some(name) = purpose.persistent(private) {
            let base = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(E_FAIL)?);
            if !base.is_absolute() {
                return Err(E_FAIL.into());
            }
            let root = base.join("Rustotube").join("Profiles").join(name);
            std::fs::create_dir_all(&root).map_err(|_| E_FAIL)?;
            (root, None)
        } else {
            let dir = tempfile::Builder::new()
                .prefix("rustotube-check-")
                .tempdir()
                .map_err(|_| E_FAIL)?;
            if purpose == Purpose::Embed {
                let content = dir.path().join("local-player");
                std::fs::create_dir(&content).map_err(|_| E_FAIL)?;
                std::fs::write(
                    content.join("watch.html"),
                    player_html(&url, start).ok_or(E_FAIL)?,
                )
                .map_err(|_| E_FAIL)?;
            }

            (dir.path().to_owned(), Some(dir))
        };
        let path = windows::core::HSTRING::from(folder.as_os_str());
        let profile = Rc::new(Profile(temporary));
        // Embedded content is clipped independently from browser chrome. The host
        // exists only for an official iframe, not a second WebView or decoder.
        let frame_host = if purpose == Purpose::Embed {
            let h = unsafe {
                CreateWindowExW(
                    0,
                    w!("STATIC"),
                    null(),
                    WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    hwnd,
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            if h.is_null() {
                return Err(E_FAIL.into());
            }
            h
        } else {
            null_mut()
        };
        let view = Rc::new(Self {
            return_origin: RefCell::new(None),
            frame_host,
            hwnd,
            original: url.clone(),
            purpose,
            current: RefCell::new(if purpose == Purpose::Embed || purpose.interactive() {
                url.to_string()
            } else {
                url.origin().ascii_serialization()
            }),
            blocked: Cell::new(false),
            follow: RefCell::new(None),
            fullscreen: Cell::new(None),
            in_full: Cell::new(s.fullscreen()),
            touched: Cell::new(Instant::now()),
            bounds: Cell::new(bounds(s, purpose)),
            dark: Cell::new(false),
            controller: RefCell::new(None),
            started: Instant::now(),
            signal: Cell::new(None),
            profile: profile.clone(),
            processes: RefCell::default(),
            refresh: Cell::new(0),
            configured: RefCell::new(Vec::new()),
            wheel: Cell::default(),
        });
        // Weak references prevent a late asynchronous completion from reviving a
        // view after the user has closed it or switched tabs.
        let weak = Rc::downgrade(&view);
        let handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                let _guard = profile;
                if let Some(view) = weak.upgrade() {
                    let result = hr
                        .and_then(|_| env.ok_or_else(|| E_FAIL.into()))
                        .and_then(|env| view.connect(env, url));
                    if result.is_err() {
                        view.signal.set(Some(UNAVAILABLE))
                    }
                }
                Ok(())
            }));
        unsafe {
            let opts = CoreWebView2EnvironmentOptions::default();
            opts.set_exclusive_user_data_folder_access(purpose.persistent(private).is_none());
            let flags = "--disable-gpu --disable-extensions --disable-features=SpareRendererForSitePerProcess,BackForwardCache --disable-gpu-shader-disk-cache --disk-cache-size=1048576 --media-cache-size=1048576 --js-flags=--optimize_for_size";
            opts.set_additional_browser_arguments(if purpose.interactive() {
                format!("{flags} --autoplay-policy=user-gesture-required")
            } else {
                flags.to_string()
            });
            let env_options: ICoreWebView2EnvironmentOptions = opts.into();
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &path,
                &env_options,
                &handler,
            )?;
        }
        Ok(view)
    }
    fn connect(self: &Rc<Self>, env: ICoreWebView2Environment, url: Url) -> WinResult<()> {
        let env = env.cast::<ICoreWebView2Environment10>()?;
        let weak = Rc::downgrade(self);
        let profile = self.profile.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |hr, controller| {
                let _guard = profile;
                if let Some(view) = weak.upgrade() {
                    if let (Ok(()), Some(c)) = (hr, controller) {
                        if view.configure(&c, &url).is_ok() {
                            view.controller.replace(Some(c));
                            unsafe {
                                InvalidateRect(view.hwnd, null(), 0);
                            }
                            return Ok(());
                        }
                        unsafe {
                            let _ = c.Close();
                        }
                    }
                    view.signal.set(Some(UNAVAILABLE));
                } else if let Some(c) = controller {
                    unsafe {
                        let _ = c.Close();
                    }
                }
                Ok(())
            },
        ));
        unsafe {
            let opts = env.CreateCoreWebView2ControllerOptions()?;
            opts.SetIsInPrivateModeEnabled(self.profile.0.is_some())?;
            env.CreateCoreWebView2ControllerWithOptions(
                Window(if self.frame_host.is_null() {
                    self.hwnd
                } else {
                    self.frame_host
                }),
                &opts,
                &handler,
            )
        }
    }
    fn colors(&self, c: &ICoreWebView2Controller) {
        let dark = self.dark.get();
        let shade = if dark { 16 } else { 255 };
        unsafe {
            if let Ok(ctrl) = c.cast::<ICoreWebView2Controller2>() {
                let _ = ctrl.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: shade,
                    G: shade,
                    B: shade,
                });
            }
            if let Ok(profile) = c
                .CoreWebView2()
                .and_then(|web| web.cast::<ICoreWebView2_13>())
                .and_then(|v| v.Profile())
            {
                let _ = profile.SetPreferredColorScheme(if dark {
                    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
                } else {
                    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
                });
            }
        }
    }
    pub(super) fn apply_theme(&self, dark: bool) {
        self.dark.set(dark);
        if let Some(c) = self.controller.borrow().as_ref() {
            self.colors(c);
        }
    }
    fn configure(self: &Rc<Self>, c: &ICoreWebView2Controller, url: &Url) -> WinResult<()> {
        // All COM calls and events stay on the UI STA. Fail closed if the
        // installed runtime does not support the required restrictions.
        unsafe {
            self.colors(c);
            c.SetBounds(self.bounds.get())?;
            c.cast::<ICoreWebView2Controller4>()?
                .SetAllowExternalDrop(false)?;
            let web = c.CoreWebView2()?;
            let settings = web.Settings()?.cast::<ICoreWebView2Settings6>()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
            settings.SetIsPasswordAutosaveEnabled(self.profile.0.is_none())?;
            settings.SetIsGeneralAutofillEnabled(false)?;
            settings.SetIsSwipeNavigationEnabled(false)?;
            if let Ok(v) = web.cast::<ICoreWebView2_19>() {
                let _ = v.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            let mut token = 0;
            let weak = Rc::downgrade(self);
            web.cast::<ICoreWebView2_2>()?
                .Environment()?
                .cast::<ICoreWebView2Environment8>()?
                .add_ProcessInfosChanged(
                    &ProcessInfosChangedEventHandler::create(Box::new(move |_, _| {
                        if let Some(v) = weak.upgrade() {
                            v.refresh.set(0)
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            if self.purpose.interactive() {
                if let Ok(profile) = web
                    .cast::<ICoreWebView2_13>()
                    .and_then(|view| view.Profile())
                    .and_then(|p| p.cast::<ICoreWebView2Profile3>())
                {
                    let _ = profile.SetPreferredTrackingPreventionLevel(
                        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
                    );
                }
                // Filter only these dedicated tracking endpoints, not every request.
                // No scripts, headers or user data cross the profile boundary.
                for pattern in [
                    "https://www.googletagmanager.com/*",
                    "https://www.google-analytics.com/*",
                    "https://*.doubleclick.net/*",
                    "https://*.googlesyndication.com/*",
                    "https://connect.facebook.net/*/fbevents.js*",
                    "https://*.hotjar.com/*",
                    "https://*.clarity.ms/*",
                ] {
                    web.AddWebResourceRequestedFilter(
                        &windows::core::HSTRING::from(pattern),
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    )?;
                }
                let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
                web.add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                        if crate::ubo::enabled()
                            && let Some(args) = args
                        {
                            let response = env.CreateWebResourceResponse(
                                None,
                                403,
                                windows::core::w!("Tracker blocked"),
                                windows::core::w!("Cache-Control: no-store"),
                            )?;
                            args.SetResponse(&response)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            if self.purpose == Purpose::Discussion {
                // This is a writing surface, not a second player. Never inspect requests,
                // cookies, messages, the author identity or the comment itself.
                web.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
                let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
                for pattern in [
                    "https://*.googlevideo.com/*",
                    "https://i.ytimg.com/vi/*",
                    "https://i.ytimg.com/vi_webp/*",
                ] {
                    web.AddWebResourceRequestedFilter(
                        &windows::core::HSTRING::from(pattern),
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    )?;
                }
                web.add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
                        if let Some(a) = a {
                            let response = env.CreateWebResourceResponse(
                                None,
                                403,
                                windows::core::w!("Media disabled"),
                                windows::core::w!("Cache-Control: no-store"),
                            )?;
                            a.SetResponse(&response)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            let origin = url.origin();
            if self.purpose.interactive() || self.purpose == Purpose::YouTube {
                // Includes history.pushState and same-document navigation, not subframes.
                let weak = Rc::downgrade(self);
                web.add_SourceChanged(
                    &SourceChangedEventHandler::create(Box::new(move |web, _| {
                        if let (Some(v), Some(web)) = (weak.upgrade(), web) {
                            let mut raw = PWSTR::null();
                            web.Source(&mut raw)?;
                            let path = take_pwstr(raw);
                            if v.route_youtube(&path) {
                                return Ok(());
                            }
                            if v.purpose.permits(&v.original.origin(), &path) {
                                if v.purpose.interactive() {
                                    v.current.replace(path);
                                } else if let Some(mut url) = allowed(&path) {
                                    // Never show a canonicalized host in place of the actual origin.
                                    if shorts_url(&path).is_some() {
                                        url.set_query(None);
                                        url.set_fragment(None);
                                        v.current.replace(url.into());
                                    } else {
                                        v.current.replace(url.origin().ascii_serialization());
                                    }
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            let weak = Rc::downgrade(self);
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        let uri = if args.Uri(&mut uri).is_ok() {
                            take_pwstr(uri)
                        } else {
                            String::new()
                        };
                        let Some(v) = weak.upgrade() else {
                            return args.SetCancel(true);
                        };
                        if v.route_youtube(&uri) {
                            return args.SetCancel(true);
                        }
                        let account = allowed(&uri).is_some_and(|url| net::google_account(&url))
                            && !matches!(
                                v.purpose,
                                Purpose::YouTube
                                    | Purpose::Discussion
                                    | Purpose::Mail
                                    | Purpose::Embed
                            );
                        let returning = v.purpose == Purpose::Search
                            && v.return_origin
                                .borrow()
                                .as_ref()
                                .is_some_and(|site| permitted(site, &uri));
                        let ok = !account && (v.purpose.permits(&origin, &uri) || returning);
                        if account
                            && (same_verifier(&origin, "accounts.google.com") || {
                                let mut user = windows::core::BOOL::default();
                                args.IsUserInitiated(&mut user).is_ok() && user.as_bool()
                            })
                        {
                            v.follow.replace(Some(uri.clone()));
                        }
                        // Explicit external links leave a temporary panel without transferring its profile.
                        if !ok && matches!(v.purpose, Purpose::Search | Purpose::App) {
                            let mut user = windows::core::BOOL::default();
                            if args.IsUserInitiated(&mut user).is_ok()
                                && user.as_bool()
                                && allowed(&uri).is_some()
                            {
                                v.follow.replace(Some(uri.clone()));
                            }
                        }
                        v.blocked.set(!ok);
                        if !ok {
                            args.SetCancel(true)?
                        } else if v.purpose != Purpose::Embed
                            && let Some(next) = allowed(&uri)
                        {
                            if v.purpose == Purpose::Search
                                && let Some(target) = youtube_return(&next)
                            {
                                v.return_origin.replace(Some(target));
                            }
                            if !v.purpose.interactive() {
                                v.current.replace(next.origin().ascii_serialization());
                            }
                            if !v.can_fullscreen() {
                                v.fullscreen.set(Some(false));
                            }
                        }
                        InvalidateRect(v.hwnd, null(), 0);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        a.SetHandled(true)?;
                        let mut user = windows::core::BOOL::default();
                        if let Some(v) = weak.upgrade()
                            && v.purpose != Purpose::Embed
                            && a.IsUserInitiated(&mut user).is_ok()
                            && user.as_bool()
                        {
                            let mut uri = PWSTR::null();
                            a.Uri(&mut uri)?;
                            let dest = take_pwstr(uri);
                            if v.route_youtube(&dest) {
                                return Ok(());
                            }
                            if allowed(&dest).is_some_and(|u| {
                                matches!(v.purpose, Purpose::Search | Purpose::App)
                                    || (v.purpose == Purpose::SavedApp
                                        && v.purpose.permits(&v.original.origin(), &dest))
                                    || net::google_account(&u)
                            }) {
                                v.follow.replace(Some(dest));
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        a.SetCancel(true)?;
                        a.SetHandled(true)?
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_5>()?
                .add_ClientCertificateRequested(
                    &ClientCertificateRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetCancel(true)?;
                            a.SetHandled(true)?
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            web.cast::<ICoreWebView2_10>()?
                .add_BasicAuthenticationRequested(
                    &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetCancel(true)?
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            web.cast::<ICoreWebView2_14>()?
                .add_ServerCertificateErrorDetected(
                    &ServerCertificateErrorDetectedEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)?
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            web.cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetCancel(true)?
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            let weak = Rc::downgrade(self);
            web.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    signal(&weak, "");
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                    signal(&weak, "WebView2 остановлен. Можно открыть проверку снова.");
                    Ok(())
                })),
                &mut token,
            )?;
            // Escape belongs to the page (e.g. dismiss a challenge dialog),
            // never silently destroy a completed verification or draft.
            if matches!(self.purpose, Purpose::Embed | Purpose::YouTube) {
                let weak = Rc::downgrade(self);
                web.add_ContainsFullScreenElementChanged(
                    &ContainsFullScreenElementChangedEventHandler::create(Box::new(
                        move |web, _| {
                            if let (Some(web), Some(view)) = (web, weak.upgrade()) {
                                let mut on = windows::core::BOOL::default();
                                web.ContainsFullScreenElement(&mut on)?;
                                if !on.as_bool() || view.can_fullscreen() {
                                    view.fullscreen.set(Some(on.as_bool()));
                                }
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
            }
            if self.purpose != Purpose::Handoff {
                let weak = Rc::downgrade(self);
                c.add_AcceleratorKeyPressed(
                    &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                        if let (Some(args), Some(view)) = (args, weak.upgrade()) {
                            let mut key = 0;
                            args.VirtualKey(&mut key)?;
                            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                            args.KeyEventKind(&mut kind)?;
                            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                                && matches!(key, 122 | 27)
                            {
                                let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                                args.PhysicalKeyStatus(&mut status)?;
                                if !status.WasKeyDown.as_bool()
                                    && (key == 122 || view.in_full.get())
                                {
                                    PostMessageW(view.hwnd, WM_KEYDOWN, key as usize, 0);
                                }
                                if key == 122 {
                                    args.SetHandled(true)?;
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            let initial = if self.purpose == Purpose::Embed {
                let folder = self
                    .profile
                    .0
                    .as_ref()
                    .ok_or(E_FAIL)?
                    .path()
                    .join("local-player");
                web.cast::<ICoreWebView2_3>()?
                    .SetVirtualHostNameToFolderMapping(
                        &windows::core::HSTRING::from(EMBED_HOST),
                        &windows::core::HSTRING::from(folder.as_os_str()),
                        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
                    )?;
                EMBED_PAGE
            } else {
                url.as_str()
            };
            web.Navigate(&windows::core::HSTRING::from(initial))?;
            c.SetIsVisible(true)?;
            if self.purpose == Purpose::YouTube
                && shorts_url(url.as_str()).is_some()
                && GetFocus() == self.hwnd
            {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
            Ok(())
        }
    }
    // Handles both normal navigations and YouTube's pushState changes.
    // Defer controller destruction until outside the synchronous COM callback.
    fn route_youtube(&self, raw: &str) -> bool {
        if !matches!(self.purpose, Purpose::YouTube | Purpose::Discussion) {
            return false;
        }
        if let Some(dest) = native_selection(&self.original, raw).or_else(|| desktop_redirect(raw))
        {
            self.follow.replace(Some(dest));
            return true;
        }
        false
    }
    fn can_fullscreen(&self) -> bool {
        self.purpose == Purpose::Embed
            || (self.purpose == Purpose::YouTube
                && self
                    .current
                    .borrow()
                    .strip_prefix("https://www.youtube.com")
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with("/shorts")))
    }
    pub fn resize(&self, s: Screen, frame: RECT, top: i32) {
        self.in_full.set(s.fullscreen());
        self.bounds.set(if self.purpose == Purpose::Embed {
            let width = (frame.right - frame.left).max(1);
            let height = (frame.bottom - frame.top).max(1);
            unsafe {
                SetWindowPos(
                    self.frame_host,
                    HWND_TOP,
                    frame.left,
                    frame.top,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                player::clip_child(self.frame_host, frame, top);
            }
            Bounds {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            }
        } else if s.full {
            Bounds {
                left: 0,
                top: 0,
                right: s.w,
                bottom: s.h,
            }
        } else {
            bounds(s, self.purpose)
        });
        if let Some(c) = self.controller.borrow().as_ref() {
            unsafe {
                let _ = c.SetBounds(self.bounds.get());
            }
        }
    }
    fn configure_quota(&self, pid: u32, budget: usize) {
        let mut seen = self.configured.borrow_mut();
        if seen.contains(&(pid, budget)) {
            return;
        }
        seen.retain(|(p, _)| *p != pid);
        cap_webview(pid, budget);
        seen.push((pid, budget));
    }
    fn sample(&self) -> WinResult<Usage> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        let mut total = Usage::default();
        unsafe {
            total.add(GetCurrentProcess());
            // Keep the memory check at 500 ms. Re-enumerate on churn and as a fallback every 5 s.
            if self.refresh.get() == 0 {
                let view = self.controller.borrow();
                let Some(c) = view.as_ref() else {
                    return Ok(total);
                };
                let mut next = vec![];
                let mut pids = Vec::new();
                let mut renderers = Vec::new();
                let env = c
                    .CoreWebView2()?
                    .cast::<ICoreWebView2_2>()?
                    .Environment()?
                    .cast::<ICoreWebView2Environment8>()?;
                let list = env.GetProcessInfos()?;
                let mut count = 0;
                list.Count(&mut count)?;
                for i in 0..count.min(128) {
                    let Ok(info) = list.GetValueAtIndex(i) else {
                        continue;
                    };
                    let mut pid = 0;
                    if info.ProcessId(&mut pid).is_err()
                        || pid <= 0
                        || pid as u32 == GetCurrentProcessId()
                    {
                        continue;
                    }
                    let pid = pid as u32;
                    if pids.contains(&pid) {
                        continue;
                    }
                    pids.push(pid);
                    // Query only processes reported by this private WebView2 environment.
                    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !process.is_null() {
                        let process = OwnedHandle::from_raw_handle(process);
                        let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
                        if info.Kind(&mut kind).is_ok() {
                            if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER && self.purpose.heavy() {
                                let mut usage = Usage::default();
                                usage.add(process.as_raw_handle());
                                renderers.push((pid, usage.private));
                            } else if let Some(mib) = webview_budget(kind, self.purpose) {
                                self.configure_quota(pid, mib);
                            }
                        }
                        next.push(process);
                    }
                }
                // Reserve the largest quota for the active document, not every
                // subframe. Re-evaluate on process changes, not on every tick.
                let primary = renderers
                    .iter()
                    .max_by_key(|(_, bytes)| bytes)
                    .map(|&(pid, _)| pid);
                let count = renderers.len();
                for (pid, _) in renderers {
                    self.configure_quota(pid, renderer_budget(count, Some(pid) == primary));
                }
                self.configured
                    .borrow_mut()
                    .retain(|(p, _)| pids.contains(p));
                self.processes.replace(next);
                self.refresh.set(10);
            }
            self.refresh.set(self.refresh.get().saturating_sub(1));
            for p in self.processes.borrow().iter() {
                total.add(p.as_raw_handle());
            }
        }
        Ok(total)
    }
    // WebView handles wheel events on its own surface. Some Win32 settings
    // instead deliver them to the focused parent. Translate only those, only
    // over the central video area, to YouTube's normal next/previous keys.
    pub(super) fn feed_wheel(&self, mut point: POINT, delta: i32) -> bool {
        if self.purpose != Purpose::YouTube || shorts_url(&self.current.borrow()).is_none() {
            return false;
        }
        let bounds = self.bounds.get();
        unsafe {
            if ScreenToClient(self.hwnd, &mut point) == 0
                || point.x < bounds.right / 4
                || point.x >= bounds.right * 3 / 4
                || point.y < bounds.top + 60
                || point.y >= bounds.bottom
            {
                return false;
            }
            let mut child = self.hwnd;
            for _ in 0..6 {
                let next = ChildWindowFromPointEx(
                    child,
                    point,
                    CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
                );
                if next.is_null() || next == child || IsChild(self.hwnd, next) == 0 {
                    break;
                }
                MapWindowPoints(child, next, &mut point, 1);
                child = next;
            }
            if child == self.hwnd {
                return false;
            }
            let mut wheel = self.wheel.get();
            let step = wheel.step(delta, Instant::now());
            self.wheel.set(wheel);
            if let Some(key) = step {
                let scan = MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC);
                let bits = 1 | (scan << 16) | 0x01000000;
                PostMessageW(child, WM_KEYDOWN, key as usize, bits as isize);
                PostMessageW(child, WM_KEYUP, key as usize, (bits | 0xc0000000) as isize);
            }
            true
        }
    }
    pub fn touch(&self) {
        self.touched.set(Instant::now())
    }
    pub fn origin(&self) -> String {
        self.current.borrow().clone()
    }
    pub fn action(&self) -> &'static str {
        if self.purpose == Purpose::Embed {
            "На весь экран"
        } else {
            "Вернуться на сайт"
        }
    }
    pub(super) fn show_strip(&self) -> bool {
        self.purpose == Purpose::Check
    }
    pub fn label(&self) -> String {
        if self.controller.borrow().is_none() {
            return "Открываем защищённую страницу…".into();
        }
        if self.blocked.get() {
            return "Переход на другой домен заблокирован".into();
        }
        match self.purpose {
            Purpose::Embed => "Официальный плеер YouTube",
            Purpose::Check => "После галочки нажмите Submit или «Продолжить» на самой странице.",
            _ if self.profile.0.is_some() => "Инкогнито · временная панель",
            _ => "Профиль на этом устройстве",
        }
        .into()
    }
    pub(super) fn temporary_app(&self) -> bool {
        self.purpose == Purpose::App
    }
    pub fn back_exits(&self) -> bool {
        !self.show_strip()
            && self.controller.borrow().as_ref().is_none_or(|c| unsafe {
                let mut back = windows::core::BOOL::default();
                c.CoreWebView2()
                    .and_then(|w| w.CanGoBack(&mut back))
                    .is_ok()
                    && !back.as_bool()
            })
    }
    pub fn go(&self, d: i32) {
        self.touch();
        let Some(web) = self
            .controller
            .borrow()
            .as_ref()
            .and_then(|c| unsafe { c.CoreWebView2().ok() })
        else {
            return;
        };
        unsafe {
            let _ = match d {
                -1 => web.GoBack(),
                1 => web.GoForward(),
                0 => web.Reload(),
                _ if self.purpose == Purpose::Embed => web.Reload(),
                _ => web.Navigate(&windows::core::HSTRING::from(self.original.as_str())),
            };
        }
    }
    pub(super) fn navigate(&self, dest: &str) -> bool {
        if let Some((entry, _)) = account_target(dest)
            && (!matches!(self.purpose, Purpose::Mail | Purpose::YouTube) || entry.as_str() != dest)
        {
            return false;
        }
        if !self.purpose.permits(&self.original.origin(), dest) {
            return false;
        }
        self.touch();
        self.controller.borrow().as_ref().is_some_and(|c| unsafe {
            c.CoreWebView2()
                .and_then(|w| w.Navigate(&windows::core::HSTRING::from(dest)))
                .is_ok()
        })
    }
}
// Give a single document space for a hot JS heap. As cross-origin frames
// appear, redistribute the renderer pool rather than reserving 128 MiB each.
fn renderer_budget(count: usize, main: bool) -> usize {
    let (active, secondary) = match count {
        0 | 1 => (128, 0),
        2 => (108, 36),
        3 => (94, 30),
        _ => (82, (78 / (count - 1)).max(12)),
    };
    if main { active } else { secondary }
}
#[test]
fn hot_page_has_room_without_multiplying_the_quota() {
    assert_eq!(renderer_budget(1, true), 128);
    for n in 2..=7 {
        assert!(renderer_budget(n, true) > renderer_budget(n, false));
        assert!(renderer_budget(n, true) + (n - 1) * renderer_budget(n, false) <= 160);
    }
}
// Resident-set quotas on the dedicated environment only. Some
// sandboxed children do not grant SET_QUOTA. Never change their ACLs, trim
// working sets on a timer or try to control other Edge instances.
fn webview_budget(kind: COREWEBVIEW2_PROCESS_KIND, purpose: Purpose) -> Option<usize> {
    Some(match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => 52,
        // Allow more room for hot search scripts under the aggregate cap.
        COREWEBVIEW2_PROCESS_KIND_RENDERER if purpose == Purpose::Search => 64,
        COREWEBVIEW2_PROCESS_KIND_RENDERER => 46,
        // The compositor is a GPU process even when it uses software rasterization.
        COREWEBVIEW2_PROCESS_KIND_GPU if purpose == Purpose::YouTube => 64,
        COREWEBVIEW2_PROCESS_KIND_GPU if purpose.heavy() => 40,
        COREWEBVIEW2_PROCESS_KIND_GPU => 24,
        COREWEBVIEW2_PROCESS_KIND_UTILITY if purpose.heavy() => 20,
        COREWEBVIEW2_PROCESS_KIND_UTILITY => 18,
        _ => return None,
    })
}
fn cap_webview(pid: u32, budget: usize) {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
            0,
            pid,
        );
        if handle.is_null() {
            return;
        }
        let mut image = [0u16; 1024];
        let mut len = image.len() as u32;
        if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, image.as_mut_ptr(), &mut len) != 0
            && String::from_utf16_lossy(&image[..len as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case("msedgewebview2.exe"))
        {
            let _ = crate::isolation::cap(handle, budget);
        }
        CloseHandle(handle);
    }
}
#[derive(Default, Clone, Copy)]
struct Usage {
    private: usize,
    working: usize,
}
impl Usage {
    fn add(&mut self, process: HANDLE) {
        let mut mem = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of_val(&mem) as u32;
        mem.cb = size;
        // EX extends the base layout. K32GetProcessMemoryInfo uses cb to
        // determine how many bytes it can write.
        if unsafe { K32GetProcessMemoryInfo(process, (&raw mut mem).cast(), size) } != 0 {
            self.working += mem.WorkingSetSize;
            self.private += mem.PrivateUsage;
        }
    }
}
fn signal(view: &Weak<View>, msg: &'static str) {
    if let Some(v) = view.upgrade() {
        v.signal.set(Some(msg))
    }
}
fn over_budget(purpose: Purpose, usage: Usage, scripts: usize) -> bool {
    use crate::isolation::MIB;
    // Private commit also counts pages that are not resident. Keep an independent
    // backstop for JS-heavy pages, without increasing the resident memory limit.
    let resident = if purpose == Purpose::Check { 350 } else { 400 } * MIB;
    let commit = if purpose.heavy() { 560 * MIB } else { resident };
    usage.working.saturating_add(scripts) > resident
        || usage.private.saturating_add(scripts) > commit
}
#[test]
fn page_budgets_include_host_and_script_worker() {
    use crate::isolation::MIB;
    let at = Usage {
        private: 390 * MIB,
        working: 400 * MIB,
    };
    for p in [
        Purpose::Embed,
        Purpose::App,
        Purpose::SavedApp,
        Purpose::Search,
        Purpose::YouTube,
        Purpose::Discussion,
        Purpose::Mail,
        Purpose::Handoff,
    ] {
        assert!(!over_budget(p, at, 0));
        assert!(over_budget(p, at, 1));
        assert_eq!(
            !p.heavy(),
            over_budget(
                p,
                Usage {
                    private: 401 * MIB,
                    working: 100 * MIB
                },
                0
            )
        );
    }
    assert!(over_budget(Purpose::Check, at, 0));
    assert!(over_budget(
        Purpose::App,
        Usage {
            private: 560 * MIB,
            working: 200 * MIB
        },
        1
    ));
    assert!(over_budget(
        Purpose::SavedApp,
        Usage {
            private: 50 * MIB,
            working: 401 * MIB
        },
        0
    ));
}
fn bounds(s: Screen, purpose: Purpose) -> Bounds {
    let top = s.bar()
        + if purpose == Purpose::Check {
            s.px(46)
        } else {
            0
        };
    Bounds {
        top,
        bottom: s.h.max(top + 1),
        left: 0,
        right: s.w.max(1),
    }
}
pub(super) fn close_button(s: Screen) -> RECT {
    rect(s.w - s.px(126), s.bar() + s.px(6), s.px(112), s.px(34))
}
pub(super) fn resume_button(s: Screen) -> RECT {
    rect(s.w - s.px(302), s.bar() + s.px(6), s.px(166), s.px(34))
}
// A top-level Cloudflare interstitial hands off to the actual site in the
// same temporary profile. Standalone form widgets still use the smaller Check view.
fn panel_for(url: &Url, widget: Option<&str>) -> Purpose {
    if widget == Some(SHORTS) && shorts_url(url.as_str()).is_some() {
        Purpose::YouTube
    } else if url.domain().is_some_and(google_search) {
        Purpose::Search
    } else if matches!(widget, Some(net::COMPAT | "Cloudflare")) {
        Purpose::App
    } else {
        Purpose::Check
    }
}
#[test]
fn interactive_login_stays_on_the_same_site() {
    let root = allowed("https://www.faceit.com/en").unwrap().origin();
    let login = "https://accounts.faceit.com/";
    assert!(!Purpose::Handoff.permits(&root, login)); // Human MCP handoff is still exact-host.
    assert!(Purpose::SavedApp.persistent(true).is_none());
    for p in [Purpose::App, Purpose::SavedApp] {
        assert!(p.permits(&root, login));
        assert!(p.permits(
            &allowed(login).unwrap().origin(),
            "https://www.faceit.com/en"
        ));
        for target in [
            "https://faceit.com.evil.org/",
            "https://notfaceit.com/",
            "http://accounts.faceit.com/",
            "https://accounts.faceit.com:8443/",
            "https://www.faceit.com@other.com/",
        ] {
            assert!(!p.permits(&root, target));
        }
        for suffix in ["github.io", "co.uk", "com"] {
            let from = allowed(&format!("https://first.{suffix}/"))
                .unwrap()
                .origin();
            assert!(!p.permits(&from, &format!("https://second.{suffix}/")));
        }
    }
}
#[test]
fn temporary_app_scope() {
    let url = allowed("https://www.example.org/start").unwrap();
    let origin = url.origin();
    for marker in [net::COMPAT, "Cloudflare"] {
        let p = panel_for(&url, Some(marker));
        assert!(p == Purpose::App);
        assert!(p.persistent(false).is_none());
        assert!(p.persistent(true).is_none());
        assert!(p.permits(&origin, "https://www.example.org/next"));
        for target in [
            "https://www.example.org.invalid/",
            "https://accounts.google.com/",
            "http://www.example.org/",
            "file:///a",
        ] {
            assert!(!p.permits(&origin, target));
        }
    }
    assert!(panel_for(&url, Some("Cloudflare Turnstile")) == Purpose::Check);
    assert!(
        panel_for(
            &allowed("https://www.google.com/sorry/").unwrap(),
            Some("reCAPTCHA")
        ) == Purpose::Search
    );
}
pub(super) fn launch_button(s: Screen) -> RECT {
    rect(
        s.px(12),
        s.h - s.px(54),
        s.px(366).min(s.w - s.px(24)),
        s.px(42),
    )
}
impl Browser {
    pub(super) fn web_video(&self) -> bool {
        self.challenge.as_ref().is_some_and(|v| v.can_fullscreen())
    }
    pub(super) fn resize_view(&self) {
        if let Some(view) = &self.challenge {
            view.resize(self.screen, self.media_bounds(), self.video_top());
        }
    }
    pub(super) fn embedded(&self) -> bool {
        self.challenge
            .as_ref()
            .is_some_and(|v| v.purpose == Purpose::Embed)
    }
    pub(super) fn app_shell(&self) -> bool {
        self.page.as_ref().and_then(|p| p.widget.as_deref()) == Some(net::COMPAT)
    }
    pub(super) fn can_try_app(&self) -> bool {
        self.challenge.is_none()
            && !self.loading
            && allowed(self.url()).is_some()
            && !self.has_challenge()
            && !self.current_media()
    }
    pub(super) fn try_app(&mut self) {
        if self.can_try_app()
            && let Some(url) = allowed(self.url())
        {
            self.start_view(url, Purpose::App);
        }
    }
    pub(super) fn has_challenge(&self) -> bool {
        !self.loading
            && self.page.as_ref().is_some_and(|p| p.widget.is_some())
            && allowed(self.url()).is_some()
    }
    pub(super) fn start_challenge(&mut self) {
        if !self.has_challenge() || self.challenge.is_some() {
            return;
        }
        let Some(url) = allowed(self.url()) else {
            return;
        };
        let purpose = panel_for(&url, self.page.as_ref().and_then(|p| p.widget.as_deref()));
        self.start_view(url, purpose);
    }
    pub(super) fn official_video(&mut self) {
        self.official_at(0);
    }
    pub(super) fn official_at(&mut self, pos: u64) {
        if !self.poster() || self.player.is_some() {
            return;
        }
        let Some(u) = self
            .link(2)
            .and_then(|s| allowed(&s))
            .filter(|url| url.domain() == Some("www.youtube.com") && url.path() == "/watch")
        else {
            return;
        };
        self.start_view_at(u, Purpose::Embed, (pos / 1000).min(u32::MAX as u64) as u32);
    }
    pub(super) fn account(&mut self, mail: bool) {
        let (uri, purpose) = if mail {
            ("https://mail.google.com/mail/u/0/", Purpose::Mail)
        } else {
            (
                "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F%3Fapp%3Ddesktop",
                Purpose::YouTube,
            )
        };
        self.start_view(allowed(uri).unwrap(), purpose);
    }
    pub(super) fn youtube_feed(&mut self, id: usize) {
        let path = match id {
            4 => "playlists",
            20 => "history",
            21 => "subscriptions",
            _ => return,
        };
        let uri = format!("https://www.youtube.com/feed/{path}");
        self.start_view(allowed(&uri).unwrap(), Purpose::YouTube);
    }
    pub(super) fn open_profile(&mut self) {
        let Some(url) = allowed(self.url()) else {
            return;
        };
        let purpose = match url.domain() {
            Some(
                "www.youtube.com"
                | "m.youtube.com"
                | "youtube.com"
                | "accounts.google.com"
                | "myaccount.google.com",
            ) => Purpose::YouTube,
            Some("mail.google.com") => Purpose::Mail,
            _ => Purpose::SavedApp,
        };
        self.start_view(url, purpose);
    }
    pub(super) fn start_view(&mut self, url: Url, purpose: Purpose) {
        self.start_view_at(url, purpose, 0);
    }
    fn start_view_at(&mut self, url: Url, purpose: Purpose, start: u32) {
        if self.challenge.is_some() {
            if purpose.profile().is_none() {
                return;
            }
            self.close_challenge();
        }
        self.play_requested = None;
        if let Some(p) = &self.player {
            if p.tab != self.active {
                self.tabs[p.tab].stopped = true;
            }
            // Drop waits for the decoder before a WebView environment starts.
            self.end_media();
        }
        if let Some(loader) = &self.loader {
            loader.cancel()
        }
        if let Some(thread) = self.page.as_mut().and_then(|d| d.discussion.as_mut()) {
            thread.busy = false;
        }
        self.loading = false;
        self.suggestions = Default::default();
        self.motion.cancel();
        self.attach(None);
        if purpose == Purpose::Embed {
            self.scroll = 0;
        } else {
            self.photos.reset();
        }
        self.find = false;
        self.selection = None;
        self.selecting = None;
        self.hover = Action::None;
        self.sync_address();
        unsafe {
            ShowWindow(self.search, SW_HIDE);
            SetFocus(self.hwnd);
        }
        match View::create(
            self.hwnd,
            self.screen,
            url,
            purpose,
            start,
            self.incognito(),
        ) {
            Ok(view) if unsafe { SetTimer(self.hwnd, TIMER, 500, None) } != 0 => {
                view.apply_theme(self.dark());
                set_text(self.address, &view.origin());
                self.challenge = Some(view);
                self.resize_view();
                self.notice = None
            }
            _ if purpose.profile().is_some() || !self.has_challenge() => self.alert(UNAVAILABLE),
            _ => self.notice = Some(UNAVAILABLE),
        }
        self.redraw()
    }
    pub(super) fn close_challenge(&mut self) {
        if self.challenge.take().is_some() {
            self.exit_full();
            unsafe {
                KillTimer(self.hwnd, TIMER);
                SetFocus(self.hwnd);
            }
            self.hover = Action::None;
            self.sync_address();
            self.position_search();
            self.redraw()
        }
    }
    pub(super) fn check_challenge(&mut self) {
        self.fullscreen_pointer();
        let Some(v) = self.challenge.as_ref() else {
            return;
        };
        let follow = v.follow.borrow_mut().take();
        if let Some(dest) = follow {
            if matches!(v.purpose, Purpose::YouTube | Purpose::Discussion)
                && let Some(watch) = native_selection(&v.original, &dest)
            {
                self.close_challenge();
                self.visit_result(watch, true);
                return;
            }
            // A same-site target=_blank stays in this profile, without creating
            // a second window or losing the current authentication flow.
            if (v.purpose.interactive()
                || matches!(v.purpose, Purpose::YouTube | Purpose::Discussion)
                    && allowed(&dest).is_some_and(|u| u.domain() == Some("www.youtube.com")))
                && v.navigate(&dest)
            {
                return;
            }
            self.close_challenge();
            if let Some((url, purpose)) = account_target(&dest) {
                self.start_view(url, purpose)
            } else {
                self.visit(dest);
            }
            return;
        }
        if let Some(request) = v.fullscreen.take()
            && request != self.screen.full
        {
            self.toggle_full();
            return;
        }
        let elapsed = v.started.elapsed().as_secs();
        let usage = v.sample();
        if unsafe { GetFocus() } != self.address {
            let address = v.current.borrow();
            if read_text(self.address) != *address {
                set_text(self.address, &address);
            }
        }
        let is_check = matches!(v.purpose, Purpose::Check | Purpose::Search);
        let reason = if is_check && v.touched.get().elapsed().as_secs() >= IDLE {
            Some("Приватная панель закрыта после пяти минут бездействия.")
        } else if usage
            .is_ok_and(|usage| over_budget(v.purpose, usage, crate::script::script_bytes()))
        {
            Some("Панель закрыта: превышен лимит памяти.")
        } else if elapsed >= START_TIMEOUT && v.controller.borrow().is_none() {
            Some(UNAVAILABLE)
        } else {
            v.signal.get()
        };
        if let Some(msg) = reason {
            self.close_challenge();
            self.notice = (!msg.is_empty()).then_some(msg);
            if !is_check && !msg.is_empty() && !(self.has_challenge() && self.notice.is_some()) {
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        wide(msg).as_ptr(),
                        w!("Rustotube"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
        }
    }
}

#[test]
fn only_same_origin_https() {
    let origin = allowed("https://www.example.org/path").unwrap().origin();
    assert!(permitted(&origin, "https://www.example.org/form?id=2"));
    for target in [
        "https://www.example.org.evil.test/",
        "https://evil.test@www.example.org/",
        "http://www.example.org/",
        "https://www.example.org:999/",
        "data:text/html,Test",
        "file:///tmp/a",
        "javascript:void(0)",
    ] {
        assert!(!permitted(&origin, target))
    }
}

#[test]
fn embed_contains_only_a_validated_video_id() {
    let u = allowed("https://www.youtube.com/watch?v=abc_DEF-123&x=secret").unwrap();
    let html = player_html(&u, 123).unwrap();
    assert!(html.contains("start=123"));
    assert!(html.contains("/embed/abc_DEF-123?"));
    assert!(!html.contains("secret"));
    assert!(Purpose::Embed.permits(&u.origin(), EMBED_PAGE));
    assert!(!Purpose::Embed.permits(&u.origin(), u.as_str()));
    assert!(
        player_html(
            &allowed("https://www.youtube.com/watch?v=abc%22onclick").unwrap(),
            0
        )
        .is_none()
    );
}
#[test]
fn private_tabs_never_choose_a_disk_profile() {
    for purpose in [
        Purpose::Mail,
        Purpose::YouTube,
        Purpose::Discussion,
        Purpose::Handoff,
        Purpose::Check,
        Purpose::Embed,
    ] {
        assert!(purpose.persistent(true).is_none())
    }
    assert!(account_target("https://accounts.google.com.example.org/").is_none());
    assert!(account_target("http://mail.google.com/").is_none());
    assert!(account_target("https://mail.google.com/mail/u/0/").is_some());
}
#[test]
fn separate_account_scopes() {
    let origin = allowed("https://accounts.google.com/").unwrap().origin();
    assert!(!Purpose::Check.permits(&origin, "https://www.youtube.com/"));
    assert!(Purpose::YouTube.permits(&origin, "https://www.youtube.com/"));
    assert!(!Purpose::Mail.permits(&origin, "https://www.youtube.com/"));
    for bad in [
        "https://accounts.google.com.evil.test/",
        "http://www.youtube.com/",
        "https://www.youtube.com:444/",
    ] {
        assert!(!Purpose::YouTube.permits(&origin, bad));
    }
}

#[test]
fn persistent_profiles_are_explicit() {
    assert_eq!(Purpose::Check.profile(), None);
    assert_eq!(Purpose::Embed.profile(), None);
    assert_eq!(Purpose::Mail.profile(), Some("Google"));
    assert_eq!(Purpose::YouTube.profile(), Purpose::Mail.profile());
    assert_ne!(Purpose::SavedApp.profile(), Purpose::Mail.profile());
    assert_eq!(Purpose::Handoff.profile(), None);
    let origin = allowed("https://example.org").unwrap().origin();
    assert!(!Purpose::Handoff.permits(&origin, "https://accounts.google.com/"));
    assert!(Purpose::Handoff.permits(&origin, "https://example.org/user"));
}

#[test]
fn verifier_redirects_are_scoped_to_their_own_https_family() {
    let origin = allowed("https://ipv4.google.com/sorry/index")
        .unwrap()
        .origin();
    for purpose in [
        Purpose::Search,
        Purpose::Check,
        Purpose::Mail,
        Purpose::YouTube,
    ] {
        for target in [
            "www.google.com/search?q=abc",
            "google.com",
            "consent.google.com",
            "accounts.google.com",
            "www.gstatic.com",
            "googleusercontent.com",
        ] {
            assert!(
                purpose.permits(&origin, &format!("https://{target}")),
                "{target}"
            );
        }
        for fake in [
            "https://www.google.com.evil.test/",
            "https://google.com@evil.test/",
            "https://unrelated.googleusercontent.com/",
            "http://google.com",
            "https://accounts.google.com:8443/",
        ] {
            assert!(!purpose.permits(&origin, fake));
        }
    }
    let other = allowed("https://example.org/").unwrap().origin();
    assert!(!Purpose::Check.permits(&other, "https://www.google.com/"));
    let captcha = allowed("https://www.hcaptcha.com/").unwrap().origin();
    assert!(Purpose::Check.permits(&captcha, "https://hcaptcha.com/"));
    assert!(!Purpose::Check.permits(&captcha, "https://consent.google.com/"));
}
#[test]
fn sorry_continuation_does_not_grant_arbitrary_origins() {
    for (host, accepted) in [
        ("www.youtube.com", true),
        ("youtube.com.evil.test", false),
        ("example.org", false),
    ] {
        let mut u = allowed("https://www.google.com/sorry/index").unwrap();
        u.query_pairs_mut()
            .append_pair("continue", &format!("https://{host}/watch?v=abc12345678"));
        assert_eq!(youtube_return(&u).is_some(), accepted);
        u.set_path("/search");
        assert!(youtube_return(&u).is_none());
    }
}
#[test]
fn account_entry_restarts_stale_steps_and_keeps_recovery() {
    for (path, entry) in [
        ("/v3/signin/identifier", "/ServiceLogin"),
        ("/lifecycle/steps/signup/unknownerror", "/signup"),
        ("/signin/recovery", "/signin/recovery"),
    ] {
        let (url, purpose) = account_target(&format!(
            "https://accounts.google.com{path}?continue=https%3A%2F%2Fwww.google.com%2F"
        ))
        .unwrap();
        assert_eq!(url.path(), entry);
        assert!(net::google_account(&url));
        assert_eq!(
            url.query_pairs().next().unwrap().1,
            "https://www.google.com/"
        );
        assert_eq!(purpose.persistent(false), Some("Google"));
        assert_eq!(purpose.persistent(true), None);
    }
    assert!(account_target("https://accounts.google.com.example.org/").is_none());
}
#[test]
fn normal_webviews_start_under_the_browser_bar() {
    for tabs in [1, 3] {
        let s = Screen {
            w: 1366,
            h: 768,
            dpi: 144,
            tabs,
            ..Default::default()
        };
        for purpose in [
            Purpose::Search,
            Purpose::Mail,
            Purpose::Handoff,
            Purpose::YouTube,
        ] {
            assert_eq!(bounds(s, purpose).top, s.bar());
            assert_eq!(bounds(s, purpose).bottom, s.h);
        }
        assert_eq!(bounds(s, Purpose::Check).top, s.bar() + s.px(46));
    }
}

#[test]
fn writing_comments_uses_google_profile_not_guest_embed() {
    let purpose = Purpose::Discussion;
    let origin = allowed("https://m.youtube.com/watch?v=jNQXAC9IVRw")
        .unwrap()
        .origin();
    assert_eq!(purpose.persistent(false), Some("Google"));
    assert_eq!(purpose.persistent(true), None);
    assert!(purpose.permits(&origin, "https://accounts.google.com/ServiceLogin"));
    assert!(!purpose.permits(&origin, "https://m.youtube.com.example.org/watch"));
    assert!(!purpose.permits(&origin, "https://mail.google.com/"));
}

#[test]
fn steam_login_is_scoped_to_the_interactive_flow() {
    let login = "https://steamcommunity.com/oauth/loginform/?goto=%2Foauth%2Flogin";
    let face = allowed("https://www.faceit.com/en").unwrap().origin();
    for p in [Purpose::App, Purpose::SavedApp] {
        assert!(p.permits(&face, login));
        assert!(p.permits(&face, "https://steamcommunity.com/openid/login"));
        assert!(p.permits(&face, "https://accounts.faceit.com/callback"));
        assert!(!p.permits(&allowed("https://example.org/").unwrap().origin(), login));
        for bad in [
            "http://steamcommunity.com/login/",
            "https://steamcommunity.com:444/login/",
            "https://steamcommunity.com.evil.org/oauth/login",
            "https://steamcommunity.com/oauth-other",
            "https://steamcommunity.com/market/",
        ] {
            assert!(!p.permits(&face, bad));
        }
    }
    assert!(!Purpose::Handoff.permits(&face, login));
    assert!(!Purpose::Check.permits(&face, login));
}

#[test]
fn shorts_only_opens_the_official_feed() {
    for host in ["m.youtube.com", "www.youtube.com", "youtube.com"] {
        let url = shorts_url(&format!("https://{host}/shorts/01234_a-Bcd?hl=en")).unwrap();
        assert_eq!(
            url.as_str(),
            "https://www.youtube.com/shorts/01234_a-Bcd?hl=en"
        );
        assert!(panel_for(&url, Some(SHORTS)) == Purpose::YouTube);
    }
    assert!(shorts_url("https://youtube.com/shorts/").is_some());
    for url in [
        "http://youtube.com/shorts",
        "https://www.youtube.com.evil.com/shorts",
        "https://youtube.com:8080/shorts",
        "https://user@youtube.com/shorts",
        "https://www.youtube.com/shorts/abc",
        "https://youtube.com/watch?v=abcdefghijk",
        "https://youtube.com/shorts/abcdefghijk/extra",
    ] {
        assert!(shorts_url(url).is_none(), "{url}");
    }
}

#[test]
fn desktop_links_preserve_context_without_rewriting_login_urls() {
    assert_eq!(
        desktop_redirect("https://m.youtube.com/feed/history?app=m&hl=en#x").as_deref(),
        Some("https://www.youtube.com/feed/history?hl=en&app=desktop#x")
    );
    assert!(desktop_redirect("https://www.youtube.com/?app=desktop").is_none());
    for bad in [
        "https://accounts.google.com/?continue=https://m.youtube.com/",
        "https://m.youtube.com.evil.org/watch?v=jNQXAC9IVRw",
        "https://www.youtube.com:444/watch?v=jNQXAC9IVRw",
        "http://m.youtube.com/watch?v=jNQXAC9IVRw",
    ] {
        assert!(desktop_redirect(bad).is_none());
        assert!(watch_target(bad).is_none());
    }
}
#[test]
fn profile_watch_only_passes_valid_id() {
    for host in ["www.youtube.com", "m.youtube.com", "youtube.com"] {
        let page = format!("https://{host}/watch?list=private&v=jNQXAC9IVRw&app=m#t");
        assert_eq!(
            watch_target(&page).as_deref(),
            Some("https://www.youtube.com/watch?v=jNQXAC9IVRw")
        );
    }
    for page in [
        "https://www.youtube.com/shorts/jNQXAC9IVRw",
        "https://www.youtube.com/watch?v=bad",
        "https://www.youtube.com/feed/history",
    ] {
        assert!(watch_target(page).is_none());
    }
}
#[test]
fn window_full_uses_the_whole_monitor_without_video_mode() {
    let s = Screen {
        dpi: 96,
        w: 1920,
        h: 1080,
        tabs: 3,
        window_full: true,
        ..Default::default()
    };
    assert!(s.fullscreen() && !s.full);
    assert_eq!(s.view(), 1080);
    assert_eq!(bounds(s, Purpose::App).top, 0);
    assert_eq!(s.hit(1900, 20, true), Action::None);
}

#[test]
fn explicit_account_watch_does_not_loop_back_to_guest() {
    let video = allowed("https://www.youtube.com/watch?v=jNQXAC9IVRw").unwrap();
    let feed = allowed("https://www.youtube.com/feed/subscriptions").unwrap();
    assert!(
        native_selection(&video, "https://www.youtube.com/watch?hl=en&v=jNQXAC9IVRw").is_none()
    );
    assert!(native_selection(&video, "https://www.youtube.com/watch?v=abcdefghijk").is_some());
    assert_eq!(
        native_selection(&feed, video.as_str()).as_deref(),
        Some(video.as_str())
    );
}
