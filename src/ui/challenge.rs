//! The panel owns an entire isolated page. No script injection,
//! host messages, cookie bridge, token handling or access from the MCP server.
use super::*;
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
fn init() -> WinResult<()> {
    COM.with(|slot| {
        if slot.borrow().is_none() {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
            slot.replace(Some(Apartment));
        }
        Ok(())
    })
}

// Never infer permission to open an account flow from untrusted markup.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Purpose {
    Check,
    Search,
    Embed,
    YouTube,
    Mail,
    Site,
}
// Only typed account addresses, never arbitrary links/redirects or script navigation.
pub(super) fn account_target(input: &str) -> Option<(Url, Purpose)> {
    let url = allowed(input)?;
    let purpose = match url.domain()? {
        "mail.google.com" | "accounts.google.com" | "myaccount.google.com" => Purpose::Mail,
        "gmail.com" | "www.gmail.com" => {
            return Some((allowed("https://mail.google.com/mail/u/0/")?, Purpose::Mail));
        }
        _ => return None,
    };
    Some((url, purpose))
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
    // Only explicit account actions can access a durable user data folder.
    fn persistent(self, private: bool) -> Option<&'static str> {
        if private { None } else { self.profile() }
    }
    fn profile(self) -> Option<&'static str> {
        match self {
            Self::YouTube | Self::Mail => Some("Google"),
            Self::Site => Some("Sites"),
            Self::Search | Self::Check | Self::Embed => None,
        }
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
            Self::Check | Self::Site | Self::Embed => false,
            Self::Search => host == "consent.google.com",
            Self::YouTube => matches!(
                host,
                "accounts.google.com"
                    | "www.youtube.com"
                    | "accounts.youtube.com"
                    | "consent.youtube.com"
                    | "myaccount.google.com"
            ),
            Self::Mail => matches!(
                host,
                "accounts.google.com"
                    | "mail.google.com"
                    | "myaccount.google.com"
                    | "consent.google.com"
                    | "workspace.google.com"
            ),
        }
    }
}
pub(super) struct View {
    purpose: Purpose,
    original: Url,
    current: RefCell<String>,
    blocked: Cell<bool>,
    follow: RefCell<Option<String>>,
    fullscreen: Cell<Option<bool>>,
    touched: Cell<Instant>,
    hwnd: HWND,
    bounds: Cell<Bounds>,
    dark: Cell<bool>,
    controller: RefCell<Option<ICoreWebView2Controller>>,
    started: Instant,
    signal: Cell<Option<&'static str>>,
    profile: Rc<Profile>,
    pressure: Cell<u8>,
    usage: Cell<Usage>,
    configured: RefCell<Vec<u32>>,
}
impl Drop for View {
    fn drop(&mut self) {
        if let Some(c) = self.controller.get_mut().take() {
            unsafe {
                let _ = c.Close();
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
        let view = Rc::new(Self {
            hwnd,
            original: url.clone(),
            purpose,
            current: RefCell::new(if purpose == Purpose::Embed {
                url.to_string()
            } else {
                url.origin().ascii_serialization()
            }),
            blocked: Cell::new(false),
            follow: RefCell::new(None),
            fullscreen: Cell::new(None),
            touched: Cell::new(Instant::now()),
            bounds: Cell::new(bounds(s)),
            dark: Cell::new(false),
            controller: RefCell::new(None),
            started: Instant::now(),
            signal: Cell::new(None),
            profile: profile.clone(),
            pressure: Cell::new(0),
            usage: Cell::new(Usage::default()),
            configured: RefCell::new(Vec::new()),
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
            opts.set_additional_browser_arguments("--disable-gpu --disable-extensions --disable-features=SpareRendererForSitePerProcess,BackForwardCache --disable-gpu-shader-disk-cache --disk-cache-size=1048576 --media-cache-size=1048576 --js-flags=--optimize_for_size".into());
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
            env.CreateCoreWebView2ControllerWithOptions(Window(self.hwnd), &opts, &handler)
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
            let origin = url.origin();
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
                        let ok = v.purpose.permits(&origin, &uri);
                        // User clicks can leave an anonymous search panel; never transfer a profile.
                        if !ok && v.purpose == Purpose::Search {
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
                            v.current.replace(next.origin().ascii_serialization());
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
                            && v.purpose == Purpose::Search
                            && a.IsUserInitiated(&mut user).is_ok()
                            && user.as_bool()
                        {
                            let mut uri = PWSTR::null();
                            a.Uri(&mut uri)?;
                            let dest = take_pwstr(uri);
                            if allowed(&dest).is_some() {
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
                                && view.can_fullscreen()
                            {
                                PostMessageW(view.hwnd, WM_KEYDOWN, key as usize, 0);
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
            c.SetIsVisible(true)
        }
    }
    fn can_fullscreen(&self) -> bool {
        self.purpose == Purpose::Embed
            || (self.purpose == Purpose::YouTube
                && self.current.borrow().as_str() == "https://www.youtube.com")
    }
    pub fn resize(&self, s: Screen, frame: RECT) {
        self.bounds.set(if s.full {
            Bounds {
                left: 0,
                top: 0,
                right: s.w,
                bottom: s.h,
            }
        } else if self.purpose == Purpose::Embed {
            Bounds {
                left: frame.left,
                top: frame.top,
                right: frame.right,
                bottom: frame.bottom,
            }
        } else {
            bounds(s)
        });
        if let Some(c) = self.controller.borrow().as_ref() {
            unsafe {
                let _ = c.SetBounds(self.bounds.get());
            }
        }
    }
    fn sample(&self) -> WinResult<Usage> {
        let view = self.controller.borrow();
        let Some(c) = view.as_ref() else {
            return Ok(Usage::default());
        };
        let mut total = Usage::default();
        unsafe {
            total.add(GetCurrentProcess());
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
                let mut seen = self.configured.borrow_mut();
                if seen.len() < 128 && !seen.contains(&pid) {
                    let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
                    if info.Kind(&mut kind).is_ok() {
                        cap_webview(pid, kind);
                        seen.push(pid)
                    }
                }
                // Query only processes reported by this private WebView2 environment.
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !process.is_null() {
                    total.add(process);
                    CloseHandle(process);
                }
            }
        }
        Ok(total)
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
    pub(super) fn durable(&self) -> bool {
        self.profile.0.is_none()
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
            Purpose::Search => "Поиск Google · временный профиль",
            Purpose::Check => "После галочки нажмите Submit или «Продолжить» на самой странице.",
            _ if self.profile.0.is_some() => "Инкогнито · временная панель",
            _ => "Профиль на этом устройстве",
        }
        .into()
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
// One-time resident-set quotas on the dedicated environment only. Some
// sandboxed children do not grant SET_QUOTA. Never change their ACLs, trim
// working sets on a timer or try to control other Edge instances.
fn cap_webview(pid: u32, kind: COREWEBVIEW2_PROCESS_KIND) {
    let budget = match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => 52,
        COREWEBVIEW2_PROCESS_KIND_RENDERER => 46,
        COREWEBVIEW2_PROCESS_KIND_GPU => 24,
        COREWEBVIEW2_PROCESS_KIND_UTILITY => 18,
        _ => return,
    };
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
fn over_budget(persistent: bool, bytes: usize, strikes: &Cell<u8>) -> bool {
    use crate::isolation::MIB;
    if !persistent {
        return bytes > 350 * MIB;
    }
    // Allow short navigation spikes, but not sustained pressure or runaway allocation.
    strikes.set(if bytes > 384 * MIB {
        strikes.get().saturating_add(1)
    } else {
        0
    });
    bytes > 400 * MIB || strikes.get() >= 4
}
#[test]
fn profile_budget_has_a_short_grace_period() {
    use crate::isolation::MIB;
    let n = Cell::new(0);
    assert!(over_budget(false, 351 * MIB, &n));
    for _ in 0..3 {
        assert!(!over_budget(true, 390 * MIB, &n));
    }
    assert!(over_budget(true, 390 * MIB, &n));
    assert!(!over_budget(true, 380 * MIB, &n));
    assert_eq!(n.get(), 0);
    assert!(over_budget(true, 401 * MIB, &n));
}
fn bounds(s: Screen) -> Bounds {
    Bounds {
        top: s.bar() + s.px(46),
        bottom: s.h.max(s.bar() + s.px(47)),
        left: 0,
        right: s.w.max(1),
    }
}
pub(super) fn close_button(s: Screen) -> RECT {
    rect(s.w - s.px(126), s.bar() + s.px(6), s.px(112), s.px(34))
}
pub(super) fn password_button(s: Screen) -> RECT {
    rect(s.px(12), s.bar() + s.px(6), s.px(106), s.px(34))
}
pub(super) fn resume_button(s: Screen) -> RECT {
    rect(s.w - s.px(302), s.bar() + s.px(6), s.px(166), s.px(34))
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
    pub(super) fn embedded(&self) -> bool {
        self.challenge
            .as_ref()
            .is_some_and(|v| v.purpose == Purpose::Embed)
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
        let google = self.page.as_ref().and_then(|p| p.widget.as_deref()) == Some("Google")
            && url.origin().ascii_serialization() == "https://www.google.com"
            && url.path() == "/search";
        self.start_view(
            url,
            if google {
                Purpose::Search
            } else {
                Purpose::Check
            },
        );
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
                "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F",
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
            Some("www.youtube.com" | "accounts.google.com" | "myaccount.google.com") => {
                Purpose::YouTube
            }
            Some("mail.google.com") => Purpose::Mail,
            _ => Purpose::Site,
        };
        self.start_view(url, purpose);
    }
    pub(super) fn start_view(&mut self, url: Url, purpose: Purpose) {
        self.start_view_at(url, purpose, 0);
    }
    fn start_view_at(&mut self, url: Url, purpose: Purpose, start: u32) {
        if self.challenge.is_some() {
            return;
        }
        if self.player.is_some() {
            self.alert("Сначала остановите плеер, чтобы открыть панель.");
            self.redraw();
            return;
        }
        if let Some(loader) = &self.loader {
            loader.cancel()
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
                view.resize(self.screen, self.media_bounds());
                self.challenge = Some(view);
                self.notice = None
            }
            _ if purpose.profile().is_some() => self.alert(UNAVAILABLE),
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
            self.close_challenge();
            self.visit(dest);
            return;
        }
        if let Some(request) = v.fullscreen.take()
            && request != self.screen.full
        {
            self.toggle_full();
            return;
        }
        let elapsed = v.started.elapsed().as_secs();
        if let Ok(usage) = v.sample() {
            v.usage.set(usage);
        }
        if unsafe { GetFocus() } != self.address && read_text(self.address) != v.origin() {
            set_text(self.address, &v.origin())
        }
        let is_check = matches!(v.purpose, Purpose::Check | Purpose::Search);
        let reason = if is_check && v.touched.get().elapsed().as_secs() >= IDLE {
            Some("Приватная панель закрыта после пяти минут бездействия.")
        } else if over_budget(
            v.profile.0.is_none(),
            v.usage
                .get()
                .private
                .max(v.usage.get().working + crate::script::script_bytes()),
            &v.pressure,
        ) {
            Some("Панель закрыта: превышен лимит памяти.")
        } else if elapsed >= START_TIMEOUT && v.controller.borrow().is_none() {
            Some(UNAVAILABLE)
        } else {
            v.signal.get()
        };
        if let Some(msg) = reason {
            self.close_challenge();
            self.notice = (!msg.is_empty()).then_some(msg);
            if !is_check && !msg.is_empty() {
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
        Purpose::Site,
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
    assert_ne!(Purpose::Site.profile(), Purpose::Mail.profile());
    let origin = allowed("https://example.org").unwrap().origin();
    assert!(!Purpose::Site.permits(&origin, "https://accounts.google.com/"));
    assert!(Purpose::Site.permits(&origin, "https://example.org/user"));
}
