use super::*;
use std::cell::RefCell;
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::HiDpi::*};

// A single UI thread. Win32 can send messages synchronously during a callback;
// never turn a raw window pointer into an aliased &mut Browser.
thread_local! {static APP:RefCell<Option<Browser>>=const{ RefCell::new(None) };}
fn app<R>(f: impl FnOnce(&mut Browser) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}
fn down(key: u16) -> bool {
    unsafe { GetKeyState(key as i32) < 0 }
}
fn word_start(buf: &[u16], pos: usize) -> usize {
    let mut i = pos.min(buf.len());
    let space = |c: u16| char::from_u32(c.into()).is_some_and(char::is_whitespace);
    while i > 0 && space(buf[i - 1]) {
        i -= 1;
    }
    while i > 0 && !space(buf[i - 1]) {
        i -= 1;
    }
    i
}
fn delete_word(edit: HWND) {
    unsafe {
        let mut start = 0u32;
        let mut end = 0u32;
        SendMessageW(
            edit,
            EM_GETSEL,
            (&mut start as *mut u32) as usize,
            (&mut end as *mut u32) as isize,
        );
        if start == end {
            let buf = wide(&read_text(edit));
            SendMessageW(
                edit,
                EM_SETSEL,
                word_start(&buf, start as usize),
                end as isize,
            );
        }
        SendMessageW(edit, EM_REPLACESEL, 1, w!("") as isize);
    }
}
impl Browser {
    fn key(&mut self, k: u16) -> bool {
        if k == VK_F11 {
            self.toggle_window();
            return true;
        }
        if k == VK_ESCAPE && self.scrubbing() {
            self.finish_seek(false);
            return true;
        }
        if k == VK_ESCAPE && self.screen.fullscreen() {
            self.leave_window();
            return true;
        }
        if k == VK_ESCAPE && self.challenge.is_some() {
            if let Some(v) = &self.challenge {
                set_text(self.address, &v.origin());
            }
            return true;
        }
        let f = unsafe { GetFocus() };
        let editing = f == self.search || f == self.address;
        if editing && self.suggestion_key(k) {
            return true;
        }
        let ctrl = down(VK_CONTROL);
        let alt = down(VK_MENU);
        if self.screen.window_full
            && (matches!(k, VK_F6 | VK_F3 | VK_TAB)
                || ctrl && matches!(k, VK_L | VK_K | VK_F | VK_T | VK_N | VK_P))
        {
            self.leave_window();
        }
        if self.screen.full && (ctrl || alt || matches!(k, VK_F6 | VK_TAB)) {
            self.exit_full();
        }
        if editing && ctrl && !alt && k == VK_BACK {
            delete_word(f);
            return true;
        }
        if alt {
            match k {
                VK_LEFT => self.travel(-1),
                VK_RIGHT => self.travel(1),
                VK_HOME => self.visit(HOME.into()),
                _ => return false,
            }
        } else if ctrl {
            match k {
                VK_D => self.pin_current(),
                VK_P | VK_N if down(VK_SHIFT) => self.add_tab(true),
                VK_T => self.new_tab(),
                VK_W => self.close_tab(self.active),
                VK_O => self.select_file(),
                VK_TAB => self.switch_tab(
                    (self.active
                        + if down(VK_SHIFT) {
                            self.tabs.len() - 1
                        } else {
                            1
                        })
                        % self.tabs.len(),
                ),
                VK_L | VK_K => self.act(Action::Address),
                VK_R => self.travel(0),
                VK_A if editing => focus(f),
                VK_A => {
                    if let Some(d) = &self.page {
                        self.selection = Some((0, d.text.len() as u32))
                    }
                }
                VK_C if !editing => self.copy(),
                VK_F => {
                    if self.find {
                        focus(self.address)
                    } else {
                        self.toggle_find()
                    }
                }
                VK_OEM_PLUS | VK_ADD => self.zoom(10),
                VK_OEM_MINUS | VK_SUBTRACT => self.zoom(-10),
                VK_0 | VK_NUMPAD0 => self.zoom(0),
                _ => return false,
            }
        } else {
            match k {
                VK_I if !editing && self.current_media() => self.minimize_video(),
                VK_I if !editing && self.modes.mini => self.restore_video(),
                VK_F1 => self.visit(GUIDE.into()),
                VK_F5 => self.travel(0),
                VK_F6 => self.act(Action::Address),
                VK_F3 => {
                    if self.find {
                        self.find_next()
                    } else {
                        self.toggle_find()
                    }
                }
                VK_TAB => {
                    if f == self.address && self.home() {
                        self.act(Action::Search)
                    } else if editing {
                        unsafe {
                            SetFocus(self.hwnd);
                        }
                    } else {
                        focus(self.address)
                    }
                }
                VK_RETURN if editing => self.act(if f == self.search {
                    Action::Submit
                } else {
                    Action::Go
                }),
                VK_ESCAPE
                    if self.current_media() && self.player.as_ref().is_some_and(|p| p.settings) =>
                {
                    self.act(Action::Settings)
                }
                VK_ESCAPE => {
                    self.selection = None;
                    if self.find {
                        self.toggle_find()
                    } else if self.loading {
                        self.stop()
                    } else {
                        self.sync_address();
                        unsafe {
                            SetFocus(self.hwnd);
                        }
                    }
                }
                _ if editing => return false,
                VK_LEFT if self.current_media() => self.skip(-5000),
                VK_RIGHT if self.current_media() => self.skip(5000),
                VK_SPACE if self.current_media() => self.act(Action::Play),
                VK_C if self.current_media() => self.toggle_cc(),
                VK_S if self.current_media() => self.act(Action::Settings),
                VK_M if self.current_media() => self.act(Action::Mute),
                VK_HOME => self.scroll_to(0),
                VK_END => self.scroll_to(self.max_scroll()),
                VK_UP => self.wheel(-self.screen.px(48)),
                VK_DOWN => self.wheel(self.screen.px(48)),
                VK_PRIOR => self.wheel(24 - self.screen.view()),
                VK_NEXT | VK_SPACE => self.wheel(self.screen.view() - 24),
                _ => return false,
            }
        }
        if unsafe { GetFocus() } != self.search {
            unsafe {
                ShowWindow(self.search, SW_HIDE);
            }
        }
        self.redraw();
        true
    }
    fn press_caption(&mut self, a: Action) {
        self.caption_pressed = a;
        self.hover = a;
        self.dirty(self.screen.area(a));
        unsafe {
            SetCapture(self.hwnd);
        }
    }
    fn event(&mut self, msg: u32, wp: usize, lp: isize) -> Option<isize> {
        let x = lp as i16 as i32;
        let y = (lp >> 16) as i16 as i32;
        match msg {
            WM_SETTINGCHANGE | WM_THEMECHANGED => self.update_theme(),
            WM_TIMER if wp == motion::ANIMATE => self.frame(),
            WM_TIMER if wp == challenge::TIMER => self.check_challenge(),
            WM_TIMER if wp == DOM_TICK => self.dom_tick(),
            WM_TIMER if wp == player::TICK => self.tick_media(),
            WM_NCHITTEST => {
                let mut pt = POINT { x, y };
                unsafe {
                    ScreenToClient(self.hwnd, &mut pt);
                }
                let (x, y) = (pt.x, pt.y);
                let s = self.screen;
                if s.fullscreen() {
                    return Some(HTCLIENT as isize);
                }
                let margin = s.px(6);
                if unsafe { IsZoomed(self.hwnd) } == 0 {
                    let (l, r, t, b) =
                        (x < margin, x >= s.w - margin, y < margin, y >= s.h - margin);
                    let edge = match (l, r, t, b) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, ..) => HTLEFT,
                        (_, true, ..) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (_, _, _, true) => HTBOTTOM,
                        _ => 0,
                    };
                    if edge != 0 {
                        return Some(edge as isize);
                    }
                }
                // Windows 11 exposes Snap Layouts for a nonclient maximize target.
                if inside(s.area(Action::Maximize), x, y) {
                    return Some(HTMAXBUTTON as isize);
                }
                if y < s.px(56) && self.hit(x, y) == Action::None {
                    return Some(HTCAPTION as isize);
                }
                return Some(HTCLIENT as isize);
            }
            WM_NCMOUSEMOVE if wp == HTMAXBUTTON as usize => {
                let mut pos = POINT { x, y };
                unsafe {
                    ScreenToClient(self.hwnd, &mut pos);
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    TrackMouseEvent(&mut track);
                }
                self.motion(pos.x, pos.y);
                return None;
            }
            WM_NCMOUSELEAVE if self.hover == Action::Maximize => {
                self.motion(-1, -1);
                return None;
            }
            WM_NCLBUTTONDOWN if wp == HTMAXBUTTON as usize => self.press_caption(Action::Maximize),
            WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE
                if self.caption_pressed != Action::None =>
            {
                let a = std::mem::take(&mut self.caption_pressed);
                let run = msg == WM_LBUTTONUP && self.hit(x, y) == a;
                if msg != WM_CAPTURECHANGED {
                    unsafe {
                        ReleaseCapture();
                    }
                }
                self.hover = Action::None;
                self.dirty(self.screen.area(a));
                if run {
                    self.act(a)
                }
            }
            net::READY => self.ready(),
            photos::DONE => self.photo_ready(),
            WM_SIZE => self.resize(),
            WM_PAINT => self.paint(),
            WM_COMMAND => {
                let n = (wp >> 16) as u32;
                if n == EN_SETFOCUS && lp as HWND == self.address {
                    unsafe {
                        ShowWindow(self.search, SW_HIDE);
                    }
                }
                if matches!(n, EN_CHANGE | EN_SETFOCUS | EN_KILLFOCUS) {
                    self.sync_suggestions();
                }
                if n == EN_SETFOCUS || n == EN_KILLFOCUS {
                    self.redraw()
                } else if n == EN_CHANGE {
                    if self.find {
                        self.matched = None;
                        self.redraw()
                    } else if lp as HWND == self.address {
                        self.dirty(self.screen.area(Action::Address))
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp >> 16) as i16 as i32;
                if down(VK_CONTROL) {
                    self.zoom(delta.signum() * 10)
                } else if self
                    .challenge
                    .as_ref()
                    .is_some_and(|view| view.feed_wheel(POINT { x, y }, delta))
                    || self.video_search() && self.rail_scroll(x, y, delta)
                {
                    return Some(0);
                } else if self.page.is_some() {
                    self.wheel(-self.screen.px(96) * delta / 120)
                }
            }
            WM_RBUTTONUP if self.home() => {
                if let Action::Quick(i) = self.hit(x, y) {
                    self.unpin(i)
                }
            }
            WM_LBUTTONDOWN => {
                let hit = self.hit(x, y);
                if matches!(hit, Action::Close | Action::Minimize | Action::Maximize) {
                    self.press_caption(hit);
                    return Some(0);
                }
                if self.suggestion_click(x, y) {
                    return Some(0);
                }
                self.restore_pointer();
                self.motion.cancel();
                let mut a = self.hit(x, y);
                if matches!(
                    a,
                    Action::Challenge | Action::ResumeView | Action::SignIn | Action::OfficialVideo
                ) {
                    self.act(a);
                    return Some(0);
                }
                if self.embedded() && matches!(a, Action::Link(_)) {
                    self.act(a);
                    return Some(0);
                }
                if self.challenge.is_some() && y >= self.screen.bar() && a != Action::Track {
                    return Some(0);
                }
                if a == Action::Refresh && (self.find || unsafe { GetFocus() } == self.address) {
                    a = Action::Go
                }
                if self.current_media() && self.on_video(x, y) && a != Action::Track {
                    self.reveal_controls();
                    if a == Action::Volume {
                        self.change_volume(x);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    } else if a == Action::Seek {
                        self.preview_seek(x);
                        if self.scrubbing() {
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        }
                    } else {
                        self.act(a)
                    }
                    return Some(0);
                }
                if let Action::Link(id) = a
                    && self.duck()
                    && self.form().is_some_and(|f| f.link == id)
                    && self.lite_click(x, y)
                {
                    return Some(0);
                }
                if let Action::Link(id) = a
                    && !self.duck()
                    && self.form().is_some_and(|f| f.link == id)
                    && self
                        .form_box()
                        .is_some_and(|b| x >= b.x + b.width - self.screen.px(66))
                {
                    self.act(Action::Submit);
                    return Some(0);
                }
                if a == Action::Link(1) && self.video_search() {
                    let field = youtube::field(self.screen, 0, 0);
                    if x < self.screen.px(66) {
                        self.toggle_rail();
                        return Some(0);
                    }
                    if x < self.screen.px(174) {
                        self.visit("https://www.youtube.com/".into());
                        return Some(0);
                    }
                    if x < field.left || x > field.right {
                        return Some(0);
                    }
                    if x >= field.right - self.screen.px(62) {
                        self.act(Action::Submit);
                        return Some(0);
                    }
                }
                if a != Action::Search && a != Action::Submit {
                    unsafe {
                        ShowWindow(self.search, SW_HIDE);
                    }
                }
                unsafe {
                    SetFocus(self.hwnd);
                }
                if matches!(
                    a,
                    Action::Rail(_)
                        | Action::Play
                        | Action::Mute
                        | Action::CloseMini
                        | Action::RestoreVideo
                ) {
                    self.act(a);
                    return Some(0);
                }
                if a == Action::Track {
                    let r = self.thumb();
                    if y >= r.top && y < r.bottom {
                        self.drag = Some(y - r.top);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    } else {
                        self.scroll_to(
                            self.scroll
                                + if y < r.top {
                                    -self.screen.view()
                                } else {
                                    self.screen.view()
                                },
                        )
                    }
                } else if self.page.is_some() && y >= self.screen.bar() {
                    self.selection = None;
                    self.selecting = Some((self.caret(x, y), a));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                } else {
                    self.act(a)
                }
                self.redraw()
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE if self.adjusting_volume() => {
                if msg == WM_LBUTTONUP {
                    self.change_volume(x);
                }
                self.finish_volume();
            }
            WM_MOUSEMOVE if self.adjusting_volume() => self.change_volume(x),
            WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE if self.scrubbing() => {
                if msg == WM_LBUTTONUP {
                    self.preview_seek(x);
                }
                self.finish_seek(msg == WM_LBUTTONUP);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                let picked = self.selecting.take();
                let dragging = self.drag.take().is_some();
                if msg == WM_LBUTTONUP && (dragging || picked.is_some()) {
                    unsafe {
                        ReleaseCapture();
                    }
                    if let Some((_, a @ Action::Link(_))) = picked
                        && self.selection.is_none()
                        && a == self.hit(x, y)
                    {
                        self.act(a)
                    }
                }
            }
            WM_XBUTTONDOWN => {
                self.travel(if wp >> 16 == 1 { -1 } else { 1 });
                return Some(1);
            }
            WM_ACTIVATE if self.screen.full => {
                let active = wp & 0xffff != 0;
                self.fullscreen_layer(active);
                self.reveal_controls();
                return None;
            }
            WM_ACTIVATE => {
                self.dirty(rect(
                    self.screen.w - self.screen.px(138),
                    0,
                    self.screen.px(138),
                    self.screen.px(60),
                ));
                return None;
            }
            WM_SETCURSOR if self.pointer_hidden() => {
                unsafe {
                    SetCursor(null_mut());
                }
                return Some(1);
            }
            WM_MOUSEMOVE if self.scrubbing() => {
                self.preview_seek(x);
            }
            WM_MOUSEMOVE => {
                if self.screen.full && !self.moved() {
                    return Some(0);
                }
                if self.screen.full {
                    self.restore_pointer();
                }
                if self.current_media() && self.on_video(x, y) {
                    self.reveal_controls();
                }
                self.motion(x, y);
                unsafe {
                    let cursor = match self.hover {
                        Action::None
                            if self
                                .layout
                                .hit(x, y - self.screen.bar() + self.scroll)
                                .is_some()
                                && y >= self.screen.bar() =>
                        {
                            IDC_IBEAM
                        }
                        Action::None
                        | Action::Track
                        | Action::Minimize
                        | Action::Maximize
                        | Action::Close => IDC_ARROW,
                        Action::Address | Action::Search => IDC_IBEAM,
                        _ => IDC_HAND,
                    };
                    SetCursor(LoadCursorW(null_mut(), cursor));
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    TrackMouseEvent(&mut t);
                }
            }
            WM_MOUSELEAVE if self.selecting.is_none() && self.drag.is_none() => self.motion(-1, -1),
            _ => return None,
        }
        Some(0)
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE if wp != 0 => {
                if IsZoomed(hwnd) != 0 {
                    let nc = &mut *(lp as *mut NCCALCSIZE_PARAMS);
                    let pad =
                        GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                    nc.rgrc[0] = inset(nc.rgrc[0], pad);
                }
                return 0;
            }
            WM_CLOSE => {
                app(|b| b.close_challenge());
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_CTLCOLOREDIT => {
                // EDIT repaints synchronously while APP may already be borrowed.
                // Store the palette on the child, not in the parent callback.
                let bg = GetWindowLongPtrW(lp as HWND, GWLP_USERDATA) as u32;
                if matches!(bg, 0x121212 | 0x191919 | theme::FIELD) {
                    SetTextColor(wp as _, rgb(WHITE));
                    SetBkColor(wp as _, rgb(bg));
                    SetDCBrushColor(wp as _, rgb(bg));
                    return GetStockObject(DC_BRUSH) as isize;
                }
                SetTextColor(wp as _, rgb(INK));
                SetBkColor(wp as _, rgb(WHITE));
                return GetStockObject(WHITE_BRUSH) as isize;
            }
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForSystem() as i32;
                // WM_GETMINMAXINFO supplies a writable MINMAXINFO for this call.
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: 604 * dpi / 96,
                    y: 474 * dpi / 96,
                };
                return 0;
            }
            _ => {}
        }
        if let Some(Some(result)) = app(|a| a.event(msg, wp, lp)) {
            return result;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let dpi = GetDpiForSystem() as i32;
        let instance = GetModuleHandleW(null());
        let name = w!("RustotubeWindow");
        let class = WNDCLASSW {
            hInstance: instance,
            hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
            lpfnWndProc: Some(proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let width = (1160 * dpi / 96).min(sw - 32);
        let height = (810 * dpi / 96).min(sh - 90);
        let hwnd = CreateWindowExW(
            0,
            name,
            w!("Rustotube"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (sw - width) / 2,
            (sh - height) / 2 - 20,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            MessageBoxW(
                null_mut(),
                w!("Не удалось создать окно"),
                name,
                MB_ICONERROR,
            );
            return;
        }
        let _icons = window_icons(hwnd);
        use windows_sys::Win32::Graphics::Dwm::*;
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            4,
        );
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        APP.with(|v| v.replace(Some(Browser::new(hwnd, dpi))));

        if let Some(input) = std::env::args().skip(1).find(|s| s != "--manual-checks") {
            app(|a| {
                if let Some(url) = media::local_path(std::path::Path::new(&input)) {
                    a.visit(url)
                } else {
                    a.navigate(&input)
                }
            });
        }
        app(|a| {
            if a.home() && a.glass.is_none() {
                a.glass = Some(Glass::new(a.dark()));
            }
        });
        ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        UpdateWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MOUSEWHEEL
            ) {
                app(|a| {
                    if let Some(v) = &a.challenge {
                        v.touch()
                    }
                });
            }
            // Wheel events targeted at the embedded player's child are page scrolling,
            // not a change to the video's time or size. Leave other profiles alone.
            if msg.message == WM_MOUSEWHEEL
                && msg.hwnd != hwnd
                && IsChild(hwnd, msg.hwnd) != 0
                && app(|b| b.embedded() && !b.screen.full) == Some(true)
            {
                SendMessageW(hwnd, WM_MOUSEWHEEL, msg.wParam, msg.lParam);
                continue;
            }
            // Never turn keyboard input from the verification view into Rustotube commands.
            if app(|b| b.challenge.is_some() && msg.hwnd != b.hwnd && msg.hwnd != b.address)
                == Some(true)
            {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
            if msg.message == WM_KEYDOWN
                && msg.wParam == VK_F11 as usize
                && msg.lParam & (1 << 30) != 0
            {
                continue;
            }
            if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                && app(|a| {
                    let result = a.key(msg.wParam as u16);
                    if result {
                        a.sync_suggestions();
                    }
                    result
                }) == Some(true)
            {
                continue;
            }
            // EDIT accepts DEL as a printable square on Ctrl+Backspace.
            if msg.message == WM_CHAR
                && (msg.wParam == 127
                    || (msg.wParam < 32 && !matches!(msg.wParam, 1 | 3 | 8 | 22 | 24 | 26)))
            {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if matches!(msg.message, WM_KEYDOWN | WM_LBUTTONDOWN | WM_LBUTTONUP) {
                app(|b| b.sync_suggestions());
            }
        }
        APP.with(|v| v.take());
        challenge::finish();
    }
}

#[test]
fn deletes_utf16_word() {
    let v = wide("тест 😃123  ");
    assert_eq!(word_start(&v, v.len() - 1), 5);
    assert_eq!(word_start(&v, 0), 0);
}

// A disabled, click-through layered child is composited by DWM over the EVR
// surface. Paint only the short controls strip, never copy the video frame.
pub(super) fn overlay(parent: HWND) -> HWND {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = w!("RustotubeControls");
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(overlay_proc),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let child = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE,
            name,
            null(),
            WS_CHILD | WS_DISABLED,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            instance,
            null(),
        );
        if !child.is_null()
            && SetLayeredWindowAttributes(
                child,
                rgb(player::OVERLAY_KEY),
                218,
                LWA_COLORKEY | LWA_ALPHA,
            ) == 0
        {
            DestroyWindow(child);
            return null_mut();
        }
        child
    }
}
unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as isize,
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                if app(|b| {
                    let Some(p) = &b.player else {
                        let mut ps = PAINTSTRUCT::default();
                        BeginPaint(hwnd, &mut ps);
                        EndPaint(hwnd, &ps);
                        return;
                    };
                    let mut r = RECT::default();
                    GetClientRect(hwnd, &mut r);
                    let s = Screen {
                        w: r.right,
                        h: r.bottom,
                        ..b.screen
                    };
                    let sc = b.scale();
                    Canvas::paint(hwnd, &mut b.ui_fonts, sc, |c, dirty| {
                        player::draw(c, s, p, "", b.hover, dirty)
                    });
                })
                .is_none()
                {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    EndPaint(hwnd, &ps);
                }
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
