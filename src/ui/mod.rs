mod dialog;
mod vault;
use crate::engine::Check;
mod challenge;
pub(crate) use challenge::manual_window;
mod chrome;
mod draw;
mod glass;
mod lite;
mod modes;
mod motion;
mod photos;
mod pins;
mod player;
mod search;
mod showcase;
mod store;
mod tabs;
mod theme;
use crate::media;
use glass::Glass;
use motion::Motion;
use tabs::Tab;
mod window;
mod youtube;
use crate::{
    engine::{Document, INK, layout::Layout},
    net::{self, GUIDE, HOME, Loader},
    wide,
};
use chrome::{Action, Bar, Screen};
use draw::*;
use std::{
    ptr::{null, null_mut},
    sync::Arc,
};
pub use window::run;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

fn readable_url(raw: &str) -> String {
    // Only decode readable non-ASCII letters in paths and YouTube searches. Never unescape
    // scheme, host, reserved ASCII, control or bidi formatting characters.

    if let Ok(u) = url::Url::parse(raw)
        && matches!(u.scheme(), "http" | "https")
    {
        let mut out = String::from(&u[..url::Position::BeforePath]);

        out.push_str(&readable_letters(u.path()));
        if matches!(
            u.domain(),
            Some("www.youtube.com" | "youtube.com" | "m.youtube.com")
        ) && u.path() == "/results"
            && let Some(query) = u.query()
        {
            out.push('?');
            for (i, pair) in query.split('&').enumerate() {
                if i != 0 {
                    out.push('&');
                }
                if let Some(value) = pair.strip_prefix("search_query=") {
                    out.push_str("search_query=");
                    out.push_str(&readable_letters(value));
                } else {
                    out.push_str(pair);
                }
            }
            out.push_str(&u[url::Position::AfterQuery..]);
        } else {
            out.push_str(&u[url::Position::AfterPath..]);
        }
        return out;
    }
    raw.into()
}
fn readable_letters(mut bytes: &str) -> String {
    let Ok(path) = percent_encoding::percent_decode_str(bytes).decode_utf8() else {
        return bytes.to_owned();
    };
    let mut out = String::with_capacity(bytes.len());
    for c in path.chars() {
        let n = if bytes
            .as_bytes()
            .get(0..3)
            .is_some_and(|s| s[0] == 37 && s[1].is_ascii_hexdigit() && s[2].is_ascii_hexdigit())
        {
            3 * c.len_utf8()
        } else {
            c.len_utf8()
        };
        if !c.is_ascii() && c.is_alphanumeric() {
            out.push(c)
        } else {
            out.push_str(&bytes[..n])
        }
        bytes = &bytes[n..];
    }
    out
}
#[test]
fn youtube_display_preserves_url_syntax() {
    let raw = "https://www.youtube.com/results?a=%D0%90&search_query=%D0%98%D0%B3%D1%80%D1%8B%26%2F%E2%80%AE#test";
    assert_eq!(
        readable_url(raw),
        "https://www.youtube.com/results?a=%D0%90&search_query=Игры%26%2F%E2%80%AE#test"
    );
    let other = raw.replace("www.youtube.com", "youtube.com.test");
    assert_eq!(readable_url(&other), other);
    assert_eq!(readable_letters("%FF"), "%FF");
}
struct Visit {
    url: String,
    scroll: i32,
}
const DOM_TICK: usize = 72;
struct Browser {
    hwnd: HWND,
    video: HWND,
    viewport: HWND,
    overlay: HWND,
    play_requested: Option<String>,
    playback_error: Option<String>,
    modes: modes::Modes,
    rail: youtube::Rail,
    normal_rail: Option<youtube::Rail>,
    provider: net::Provider,
    suggestions: search::Suggestions,
    player: Option<media::Player>,
    tabs: Vec<Tab>,
    titles: Vec<String>,
    active: usize,
    motion: Motion,
    glass: Option<Glass>,
    theme: theme::Theme,
    system_dark: bool,
    pins: Vec<pins::Pin>,
    address: HWND,
    search: HWND,
    screen: Screen,
    ui_fonts: Fonts,
    page_fonts: Fonts,
    history: Vec<Visit>,
    index: usize,
    loader: Option<Arc<Loader>>,
    challenge: Option<std::rc::Rc<challenge::View>>,
    auto_challenge: bool,
    notice: Option<&'static str>,
    javascript: bool,
    images: bool,
    photos: photos::Photos,
    program: Option<Box<crate::script::Program>>,
    loading: bool,
    failed: bool,
    page: Option<Document>,
    layout: Layout,
    scroll: i32,
    zoom: i32,
    hover: Action,
    caption_pressed: Action,
    drag: Option<i32>,
    selection: Option<(u32, u32)>,
    selecting: Option<(u32, Action)>,
    find: bool,
    matched: Option<(u32, u32)>,
}
fn set_text(hwnd: HWND, s: &str) {
    unsafe {
        SetWindowTextW(hwnd, wide(s).as_ptr());
    }
}
fn read_text(hwnd: HWND) -> String {
    let mut buf = [0u16; net::MAX_URL + 1];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n as usize])
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
fn focus(hwnd: HWND) {
    unsafe {
        SetFocus(hwnd);
        SendMessageW(hwnd, EM_SETSEL, 0, -1);
    }
}
fn cue(hwnd: HWND, s: &str) {
    unsafe {
        SendMessageW(hwnd, EM_SETCUEBANNER, 1, wide(s).as_ptr() as isize);
    }
}
impl Browser {
    fn surface(hwnd: HWND) -> HWND {
        unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_CHILD | WS_CLIPCHILDREN | 0x4 | WS_DISABLED,
                0,
                0,
                1,
                1,
                hwnd,
                null_mut(),
                null_mut(),
                null(),
            )
        }
    }
    fn new(hwnd: HWND, dpi: i32) -> Self {
        let screen = Screen {
            dpi,
            tabs: 1,
            ..Screen::default()
        };
        let mut ui_fonts = Fonts::default();
        let mut edit = |size| unsafe {
            let e = CreateWindowExW(
                0,
                w!("EDIT"),
                null(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                0,
                0,
                1,
                1,
                hwnd,
                null_mut(),
                null_mut(),
                null(),
            );
            SendMessageW(e, WM_SETFONT, ui_fonts.get(screen.px(size), 0) as usize, 0);
            SendMessageW(e, EM_LIMITTEXT, net::MAX_URL, 0);
            SendMessageW(e, EM_SETMARGINS, 3, 0);
            e
        };
        let address = edit(15);
        let search = edit(17);
        unsafe {
            ShowWindow(search, SW_HIDE);
        }
        let viewport = Self::surface(hwnd);
        let video = Self::surface(viewport);

        let mut b = Self {
            hwnd,
            video,
            viewport,
            overlay: null_mut(),
            play_requested: None,
            playback_error: None,
            modes: Default::default(),
            rail: Default::default(),
            normal_rail: None,
            provider: search::load_provider(),
            suggestions: Default::default(),
            player: None,
            tabs: vec![Tab::default()],
            titles: vec!["Стартовая страница".into()],
            active: 0,
            motion: Motion::new(hwnd),
            glass: None,
            theme: theme::Theme::load(),
            system_dark: theme::system_dark(),
            pins: pins::load(),
            address,
            search,
            screen,
            ui_fonts,
            page_fonts: Fonts::default(),
            history: vec![Visit {
                url: HOME.into(),
                scroll: 0,
            }],
            index: 0,
            loader: None,
            challenge: None,
            auto_challenge: !std::env::args().any(|s| s == "--manual-checks"),
            notice: None,
            javascript: true,
            images: true,
            photos: photos::Photos::default(),
            program: None,
            loading: false,
            failed: false,
            page: None,
            layout: Layout::default(),
            scroll: 0,
            zoom: 100,
            hover: Action::None,
            caption_pressed: Action::None,
            drag: None,
            selection: None,
            selecting: None,
            find: false,
            matched: None,
        };
        b.resize();
        b.search_hint();
        b.sync_address();
        b
    }
    fn url(&self) -> &str {
        &self.history[self.index].url
    }
    fn home(&self) -> bool {
        self.url() == HOME
    }
    fn scale(&self) -> i32 {
        self.screen.px(self.zoom)
    }
    fn redraw(&self) {
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn dirty(&self, r: RECT) {
        unsafe {
            InvalidateRect(self.hwnd, &r, 0);
        }
    }
    fn display_address(&self) -> String {
        readable_url(self.url())
    }
    fn sync_address(&self) {
        self.color_edits();
        cue(
            self.address,
            if self.find {
                "Найти на странице · Enter — далее"
            } else {
                "Введите адрес или запрос"
            },
        );
        let display = self.display_address();
        set_text(
            self.address,
            if self.find || self.home() {
                ""
            } else {
                &display
            },
        );
        unsafe {
            SendMessageW(self.address, EM_SETSEL, 0, 0);
            SendMessageW(self.address, EM_SCROLLCARET, 0, 0);
        }
    }
    fn resize(&mut self) {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        if r.right < 1 || r.bottom < 1 {
            return;
        }
        let reflow = self.screen.w != r.right || self.screen.h != r.bottom;
        self.screen.w = r.right;
        self.screen.h = r.bottom;
        for (e, main) in [(self.address, true), (self.search, false)] {
            let r = self.screen.edit(main);
            unsafe {
                MoveWindow(
                    e,
                    r.left,
                    r.top,
                    (r.right - r.left).max(1),
                    r.bottom - r.top,
                    1,
                );
            }
        }

        if reflow {
            self.reflow()
        } else {
            self.scroll = self.scroll.min(self.max_scroll())
        }
        self.resize_view();
        self.position_video();
        self.position_search();
        self.next_photo();
        self.redraw();
    }
    fn reflow(&mut self) {
        if let Some(doc) = &self.page {
            let scale = self.scale();
            let width = self.screen.w;
            self.layout = Canvas::measure(self.hwnd, &mut self.page_fonts, scale, |m| {
                doc.layout(width, self.screen.view(), scale, m)
            });
            self.scroll = self.scroll.min(self.max_scroll());
        }
    }
    fn show_doc(&mut self, page: Document, failed: bool) {
        self.display(page, failed, false)
    }
    fn display(&mut self, mut page: Document, failed: bool, refresh: bool) {
        self.loading = false;
        self.failed = failed;
        let title = if page.title.is_empty() {
            self.url()
        } else {
            &page.title
        };
        set_text(
            self.hwnd,
            &format!(
                "{} — Rustotube",
                title.chars().take(160).collect::<String>()
            ),
        );
        self.titles[self.active] = title.chars().take(80).collect();
        if !refresh
            || !self.page.as_ref().is_some_and(|old| {
                old.pictures.len() == page.pictures.len()
                    && old
                        .pictures
                        .iter()
                        .zip(&page.pictures)
                        .all(|(a, b)| a.key == b.key && a.src == b.src && a.encoded == b.encoded)
            })
        {
            self.photos.reset();
        }
        unsafe {
            SetWindowLongPtrW(
                self.search,
                GWLP_USERDATA,
                if page.video_search.is_some() {
                    0x121212
                } else if page.filters.is_some() {
                    0x191919
                } else {
                    0
                },
            );
        }
        if let Some(query) = &page.video_search {
            page.collapsed =
                self.rail.collapsed || page.pictures.first().is_some_and(|p| p.card.is_none());
            let url = self.url().to_string();
            self.rail.observe(&page, url);
            set_text(self.search, query);
            cue(
                self.search,
                if page.youtube_en {
                    "Search YouTube"
                } else {
                    "Поиск на YouTube"
                },
            );
        }
        if let Some(form) = &page.form
            && !(refresh
                && self
                    .page
                    .as_ref()
                    .and_then(|old| old.form.as_ref())
                    .is_some_and(|old| old.name == form.name && old.action == form.action))
        {
            let q = if page.filters.is_some() {
                url::Url::parse(self.url())
                    .ok()
                    .and_then(|u| {
                        u.query_pairs()
                            .find(|(k, _)| k == "q")
                            .map(|(_, v)| v.into_owned())
                    })
                    .unwrap_or_default()
            } else {
                String::new()
            };
            set_text(self.search, &q);
            cue(self.search, &form.hint)
        }
        self.page = Some(page);
        self.reflow();
        self.restore_scroll();
        self.position_search();
        self.next_photo();
        self.redraw();
    }
    fn restore_scroll(&mut self) {
        let saved = self.history[self.index].scroll;
        let mut offset = saved.max(0);
        if saved < 0
            && let Some((_, hash)) = self.url().split_once('#')
            && let Some(doc) = &self.page
        {
            let key = percent_encoding::percent_decode_str(hash).decode_utf8_lossy();
            if let Some(i) = doc.anchors.iter().position(|(id, _)| id == &key) {
                offset = *self.layout.anchors.get(i).unwrap_or(&0)
            }
        }
        self.scroll = offset.min(self.max_scroll());
    }
    fn check(&self) -> Option<Check> {
        self.page.as_ref()?.check
    }
    fn verify(&mut self, answer: Option<String>) {
        if self.loading {
            return;
        }
        if !self.images {
            self.show_doc(
                Document::message(
                    "Изображения выключены",
                    "Разрешите изображения в меню и обновите страницу (F5).",
                ),
                true,
            );
            return;
        }
        let Some(l) = &self.loader else { return };
        l.verify(self.url(), answer, self.screen.w);
        unsafe {
            ShowWindow(self.search, SW_HIDE);
            SetFocus(self.hwnd);
        }
        set_text(self.search, "");
        self.loading = true;
        self.page = None;
        self.layout = Layout::default();
        self.photos.reset();
        self.hover = Action::None;
        self.selection = None;
        self.matched = None;
        self.history[self.index].scroll = 0;
        self.scroll = 0;
        self.redraw();
    }
    fn attach(&mut self, program: Option<Box<crate::script::Program>>) {
        unsafe {
            KillTimer(self.hwnd, DOM_TICK);
        }
        if let Some(ms) = program.as_ref().and_then(|p| p.wait()) {
            unsafe {
                SetTimer(self.hwnd, DOM_TICK, ms, None);
            }
        }
        self.program = program;
    }
    fn dom_tick(&mut self) {
        if self.loading
            || self.find
            || self.selecting.is_some()
            || unsafe { GetFocus() } == self.search
        {
            return;
        }
        unsafe {
            KillTimer(self.hwnd, DOM_TICK);
        }
        if let Some(loader) = &self.loader
            && let Some(p) = self.program.take()
        {
            loader.click(p)
        }
    }
    fn ready(&mut self) {
        if let Some(result) = self.loader.as_ref().and_then(|l| l.take()) {
            match result {
                Ok((_, net::Resource::Comments(rows))) => {
                    if let Some(doc) = self.page.as_mut() {
                        crate::engine::youtube::comments::append(doc, rows);
                        self.selection = None;
                        self.selecting = None;
                        self.matched = None;
                        self.hover = Action::None;
                        self.reflow();
                        self.redraw()
                    }
                }
                Ok((_, net::Resource::Refresh(doc, program))) => {
                    self.attach(Some(program));
                    if let Some(doc) = doc {
                        self.history[self.index].scroll = self.scroll;
                        self.selection = None;
                        self.matched = None;
                        self.hover = Action::None;
                        self.display(*doc, false, true)
                    }
                }
                Ok((url, net::Resource::Media(mime))) => self.start_media(url, mime),
                Ok((url, net::Resource::Page(doc, program))) => {
                    if let Some((u, purpose)) =
                        challenge::account_target(&url).filter(|(u, _)| net::google_account(u))
                    {
                        self.loading = false;
                        self.travel_to_account(u, purpose);
                        return;
                    }
                    if let Some(clip) = challenge::shorts_url(&url) {
                        self.show_shorts(clip);
                        return;
                    }
                    self.attach(program);
                    self.history[self.index].url = url;
                    self.sync_address();
                    self.show_doc(*doc, false);
                    if self.play_requested.take().as_deref() == Some(self.url()) && self.poster() {
                        self.act(Action::Link(2));
                        return;
                    }
                    if self.auto_challenge
                        && self.javascript
                        && self.images
                        && self.player.is_none()
                        && self.has_challenge()
                        && self
                            .page
                            .as_ref()
                            .and_then(|doc| doc.widget.as_deref())
                            .is_some_and(|name| {
                                matches!(
                                    name,
                                    net::COMPAT
                                        | "Google"
                                        | "reCAPTCHA"
                                        | "hCaptcha"
                                        | "Cloudflare Turnstile"
                                        | "Cloudflare"
                                )
                            })
                    {
                        self.start_challenge()
                    }
                }
                Err(e) => self.show_doc(Document::message("Страница недоступна", &e), true),
            }
        }
    }
    fn stop(&mut self) {
        if self.loading {
            if let Some(l) = &self.loader {
                l.cancel()
            }
            self.show_doc(
                Document::message(
                    "Загрузка остановлена",
                    "Нажмите F5, чтобы повторить запрос.",
                ),
                true,
            )
        }
    }
    fn travel_to_account(&mut self, url: url::Url, purpose: challenge::Purpose) {
        self.history[self.index].url = url.to_string();
        self.show_doc(
            Document::message("Google", "Нажмите F5, чтобы снова открыть страницу входа."),
            false,
        );
        self.start_view(url, purpose);
    }
    fn visit(&mut self, url: String) {
        let url = self.localize(url);
        self.tabs[self.active].stopped = false;
        let jump = !self.failed
            && !self.loading
            && self.page.is_some()
            && url != self.url()
            && url.split('#').next() == self.url().split('#').next();
        self.history[self.index].scroll = self.scroll;
        self.history.truncate(self.index + 1);
        if self.history.len() >= 128 {
            self.history.remove(0);
        }
        self.index = self.history.len();
        self.history.push(Visit { url, scroll: -1 });
        self.open(jump)
    }
    fn travel(&mut self, d: i32) {
        if self.embedded() && d != 0
            || d == -1 && self.challenge.as_ref().is_some_and(|v| v.back_exits())
        {
            let back_to_history = self.index > 0
                && self.has_challenge()
                && (self.challenge.as_ref().is_some_and(|v| v.temporary_app())
                    || self.page.as_ref().and_then(|d| d.widget.as_deref())
                        == Some(challenge::SHORTS));
            self.close_challenge();
            if back_to_history {
                self.travel(-1);
            }
            return;
        }
        if let Some(view) = &self.challenge {
            view.go(d);
            return;
        }
        if self.current_media()
            && (d == 0 || (d < 0 && self.url().starts_with("https://www.youtube.com/watch?")))
        {
            self.end_media()
        }
        let i = (self.index as i32 + d) as usize;
        if i >= self.history.len() {
            return;
        }
        let same = d != 0
            && !self.failed
            && self.page.is_some()
            && self.url().split('#').next() == self.history[i].url.split('#').next();
        self.history[self.index].scroll = self.scroll;
        self.index = i;
        self.tabs[self.active].stopped = false;
        self.open(same)
    }
    fn show_shorts(&mut self, clip: url::Url) {
        self.history[self.index].url = clip.to_string();
        self.sync_address();
        let mut doc = Document::message(
            challenge::SHORTS,
            if clip.query_pairs().any(|(k, v)| k == "hl" && v == "en") {
                "Use the mouse wheel or ↑ / ↓ to change videos in the official Shorts feed."
            } else {
                "Листайте ролики колёсиком или стрелками ↑ / ↓ в официальной ленте YouTube."
            },
        );
        doc.widget = Some(challenge::SHORTS.to_owned());
        self.show_doc(doc, false);
        if self.auto_challenge && self.javascript && self.images && self.player.is_none() {
            self.start_challenge();
        }
    }
    fn open(&mut self, jump: bool) {
        self.suggestions = Default::default();
        if !jump {
            set_text(self.search, "");
        }
        self.finish_volume();
        self.finish_seek(false);
        self.close_challenge();
        self.play_requested = None;
        self.playback_error = None;
        self.notice = None;
        self.exit_full();
        self.motion.restart(self.hwnd, self.home());
        unsafe {
            ShowWindow(self.search, SW_HIDE);
        }
        self.selection = None;
        self.selecting = None;
        self.drag = None;
        unsafe {
            ReleaseCapture();
        }
        self.hover = Action::None;
        self.find = false;
        self.matched = None;
        self.sync_address();
        unsafe {
            SetFocus(self.hwnd);
        }
        if jump {
            self.restore_scroll();
            self.position_search();
            self.redraw();
            return;
        }
        if let Some(l) = &self.loader {
            l.cancel()
        }
        self.photos.reset();
        self.page = None;
        unsafe {
            SetWindowLongPtrW(
                self.search,
                GWLP_USERDATA,
                if self.home() && self.dark() {
                    theme::FIELD as isize
                } else {
                    0
                },
            );
        }
        self.attach(None);
        self.layout = Layout::default();
        self.page_fonts = Fonts::default();
        self.scroll = 0;
        self.loading = false;
        self.failed = false;
        let home = self.home();
        if !home {
            self.glass = None;
        }
        if self.current_media() {
            if self.player.as_ref().unwrap().url == self.url() {
                self.position_video();
                self.media_title();
                self.redraw();
                return;
            }
            self.end_media();
        }
        self.position_video();
        if let Some((u, purpose)) =
            challenge::account_target(self.url()).filter(|(u, _)| net::google_account(u))
        {
            self.travel_to_account(u, purpose);
            return;
        }
        if let Some(clip) = challenge::shorts_url(self.url()) {
            self.show_shorts(clip);
            return;
        }
        if self.tabs[self.active].stopped {
            self.show_doc(Document::message("Плеер остановлен","Нажмите F5 для повторного открытия. Одновременно воспроизводится только один поток."),true);
            return;
        }
        if let Some(mime) = media::local_mime(self.url()) {
            self.start_media(self.url().to_string(), mime);
            return;
        }
        if home {
            self.glass = Some(Glass::new(self.dark()));
            self.titles[self.active] = "Стартовая страница".into();
            set_text(self.hwnd, "Rustotube");
            self.search_hint();
            set_text(self.search, "");
            self.position_search();
        } else if self.url().split('#').next() == Some(GUIDE) {
            self.show_doc(Document::html(include_str!("../guide.html")), false)
        } else {
            if self.loader.is_none() {
                self.loader = Loader::start(self.hwnd as isize).ok()
            }
            if let Some(l) = &self.loader {
                self.loading = true;
                self.titles[self.active] = "Загрузка…".into();
                set_text(self.hwnd, "Загрузка… — Rustotube");
                l.load(
                    self.url(),
                    self.javascript,
                    self.screen.w * 100 / self.scale().max(1),
                );
            } else {
                self.show_doc(
                    Document::message("Ошибка", "Не удалось запустить загрузчик."),
                    true,
                )
            }
        }
        self.redraw();
    }
    fn navigate(&mut self, s: &str) {
        let mut query = false;
        let result = net::destination(s, self.engine(), &mut query);
        if query && result.is_ok() {
            self.remember_query(s);
        }
        self.suggestions = Default::default();
        match result {
            Ok(url) if self.challenge.as_ref().is_some_and(|v| v.navigate(&url)) => {}
            Ok(url) => {
                let account = challenge::account_target(&url);
                if let Some((url, purpose)) = account {
                    self.close_challenge();
                    self.start_view(url, purpose);
                } else {
                    self.visit(url);
                }
            }
            Err(err) => unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide(&err).as_ptr(),
                    w!("Rustotube"),
                    MB_OK | MB_ICONINFORMATION,
                );
            },
        }
    }
    fn button(&self, id: u16) -> Option<u8> {
        self.program.as_ref()?;
        self.page
            .as_ref()?
            .links
            .get(id.checked_sub(1)? as usize)?
            .strip_prefix(crate::script::BUTTON)?
            .parse()
            .ok()
    }
    fn link(&self, id: u16) -> Option<String> {
        let href = self.page.as_ref()?.links.get(id.checked_sub(1)? as usize)?;
        net::resolve(self.url(), href)
    }
    fn max_scroll(&self) -> i32 {
        (self.layout.height - self.screen.view()).max(0)
    }
    fn scroll_to(&mut self, y: i32) {
        if self.screen.full
            || self.challenge.is_some() && !self.embedded()
            || self.current_media() && !self.poster()
        {
            return;
        }
        let y = y.clamp(0, self.max_scroll());
        if self.scroll != y {
            let downward = y > self.scroll;
            self.scroll = y;
            if downward {
                self.load_comments(false);
            }
            if self.embedded() {
                self.resize_view();
            } else if self.current_media() {
                self.place_video(true);
            }
            self.position_search();
            self.hover = Action::None;
            self.next_photo();
            self.dirty(rect(
                0,
                self.screen.bar(),
                self.screen.w,
                self.screen.view(),
            ))
        }
    }
    fn zoom(&mut self, change: i32) {
        if self.page.is_none() || self.current_media() || self.challenge.is_some() {
            return;
        }
        let old = self.zoom;
        self.zoom = if change == 0 {
            100
        } else {
            (self.zoom + change).clamp(60, 220)
        };
        if old != self.zoom {
            let pos = self.scroll as f64 / self.layout.height.max(1) as f64;
            self.page_fonts = Fonts::default();
            self.reflow();
            self.position_search();
            self.scroll_to((pos * self.layout.height as f64) as i32);
            self.redraw()
        }
    }
    fn thumb(&self) -> RECT {
        let s = self.screen;
        let h = s.view();
        let size = ((h as i64 * h as i64) / self.layout.height.max(1) as i64) as i32;
        let size = size.clamp(s.px(34).min(h), h);
        let y = self.scroll as i64 * (h - size) as i64 / self.max_scroll().max(1) as i64;
        rect(s.w - s.px(11), s.bar() + y as i32, s.px(8), size)
    }
    fn hit(&self, x: i32, y: i32) -> Action {
        let s = self.screen;
        if self.modes.mini
            && let Some(hit) = modes::mini_hit(s, x, y)
        {
            return hit;
        }
        if y < s.bar() || self.home() && self.challenge.is_none() {
            if self.home() && !self.incognito() && !self.pins_obscured() && y >= s.bar() {
                for i in 0..=self.pins.len() {
                    if inside(s.pin_area(i, self.pins.len()), x, y) {
                        return Action::Quick(i);
                    }
                }
            }
            return s.hit(x, y, self.home());
        }
        if x >= s.w - s.px(15)
            && self.max_scroll() > 0
            && !s.full
            && (self.challenge.is_none() || self.embedded())
        {
            return Action::Track;
        }
        if self.current_media() {
            let r = self.media_bounds();
            if self.on_video(x, y) {
                let p = self.player.as_ref().unwrap();
                let local = self.media_screen(r);
                let hit = player::hit(local, p, x - r.left, y - r.top);
                return if hit == Action::None && p.video && y < r.bottom - player::panel(local, p) {
                    Action::Play
                } else {
                    hit
                };
            }
            if !self.poster() || s.full {
                return Action::None;
            }
        }
        if self.embedded() {
            if s.full {
                return Action::None;
            }
            if y < s.bar() + self.yt_top() {
                if inside(challenge::close_button(s), x, y) {
                    return Action::Challenge;
                }
                if inside(challenge::resume_button(s), x, y) {
                    return Action::ResumeView;
                }
                return Action::None;
            }
            if let Some(b) = self.layout.hit(x, y - s.bar() + self.scroll)
                && let Some(st) = self.page.as_ref().and_then(|d| d.style(b))
                && st.link > 2
            {
                return Action::Link(st.link);
            }
            return Action::None;
        }
        if let Some(v) = &self.challenge {
            if !v.show_strip() {
                return Action::None;
            }
            return if inside(challenge::resume_button(s), x, y) {
                Action::ResumeView
            } else if inside(challenge::close_button(s), x, y) {
                Action::Challenge
            } else {
                Action::None
            };
        }
        if inside(challenge::launch_button(s), x, y) && self.has_challenge() {
            return Action::Challenge;
        }
        if self.video_search() {
            if self.playback_error.is_some()
                && self.poster()
                && inside(youtube::official(s, self.media_bounds()), x, y)
                && y >= s.bar() + self.yt_top()
            {
                return Action::OfficialVideo;
            }
            if inside(youtube::signin(s, self.yt_top()), x, y) {
                return Action::SignIn;
            }
            if y < s.bar() + self.yt_top() {
                return Action::Link(1);
            }
            if let Some(hit) = self.rail_hit(x, y) {
                return hit;
            }
        }
        if let Some(b) = self.layout.hit(x, y - s.bar() + self.scroll)
            && let Some(style) = self.page.as_ref().and_then(|d| d.style(b))
            && style.link > 0
        {
            return Action::Link(style.link);
        }
        Action::None
    }
    fn caret(&mut self, x: i32, y: i32) -> u32 {
        let scale = self.scale();
        Canvas::measure(self.hwnd, &mut self.page_fonts, scale, |m| {
            self.page.as_ref().map_or(0, |doc| {
                doc.caret(&self.layout, x, y - self.screen.bar() + self.scroll, m)
            })
        })
    }
    fn copy(&self) {
        if let (Some(d), Some((a, b))) = (&self.page, self.selection)
            && a != b
        {
            let text =
                String::from_utf16_lossy(&d.text[a as usize..b as usize]).replace('\n', "\r\n");
            let _ = clipboard_win::set_clipboard_string(&text);
        }
    }
    fn motion(&mut self, x: i32, y: i32) {
        let s = self.screen;
        if let Some((a, _)) = self.selecting {
            if y < s.bar() {
                self.scroll_to(self.scroll - s.px(16))
            }
            if y > s.h {
                self.scroll_to(self.scroll + s.px(16))
            }
            let b = self.caret(x, y);
            let selected = if a == b {
                None
            } else {
                Some((a.min(b), a.max(b)))
            };
            if self.selection != selected {
                self.selection = selected;
                self.dirty(rect(0, s.bar(), s.w, s.view()))
            }
            return;
        }
        if let Some(off) = self.drag {
            let r = self.thumb();
            let range = (s.view() - r.bottom + r.top).max(1);
            self.scroll_to(
                ((y - s.bar() - off).clamp(0, range) as i64 * self.max_scroll() as i64
                    / range as i64) as i32,
            );
            return;
        }
        let now = self.hit(x, y);
        let old = std::mem::replace(&mut self.hover, now);
        if now != old {
            if self.current_media() {
                self.redraw_overlay();
            }
            if !matches!(now, Action::Link(_)) && !matches!(old, Action::Link(_)) {
                self.motion.hover(self.hwnd, old)
            }
            for a in [now, old] {
                match a {
                    Action::None => {}
                    Action::Close | Action::Maximize | Action::Minimize => self.dirty(s.area(a)),
                    Action::Challenge
                    | Action::SignIn
                    | Action::OfficialVideo
                    | Action::ResumeView
                    | Action::Quick(_) => self.redraw(),
                    Action::Link(_) => self.dirty(rect(0, s.bar(), s.w, s.view())),
                    Action::Rail(_) => {
                        self.dirty(rect(0, s.bar(), self.scale() * 24 / 10, s.view()))
                    }
                    Action::Track => self.dirty(self.thumb()),
                    Action::Rate(_) | Action::Quality(_) => {
                        self.dirty(rect(0, s.h - s.px(192), s.w, s.px(99)))
                    }
                    _ => self.dirty(s.area(a)),
                }
            }
        }
    }
    fn toggle_find(&mut self) {
        if self.challenge.is_some() {
            return;
        }
        if self.home() {
            self.act(Action::Search);
            return;
        }
        if self.page.is_none() {
            return;
        }
        if self.find
            && let Some(doc) = &self.page
        {
            set_text(self.hwnd, &format!("{} — Rustotube", doc.title));
        }
        self.selection = None;
        self.find = !self.find;
        self.matched = None;
        self.sync_address();
        if self.find {
            focus(self.address)
        } else {
            unsafe {
                SetFocus(self.hwnd);
            }
        }
        self.redraw()
    }
    fn find_next(&mut self) {
        if let Some(d) = &self.page {
            let q = read_text(self.address);
            if q.is_empty() {
                return;
            }
            let start = self.matched.map_or(0, |m| m.1 as usize);
            self.matched = find(&d.text, &q, start);
            if let Some((n, _)) = self.matched
                && let Some(b) = self
                    .layout
                    .boxes
                    .iter()
                    .filter(|b| b.end > n)
                    .min_by_key(|b| b.start)
            {
                set_text(self.hwnd, &format!("{} — Rustotube", d.title));
                self.scroll_to(b.y - self.screen.view() / 3)
            } else {
                set_text(self.hwnd, "Не найдено — Rustotube");
            }
            self.redraw()
        }
    }
    fn act(&mut self, a: Action) {
        match a {
            Action::Challenge => {
                if self.challenge.is_some() {
                    self.close_challenge()
                } else {
                    self.start_challenge()
                }
            }
            Action::None | Action::Track => {}
            Action::Back => self.travel(-1),
            Action::Forward => self.travel(1),
            Action::Refresh => {
                if self.loading {
                    self.stop()
                } else {
                    self.travel(0)
                }
            }
            Action::Home => self.visit(HOME.into()),
            Action::Address => {
                if self.find {
                    self.toggle_find()
                }
                focus(self.address)
            }
            Action::Search => {
                unsafe {
                    ShowWindow(self.search, SW_SHOW);
                }
                focus(self.search);
                self.redraw()
            }
            Action::Tab(i) => self.switch_tab(i),
            Action::NewTab => self.new_tab(),
            Action::CloseTab(i) => self.close_tab(i),
            Action::Close | Action::Minimize | Action::Maximize => unsafe {
                let id = match a {
                    Action::Close => SC_CLOSE,
                    Action::Minimize => SC_MINIMIZE,
                    _ if IsZoomed(self.hwnd) != 0 => SC_RESTORE,
                    _ => SC_MAXIMIZE,
                };
                PostMessageW(self.hwnd, WM_SYSCOMMAND, id as usize, 0);
            },
            Action::Theme => self.show_themes(),
            Action::Mail => self.account(true),
            Action::SignIn => self.account(false),
            Action::OfficialVideo => self.official_video(),
            Action::ResumeView if self.embedded() => self.toggle_full(),
            Action::ResumeView => {
                if let Some(v) = &self.challenge {
                    v.go(2)
                }
            }
            Action::Quick(i) => self.pin_click(i),
            Action::Play | Action::Mute => {
                if let Some(p) = &self.player {
                    p.send(if a == Action::Play { "toggle" } else { "mute" })
                }
            }
            Action::Settings | Action::Captions | Action::Rate(_) | Action::Quality(_) => {
                self.media_option(a)
            }
            Action::Rail(i) => self.rail_click(i),
            Action::Full => self.toggle_full(),
            Action::Mini => self.minimize_video(),
            Action::RestoreVideo => self.restore_video(),
            Action::CloseMini => {
                self.end_media();
                self.redraw()
            }
            Action::Seek | Action::Volume => {}
            Action::EndMedia => {
                self.end_media();
                if self.index > 0 {
                    self.travel(-1)
                } else {
                    self.visit(HOME.into())
                }
            }
            Action::Submit if self.video_search() => {
                let q = read_text(self.search);
                if !q.trim().is_empty() {
                    self.navigate(&format!("yt {}", q.trim()));
                }
            }
            Action::Submit if self.duck() => {
                let q = read_text(self.search);
                if !q.trim().is_empty()
                    && let Some(f) = self.page.as_ref().and_then(|d| d.filters.as_ref())
                {
                    self.remember_query(&q);
                    self.visit(f.target(&q, None));
                }
            }
            Action::Link(id) if self.discussion().is_some_and(|c| c.write == id) => {
                if let Some(mut uri) = self.link(id).and_then(|s| url::Url::parse(&s).ok())
                    && uri.domain() == Some("www.youtube.com")
                    && uri.set_host(Some("m.youtube.com")).is_ok()
                {
                    uri.query_pairs_mut().append_pair("app", "m");
                    self.start_view(uri, challenge::Purpose::Discussion);
                }
            }
            Action::Link(id) if self.discussion().is_some_and(|c| c.more == id) => {
                self.load_comments(true)
            }
            Action::Link(1) if self.check() == Some(Check::Retry) => self.travel(0),
            Action::Link(1) if self.check() == Some(Check::Offer) => self.verify(None),
            Action::Submit if self.check() == Some(Check::Answer) => {
                let code = read_text(self.search);
                let code = code.trim();
                if !code.is_empty() {
                    self.verify(Some(code.to_string()))
                }
            }
            Action::Submit if self.form().is_some() => {
                let value = read_text(self.search);
                let form = self.form().unwrap();
                if let Ok(mut u) = url::Url::parse(&form.action)
                    && !value.trim().is_empty()
                {
                    u.query_pairs_mut().append_pair(&form.name, value.trim());
                    if let Ok(url) = net::web(u.as_str(), None) {
                        self.visit(url.into())
                    }
                }
            }
            Action::Submit => self.navigate(&read_text(self.search)),
            Action::Go => {
                if self.find {
                    self.find_next()
                } else {
                    self.navigate(&read_text(self.address))
                }
            }
            Action::Find => self.toggle_find(),
            Action::Menu => self.menu(),

            Action::Link(2) if self.poster() => {
                if let Some(url) = self.link(2) {
                    self.playback_error = None;
                    self.motion.cancel();
                    self.history[self.index].scroll = self.scroll;
                    self.history.truncate(self.index + 1);
                    if self.history.len() >= 128 {
                        self.history.remove(0);
                    }
                    self.index = self.history.len();
                    self.history.push(Visit {
                        url: url.clone(),
                        scroll: 0,
                    });
                    self.sync_address();
                    self.selection = None;
                    self.matched = None;
                    self.find = false;
                    unsafe {
                        ShowWindow(self.search, SW_HIDE);
                    }
                    self.scroll = 0;
                    self.hover = Action::None;
                    self.start_media(url, "video/youtube");
                }
            }
            Action::Link(1) if self.video_search() => {
                self.position_search();
                self.act(Action::Search);
            }
            Action::Link(id) if self.form().is_some_and(|v| v.link == id) => {
                self.position_search();
                self.act(Action::Search)
            }
            Action::Link(id) => {
                if let Some(index) = self.button(id)
                    && let Some(loader) = self.loader.as_ref()
                    && let Some(mut program) = self.program.take()
                {
                    if !program.click(index) {
                        self.program = Some(program);
                        return;
                    }
                    unsafe {
                        KillTimer(self.hwnd, DOM_TICK);
                    }
                    loader.click(program);
                    self.redraw();
                } else if let Some(url) = self.link(id) {
                    let play =
                        self.video_search() && url.starts_with("https://www.youtube.com/watch?v=");
                    self.visit(url);
                    if play && self.loading {
                        self.play_requested = Some(self.url().to_owned())
                    }
                }
            }
        }
    }
    fn menu(&mut self) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let add = |id: usize, s: &str| {
                AppendMenuW(
                    menu,
                    if id == 0 { MF_SEPARATOR } else { MF_STRING },
                    id,
                    wide(s).as_ptr(),
                );
            };
            if self.can_try_app() {
                add(23, "Открыть в интерактивном режиме");
            }
            if !self.incognito()
                && self.url().starts_with("https://")
                && self.challenge.as_ref().is_none_or(|v| v.temporary_app())
            {
                add(17, "Открыть с профилем сайта");
            }
            if !self.incognito() {
                add(16, "Добавить на стартовую страницу…\tCtrl+D");
            }
            add(18, "Новая вкладка инкогнито\tCtrl+Shift+P");
            if !self.incognito() {
                add(21, "Пароли · Импорт и экспорт CSV…");
                add(20, "Очистить историю поиска…");
            }
            add(19, &format!("Поиск · {}…", self.engine().label()));
            add(8, "Новая вкладка\tCtrl+T");
            add(9, "Закрыть вкладку\tCtrl+W");
            add(10, "Открыть аудио или видео…\tCtrl+O");
            add(0, "");
            add(1, "Найти на странице\tCtrl+F");
            add(2, "Обновить\tF5");
            add(0, "");
            add(3, "Увеличить\tCtrl++");
            add(4, "Уменьшить\tCtrl+−");
            add(5, &format!("Сбросить масштаб ({}%)\tCtrl+0", self.zoom));
            add(0, "");
            add(
                11,
                if self.javascript {
                    "JavaScript: вкл.   ·   Выключить"
                } else {
                    "JavaScript: выкл.   ·   Включить"
                },
            );
            add(
                12,
                if self.images {
                    "Изображения: вкл.   ·   Выключить"
                } else {
                    "Изображения: выкл.   ·   Включить"
                },
            );
            if self.video_search() && self.challenge.is_none() {
                add(
                    22,
                    if self.yt_en() {
                        "YouTube · Русский"
                    } else {
                        "YouTube · English"
                    },
                );
            }
            let themes = self.theme_menu();
            if !themes.is_null() {
                AppendMenuW(menu, MF_POPUP, themes as usize, w!("Настройки · Тема"));
            }
            add(13, &crate::ubo::label());
            add(
                14,
                if self.auto_challenge {
                    "Интерактивные сайты и CAPTCHA: авто"
                } else {
                    "Интерактивные сайты и CAPTCHA: вручную"
                },
            );
            if self.challenge.is_some() || self.has_challenge() {
                add(
                    15,
                    if self.challenge.is_some() {
                        "Закрыть панель"
                    } else if self.app_shell() {
                        "Открыть в интерактивном режиме"
                    } else {
                        "Открыть проверку внутри вкладки"
                    },
                )
            }
            add(6, "Справка\tF1");
            add(7, "Выход\tAlt+F4");
            let mut pos = POINT {
                x: self.screen.w - self.screen.px(12),
                y: self.screen.bar(),
            };
            ClientToScreen(self.hwnd, &mut pos);
            let id = TrackPopupMenu(
                menu,
                TPM_RIGHTALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                pos.x,
                pos.y,
                0,
                self.hwnd,
                null(),
            );
            DestroyMenu(menu);
            if self.loading {
                self.ready()
            }
            self.photo_ready();
            match id {
                23 => self.try_app(),
                17 => self.open_profile(),
                18 => self.add_tab(true),
                19 => self.pick_engine(false),
                20 => self.clear_queries(),
                21 => self.passwords(),
                22 => self.switch_yt_locale(),
                30..=32 => self.choose_theme(id as usize),
                16 => self.pin_current(),
                14 => {
                    self.auto_challenge = !self.auto_challenge;
                    if !self.auto_challenge {
                        self.close_challenge()
                    }
                }
                15 => self.act(Action::Challenge),
                13 => {
                    crate::ubo::toggle();
                    if !self.home() && !self.current_media() {
                        self.travel(0)
                    }
                }
                12 => {
                    self.images = !self.images;
                    self.photos.reset();
                    self.redraw();
                }
                8 => self.new_tab(),
                9 => self.close_tab(self.active),
                10 => self.select_file(),
                11 => {
                    self.javascript = !self.javascript;
                    if self.challenge.as_ref().is_some_and(|v| v.temporary_app()) {
                        self.close_challenge();
                    }
                    if !self.home() && !self.current_media() {
                        self.travel(0);
                    }
                }
                1 => self.toggle_find(),
                2 => self.travel(0),
                3 => self.zoom(10),
                4 => self.zoom(-10),
                5 => self.zoom(0),
                6 => self.visit(GUIDE.into()),
                7 => {
                    PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
                }
                _ => {}
            }
        }
    }
    fn form(&self) -> Option<&crate::engine::SearchForm> {
        self.page.as_ref()?.form.as_ref()
    }
    fn form_box(&self) -> Option<&crate::engine::layout::Fragment> {
        let doc = self.page.as_ref()?;
        doc.form.as_ref()?;
        self.layout.boxes.iter().find(|b| {
            matches!(
                doc.items[b.item as usize],
                crate::engine::Item::Search { .. }
            )
        })
    }
    fn duck(&self) -> bool {
        self.page.as_ref().is_some_and(|d| d.filters.is_some())
    }
    fn poster(&self) -> bool {
        self.video_search()
            && self.page.as_ref().is_some_and(|d| {
                d.pictures.first().is_some_and(|p| p.card.is_none())
                    && d.items.iter().find_map(|item| {
                        if let crate::engine::Item::Image { style, .. } = item {
                            Some(style.link)
                        } else {
                            None
                        }
                    }) == Some(2)
            })
    }
    fn video_search(&self) -> bool {
        self.page.as_ref().is_some_and(|d| d.video_search.is_some())
    }
    fn position_search(&self) {
        if self.screen.full {
            unsafe {
                ShowWindow(self.search, SW_HIDE);
            }
            return;
        }
        if self.challenge.is_some() {
            return;
        }
        let s = self.screen;
        let r = if let Some(b) = self.form_box() {
            let top = b.y - self.scroll;
            if top < 0 || top + b.height > s.view() {
                unsafe {
                    ShowWindow(self.search, SW_HIDE);
                }
                return;
            }
            if self.duck() {
                lite::field(rect(b.x, s.bar() + top, b.width, b.height), self.scale())
            } else {
                rect(
                    b.x + s.px(30),
                    s.bar() + top + (b.height - s.px(24)) / 2,
                    (b.width - s.px(106)).max(12),
                    s.px(24),
                )
            }
        } else if self.video_search() {
            let Some(b) = self.layout.boxes.first() else {
                return;
            };
            let top = b.y;
            if top < 0 {
                unsafe {
                    ShowWindow(self.search, SW_HIDE);
                }
                return;
            }
            let field = youtube::field(s, s.bar() + top, b.height);
            rect(
                field.left + s.px(18),
                s.bar() + top + (b.height - s.px(25)) / 2,
                (field.right - field.left - s.px(94)).max(20),
                s.px(25),
            )
        } else if self.home() {
            s.edit(false)
        } else {
            return;
        };
        unsafe {
            MoveWindow(
                self.search,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                1,
            );
        }
    }
    fn paint(&mut self) {
        self.next_photo();
        use crate::engine::layout::Metrics;
        let s = self.screen;
        let p = |v| s.px(v);
        let f = unsafe { GetFocus() };
        let home = self.home();
        let playing = self.current_media();
        let dark = self.dark();
        let surface = if dark { 0x101114 } else { WHITE };
        let bar = Bar {
            dark,
            titles: &self.titles,
            active: self.active,
            playing: self.player.as_ref().map(|p| p.tab),
            motion: &self.motion,
            pins: &self.pins,
            tabs: &self.tabs,
            engine: self.engine(),
            show_history: self.pins_obscured(),
            home,
            hover: self.hover,
            pressed: self.caption_pressed,
            maximized: unsafe { IsZoomed(self.hwnd) != 0 },
            active_window: unsafe { GetActiveWindow() == self.hwnd },
            focus: if self.address == f {
                Action::Address
            } else if f == self.search {
                Action::Search
            } else {
                Action::None
            },
            back: self.challenge.is_some() || self.index > 0,
            forward: self.challenge.is_some() || self.index + 1 < self.history.len(),
            loading: self.loading,
            local: self.challenge.is_none()
                && (self.url().starts_with("rustotube:") || self.url().starts_with("file:")),
            private: self
                .challenge
                .as_ref()
                .is_some_and(|v| v.origin() == read_text(self.address)),
            secure: !self.failed
                && self.url().starts_with("https:")
                && read_text(self.address) == self.display_address(),
            find: self.find,
        };
        let scale = self.scale();
        let thumb = self.thumb();
        let scrollable = self.max_scroll() > 0;
        let preview = match self.hover {
            Action::Link(id) if self.form().is_some_and(|v| v.link == id) => None,
            Action::Link(1) if self.video_search() || self.check().is_some() => None,
            Action::Link(2) if self.poster() => Some(
                if self.yt_en() {
                    "Play in Rustotube"
                } else {
                    "Смотреть во встроенном плеере"
                }
                .into(),
            ),
            Action::Link(id) if self.discussion().is_some_and(|c| c.more == id) => None,
            Action::Link(id) if self.button(id).is_some() => {
                Some("Кнопка страницы · JavaScript".into())
            }
            Action::Link(id) => Some(
                self.link(id)
                    .unwrap_or_else(|| "Переход заблокирован".into()),
            ),
            _ => None,
        };
        let mut ui_fonts = std::mem::take(&mut self.ui_fonts);
        let mut page_fonts = std::mem::take(&mut self.page_fonts);
        Canvas::paint(self.hwnd, &mut ui_fonts, scale, |c, dirty| {
            if dirty.top < s.bar() {
                s.toolbar(c, &bar, self.glass.as_ref(), dirty)
            }
            if dirty.bottom <= s.bar() {
                return;
            }
            c.clip(rect(0, s.bar(), s.w, s.view()));
            if self.challenge.is_some() && s.full {
                c.fill(dirty, 0x0f0f0f);
                return;
            }
            if let Some(view) = &self.challenge
                && !self.embedded()
            {
                c.fill(dirty, surface);
                if !view.show_strip() {
                    return;
                }
                c.fill(
                    rect(0, s.bar(), s.w, p(46)),
                    if dark { 0x1b1d22 } else { 0xeff3f9 },
                );
                let close = challenge::close_button(s);
                let resume = challenge::resume_button(s);
                c.rounded(
                    resume,
                    p(16),
                    if self.hover == Action::ResumeView {
                        0x184f9c
                    } else {
                        ACCENT
                    },
                );
                c.text(resume, view.action(), p(14), MEDIUM, WHITE);
                let left = p(12);
                c.text(
                    rect(left, s.bar(), resume.left - left - p(10), p(46)),
                    &view.label(),
                    p(14),
                    MEDIUM,
                    if dark { 0xe3e6eb } else { INK },
                );
                c.rounded(
                    close,
                    p(12),
                    if self.hover == Action::Challenge {
                        ACCENT
                    } else if dark {
                        0x383d46
                    } else {
                        INK
                    },
                );
                c.text(close, "Закрыть", p(14), MEDIUM, WHITE);
                return;
            }
            let mut content = |c: &mut Canvas| {
                if home {
                    if let Some(g) = &self.glass {
                        s.home(c, &bar, dirty, g)
                    }
                    return;
                }
                if playing
                    && (!self.poster() || s.full)
                    && let Some(p) = &self.player
                {
                    if p.video && !self.overlay.is_null() {
                        c.fill(dirty, 0x090909);
                        return;
                    }
                    player::draw(c, s, p, &self.titles[self.active], self.hover, dirty);
                    return;
                }
                let Some(doc) = &self.page else {
                    c.fill(dirty, surface);
                    c.text(
                        rect(0, s.h / 2, s.w, p(32)),
                        "Загрузка…",
                        p(16),
                        0,
                        if dark { 0xb6bdc8 } else { MUTED },
                    );
                    return;
                };
                c.fill(dirty, doc.background);
                let dy = s.bar() - self.scroll;
                std::mem::swap(c.fonts, &mut page_fonts);
                if doc.video_search.is_some()
                    && doc.pictures.is_empty()
                    && doc
                        .items
                        .iter()
                        .any(|item| matches!(item, crate::engine::Item::Topic { .. }))
                {
                    youtube::welcome(c, s, dy, self.rail_width(), doc.youtube_en);
                }
                for panel in &self.layout.panels {
                    if panel.height <= 0
                        || panel.y + dy >= dirty.bottom
                        || panel.y + dy + panel.height <= dirty.top
                    {
                        continue;
                    }
                    let r = rect(panel.x, panel.y + dy, panel.width, panel.height);
                    let [t, right, b, l] = panel.edges;
                    if panel.radius > 0
                        && panel.wallpaper == 0
                        && t > 0
                        && t == right
                        && t == b
                        && t == l
                        && let Some(fill) = panel.fill
                    {
                        c.rounded(r, panel.radius, panel.ink);
                        c.rounded(inset(r, t), (panel.radius - t).max(1), fill);
                        continue;
                    }
                    if let Some(bg) = panel.fill {
                        if panel.radius > 0 {
                            c.rounded(r, panel.radius, bg)
                        } else {
                            c.fill(r, bg)
                        }
                    }
                    if panel.wallpaper != 0 {
                        self.photos.wallpaper(
                            c,
                            r,
                            &doc.pictures[panel.wallpaper as usize - 1],
                            panel.position,
                        );
                    }
                    if t > 0 {
                        c.fill(rect(r.left, r.top, panel.width, t), panel.ink)
                    }
                    if b > 0 {
                        c.fill(rect(r.left, r.bottom - b, panel.width, b), panel.ink)
                    }
                    if l > 0 {
                        c.fill(rect(r.left, r.top, l, panel.height), panel.ink)
                    }
                    if right > 0 {
                        c.fill(rect(r.right - right, r.top, right, panel.height), panel.ink)
                    }
                }
                for b in self.layout.visible(dirty.top - dy, dirty.bottom - dy) {
                    let r = rect(b.x, b.y + dy, b.width, b.height);
                    if doc.discussion.is_some()
                        && let crate::engine::Item::Span { start, style, .. } =
                            doc.items[b.item as usize]
                        && style.indent == 2
                        && style.font.flags & crate::engine::BOLD != 0
                        && start == b.start
                    {
                        youtube::initial(c, r, doc.slice(b));
                    }
                    if !intersects(r, inset(dirty, -p(8))) {
                        continue;
                    }
                    let Some(mut style) = doc.style(b) else {
                        c.fill(
                            r,
                            if doc.video_search.is_some() {
                                0x363636
                            } else {
                                0xcadad8
                            },
                        );
                        continue;
                    };
                    match doc.items[b.item as usize] {
                        crate::engine::Item::Image { id, .. } => {
                            if style.bg != doc.background {
                                c.fill(r, style.bg);
                            }
                            self.photos.draw(
                                c,
                                r,
                                &doc.pictures[id as usize],
                                self.hover == Action::Link(style.link),
                                self.images,
                                doc.video_search.is_some() || doc.showcase.is_some(),
                            );
                            if style.link == 2
                                && doc.video_search.is_some()
                                && doc.pictures[id as usize].card.is_none()
                            {
                                youtube::play(c, r, s, self.hover == Action::Link(2));
                                if let Some(error) = self.playback_error.as_deref() {
                                    youtube::unavailable(
                                        c,
                                        r,
                                        s,
                                        error,
                                        self.hover == Action::OfficialVideo,
                                        doc.youtube_en,
                                    )
                                }
                            }
                            continue;
                        }
                        crate::engine::Item::Topic { topic, .. } => {
                            youtube::topic(
                                c,
                                r,
                                topic as usize,
                                self.hover == Action::Link(style.link),
                                doc.youtube_en,
                            );
                            continue;
                        }
                        crate::engine::Item::Search { .. } if doc.video_search.is_none() => {
                            let Some(form) = doc.form.as_ref() else {
                                continue;
                            };
                            if let Some(filters) = &doc.filters {
                                lite::draw(c, r, filters, self.search);
                                continue;
                            }
                            let active = f == self.search || self.hover == Action::Link(form.link);
                            c.fill(r, if active { 0x3366cc } else { 0x72777d });
                            c.fill(inset(r, 1), WHITE);
                            c.icon(
                                rect(r.left + p(4), r.top, p(22), b.height),
                                if doc.check.is_some() {
                                    "\u{e72e}"
                                } else {
                                    "\u{e721}"
                                },
                                p(14),
                                MUTED,
                            );
                            let value = read_text(self.search);
                            c.left(
                                rect(r.left + p(31), r.top, (b.width - p(108)).max(1), b.height),
                                if value.is_empty() { &form.hint } else { &value },
                                p(14),
                                crate::engine::SANS,
                                MUTED,
                            );
                            if b.width > p(116) {
                                let btn = rect(r.right - p(66), r.top + 1, p(65), b.height - 2);
                                c.fill(btn, 0xf8f9fa);
                                c.fill(rect(btn.left, r.top, 1, b.height), 0x72777d);
                                c.text(
                                    btn,
                                    if doc.check.is_some() {
                                        "Готово"
                                    } else {
                                        "Найти"
                                    },
                                    p(14),
                                    crate::engine::SANS | 1,
                                    0x34373c,
                                )
                            }
                            continue;
                        }
                        crate::engine::Item::Search { .. } => {
                            continue;
                        }
                        _ => {}
                    }
                    if style.bg != doc.background {
                        c.fill(r, style.bg)
                    }
                    if self.hover == Action::Link(style.link) {
                        style.font.flags |= crate::engine::UNDER;
                        style.fg = if doc.background < 0x444444 {
                            0xaed6ff
                        } else {
                            0x0056b3
                        }
                    }
                    if let Some((i, j)) = self.selection.or(self.matched)
                        && b.start < j
                        && b.end > i
                    {
                        let x = c.width(
                            style.font,
                            &doc.text[b.start as usize..i.max(b.start) as usize],
                        );
                        let end = c.width(
                            style.font,
                            &doc.text[b.start as usize..j.min(b.end) as usize],
                        );
                        c.fill(
                            rect(b.x + x, b.y + dy, end - x, b.height),
                            if self.selection.is_some() {
                                0xade7dd
                            } else {
                                0xffdd71
                            },
                        );
                        style.fg = INK;
                    }
                    c.run(r, doc.slice(b), style);
                }
                std::mem::swap(c.fonts, &mut page_fonts);
                if let Some(g) = &doc.showcase {
                    showcase::draw(c, doc, g, &self.layout, s, dy);
                }
                if self.embedded() {
                    c.fill(rect(0, s.bar(), s.w, self.yt_top()), 0x0f0f0f);
                    let a = challenge::resume_button(s);
                    let b = challenge::close_button(s);
                    c.left(
                        rect(p(28), a.top, a.left - p(44), p(34)),
                        "YouTube   ·   Официальный плеер",
                        p(16),
                        MEDIUM,
                        WHITE,
                    );
                    for (r, label, action) in [
                        (a, "На весь экран", Action::ResumeView),
                        (b, "Закрыть", Action::Challenge),
                    ] {
                        c.rounded(
                            r,
                            p(17),
                            if self.hover == action {
                                0x454545
                            } else {
                                0x292929
                            },
                        );
                        c.text(r, label, p(14), MEDIUM, WHITE)
                    }
                } else if self.video_search() {
                    self.draw_youtube(c, f == self.search);
                }
                if scrollable && !s.full {
                    c.rounded(
                        thumb,
                        p(4),
                        if self.hover == Action::Track {
                            ACCENT
                        } else {
                            0xa3b9b6
                        },
                    )
                }
                let note = if let Some(url) = preview.as_deref() {
                    Some(url)
                } else if let Some(provider) = doc.widget.as_deref() {
                    if self.challenge.is_some() || self.has_challenge() {
                        let button = challenge::launch_button(s);
                        c.rounded(
                            button,
                            p(14),
                            if self.hover == Action::Challenge {
                                ACCENT
                            } else {
                                INK
                            },
                        );
                        c.text(
                            button,
                            &if provider == net::COMPAT {
                                "Открыть интерактивную страницу  →".to_owned()
                            } else if provider == challenge::SHORTS {
                                "YouTube Shorts  →".to_owned()
                            } else if provider == "Google" {
                                "Google  ·  Показать результаты  →".to_owned()
                            } else {
                                format!("{provider}  ·  Открыть проверку  →")
                            },
                            p(15),
                            MEDIUM,
                            WHITE,
                        );
                        if let Some(msg) = self.notice {
                            let r = rect(p(12), button.top - p(42), s.w - p(24), p(36));
                            c.rounded(r, p(8), 0xffeee2);
                            c.text(r, msg, p(13), MEDIUM, INK)
                        }
                        None
                    } else {
                        Some("Для встроенной проверки нужен HTTPS на стандартном порту")
                    }
                } else if doc.limited || self.layout.limited {
                    Some("Показана часть страницы: достигнут лимит движка")
                } else {
                    None
                };
                if let Some(text) = note {
                    let w = ((text.len().min(120) as i32) * p(8) + p(32)).min(s.w - p(36));
                    let r = rect(p(10), s.h - p(40), w, p(30));
                    c.rounded(r, p(7), INK);
                    c.text(r, text, p(13), 0, WHITE)
                }
            };
            content(c);
            self.draw_suggestions(c);
            if self.modes.mini
                && let Some(pl) = &self.player
            {
                modes::mini_controls(c, s, pl.status.playing, pl.status.muted, self.hover);
            }
        });
        self.ui_fonts = ui_fonts;
        self.page_fonts = page_fonts;
    }
}

// Linear search over UTF-16 units, preserving offsets for highlighting.
fn find(text: &[u16], q: &str, start: usize) -> Option<(u32, u32)> {
    fn fold(u: u16) -> u16 {
        char::from_u32(u as u32)
            .and_then(|c| c.to_lowercase().next())
            .map_or(u, |c| c as u16)
    }
    let key: Vec<_> = q.encode_utf16().map(fold).collect();
    if key.is_empty() {
        return None;
    }
    let mut skip = vec![0; key.len()];
    let next = |mut j: usize, c: u16, skip: &[usize]| {
        while j > 0 && key[j] != c {
            j = skip[j - 1]
        }
        j + usize::from(key[j] == c)
    };
    for i in 1..key.len() {
        skip[i] = next(skip[i - 1], key[i], &skip)
    }
    let mut j = 0;
    let mut first = None;
    for (i, &c) in text.iter().enumerate() {
        j = next(j, fold(c), &skip);
        if j == key.len() {
            let at = i + 1 - j;
            let hit = (at as u32, (i + 1) as u32);
            if at >= start {
                return Some(hit);
            }
            first.get_or_insert(hit);
            j = skip[j - 1]
        }
    }
    first
}
#[cfg(test)]
mod tests {
    #[test]
    fn search_wraps() {
        let t: Vec<_> = "🍀Тест — тест".encode_utf16().collect();
        assert_eq!(super::find(&t, "тест", 3), Some((9, 13)));
        assert_eq!(super::find(&t, "ТЕСТ", 13), Some((2, 6)));
    }
}
