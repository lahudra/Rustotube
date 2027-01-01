use super::*;
use crate::engine::BOLD;
use crate::media::Player;
pub const TICK: usize = 71;
pub(super) const OVERLAY_KEY: u32 = 0x090909;
fn seek_position(x: i32, r: RECT, duration: u64) -> u64 {
    let span = (r.right - r.left - 1).max(1);
    duration * (x - r.left).clamp(0, span) as u64 / span as u64
}
#[test]
fn seek_is_relative_to_surface_and_clamped() {
    let r = rect(30, 0, 101, 20);
    assert_eq!(seek_position(-100, r, 60000), 0);
    assert_eq!(seek_position(80, r, 60000), 30000);
    assert_eq!(seek_position(150, r, 60000), 60000);
}
fn time(ms: u64) -> String {
    let s = ms / 1000;
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}
// Keep decoded dimensions fixed while scrolling: crop the child window, never
// rescale a partially visible frame or allocate another video surface.
pub(super) fn clip_child(child: HWND, frame: RECT, top: i32) {
    let cut = (top - frame.top).clamp(0, (frame.bottom - frame.top).max(0));
    unsafe {
        let region = if cut == 0 {
            null_mut()
        } else {
            CreateRectRgn(0, cut, frame.right - frame.left, frame.bottom - frame.top)
        };
        if SetWindowRgn(child, region, 1) == 0 && !region.is_null() {
            DeleteObject(region);
        }
    }
}
fn video_viewport(frame: RECT, top: i32, reserve: i32) -> (i32, i32) {
    let height = (frame.bottom - frame.top - reserve).max(1);
    (height, (top - frame.top).clamp(0, height))
}
#[test]
fn scroll_clips_without_resizing_the_decoder() {
    let frame = rect(30, 140, 1280, 720);
    for (scroll, cut) in [(0, 0), (100, 80), (660, 640), (999, 720)] {
        let moved = offset(frame, -scroll);
        let (height, crop) = video_viewport(moved, 120, 0);
        assert_eq!(height, 720);
        assert_eq!(crop, cut);
        assert_eq!(moved.top + crop + height - crop, frame.bottom - scroll);
    }
}
impl Browser {
    pub fn current_media(&self) -> bool {
        !self.modes.mini && self.player.as_ref().is_some_and(|p| p.tab == self.active)
    }
    pub fn end_media(&mut self) {
        self.finish_volume();
        self.finish_seek(false);
        self.exit_full();
        self.modes.mini = false;
        self.screen.clean = false;
        if !self.overlay.is_null() {
            unsafe {
                DestroyWindow(self.overlay);
                self.overlay = null_mut();
            }
        }
        unsafe {
            KillTimer(self.hwnd, TICK);
            ShowWindow(self.viewport, SW_HIDE);
        }
        if self.player.take().is_some() {
            self.reset_surface()
        }
    }
    // The previous EVR may have left a swap chain associated with its HWND.
    fn reset_surface(&mut self) {
        unsafe {
            DestroyWindow(self.video);
        }
        self.video = Self::surface(self.viewport);
    }
    pub fn start_media(&mut self, url: String, mime: &str) {
        self.loading = false;
        if let Some(p) = &self.player
            && !self.modes.mini
            && p.tab != self.active
        {
            // A replacement should not re-start the old player when returning to its tab.
            self.titles[p.tab] = "Плеер остановлен".into();
            self.tabs[p.tab].stopped = true;
        }
        self.end_media();
        self.history[self.index].url = url.clone();
        self.sync_address();
        match Player::start(self.video, self.active, &url, mime, Default::default()) {
            Ok(p) => {
                self.player = Some(p);
                self.overlay = window::overlay(self.hwnd);
                self.reveal_controls();
                self.position_video();
                self.media_title();
                unsafe {
                    SetTimer(self.hwnd, TICK, 160, None);
                }
                self.redraw()
            }
            Err(e) => self.show_doc(
                Document::message(
                    "Плеер недоступен",
                    &format!("Не удалось запустить процесс с ограничением памяти: {e}"),
                ),
                true,
            ),
        }
    }
    pub fn media_title(&mut self) {
        if self.url().starts_with("https://www.youtube.com/watch?") {
            set_text(
                self.hwnd,
                &format!("{} — Rustotube", self.titles[self.active]),
            );
            return;
        }
        let url = self.url().split(['?', '#']).next().unwrap_or_default();
        let title =
            percent_encoding::percent_decode_str(url.rsplit('/').next().unwrap_or("Медиаплеер"))
                .decode_utf8_lossy();
        let title: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(130)
            .collect();
        set_text(self.hwnd, &format!("{title} — Rustotube"));
        self.titles[self.active] = title;
    }
    pub(super) fn media_bounds(&self) -> RECT {
        let s = self.screen;
        if !s.full
            && self.poster()
            && let Some(b) = self.layout.boxes.iter().find(|b| {
                matches!(
                    self.page.as_ref().unwrap().items[b.item as usize],
                    crate::engine::Item::Image { id: 0, .. }
                )
            })
        {
            return rect(b.x, s.bar() + b.y - self.scroll, b.width, b.height);
        }
        rect(0, s.bar(), s.w, s.view())
    }
    pub(super) fn video_top(&self) -> i32 {
        if self.screen.full {
            0
        } else if self.poster() {
            self.screen.bar() + self.yt_top()
        } else {
            self.screen.bar()
        }
    }
    pub(super) fn on_video(&self, x: i32, y: i32) -> bool {
        y >= self.video_top() && inside(self.media_bounds(), x, y)
    }
    pub(super) fn media_screen(&self, r: RECT) -> Screen {
        Screen {
            w: r.right - r.left,
            h: r.bottom - r.top,
            ..self.screen
        }
    }
    pub(super) fn redraw_overlay(&self) {
        if !self.overlay.is_null() {
            unsafe {
                InvalidateRect(self.overlay, null(), 0);
            }
        }
    }
    pub fn position_video(&self) {
        self.place_video(false)
    }
    pub(super) fn place_video(&self, scrolling: bool) {
        let s = self.screen;
        unsafe {
            if !self.overlay.is_null()
                && (!self.current_media()
                    || !self.player.as_ref().is_some_and(|p| p.video)
                    || self.screen.clean && !self.player.as_ref().is_some_and(|p| p.cc))
            {
                ShowWindow(self.overlay, SW_HIDE);
            }
            if self.modes.mini
                && let Some(p) = &self.player
            {
                let r = modes::mini(s);
                let height = (r.bottom - r.top - s.px(36)).max(1);
                SetWindowPos(
                    self.video,
                    HWND_TOP,
                    0,
                    0,
                    r.right - r.left,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    self.viewport,
                    HWND_TOP,
                    r.left,
                    r.top,
                    r.right - r.left,
                    (r.bottom - r.top - s.px(36)).max(1),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                p.send("update");
            } else if let Some(p) = &self.player
                && p.video
                && p.tab == self.active
            {
                let r = self.media_bounds();
                let top = self.video_top();
                if r.bottom <= top || r.top >= s.h {
                    ShowWindow(self.viewport, SW_HIDE);
                    if !self.overlay.is_null() {
                        ShowWindow(self.overlay, SW_HIDE);
                    }
                    return;
                }
                let h = panel(s, p).min(r.bottom - r.top);
                let reserve = if self.overlay.is_null() { h } else { 0 };
                let (height, crop) = video_viewport(r, top, reserve);
                // Media Foundation may repaint the entire target HWND. Clip its parent
                // instead of moving the swap chain across the browser's controls.
                SetWindowPos(
                    self.video,
                    HWND_TOP,
                    0,
                    -crop,
                    r.right - r.left,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    self.viewport,
                    HWND_TOP,
                    r.left,
                    r.top + crop,
                    r.right - r.left,
                    height - crop,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                if !self.overlay.is_null() && h > 0 {
                    SetWindowPos(
                        self.overlay,
                        HWND_TOP,
                        r.left,
                        r.bottom - h,
                        r.right - r.left,
                        h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    clip_child(
                        self.overlay,
                        rect(r.left, r.bottom - h, r.right - r.left, h),
                        top,
                    );
                    self.redraw_overlay();
                }
                if !scrolling {
                    p.send("update");
                }
            } else {
                ShowWindow(self.viewport, SW_HIDE);
            }
        }
    }
    pub fn tick_media(&mut self) {
        self.fade_controls();
        let Some(p) = &mut self.player else { return };
        let s = self.screen;
        let ready = p.status.ready;
        if let Err(e) = p.poll() {
            if let Some(resume) = p.fallback.take() {
                self.switch_stream(resume, None);
                return;
            }
            let decoder_failure = e.starts_with("Ошибка плеера")
                || e == "Поток остановился"
                || e.starts_with("Плеер не смог открыть")
                || e.starts_with("Плеер остановлен.");
            if p.youtube && !p.compat && decoder_failure {
                let resume = media::Resume {
                    compat: true,
                    quality: p.wanted.min(1080),
                    pos: p.status.pos,
                    rate: p.status.rate,
                    paused: false,
                    muted: p.status.muted,
                };
                self.switch_stream(resume, None);
                return;
            }
            // Only a user-started foreground watch page may use the official iframe.
            // Do not spawn another runtime after a memory or security failure.
            let official = p.youtube
                && (decoder_failure
                    || e.contains("HTTP 403")
                    || e.starts_with("Нет доступной дорожки"));
            let position = p
                .status
                .pos
                .max(if !p.status.ready { p.resume_pos } else { 0 });
            let tab = if self.modes.mini { usize::MAX } else { p.tab };
            self.end_media();
            if tab == usize::MAX {
                self.redraw();
                return;
            }
            if tab == self.active && self.poster() {
                if self.index > 0 && self.history[self.index - 1].url == self.url() {
                    self.history.remove(self.index);
                    self.index -= 1;
                }
                self.playback_error = Some(e);
                if official {
                    self.official_at(position);
                }
                self.redraw()
            } else if tab == self.active {
                self.show_doc(
                    Document::message("Не удалось продолжить воспроизведение", &e),
                    true,
                )
            } else {
                self.titles[tab] = "Плеер остановлен".into();
                self.tabs[tab].stopped = true;
                self.redraw()
            }
            return;
        }
        if self.modes.mini {
            self.dirty(modes::strip(s));
        } else if p.tab == self.active {
            if ready != p.status.ready {
                self.position_video();
                self.redraw()
            } else if p.video && !self.overlay.is_null() {
                if !s.clean || p.cc {
                    self.redraw_overlay()
                }
            } else {
                let size = panel(s, p);
                self.dirty(rect(0, s.h - size, s.w, size))
            }
        }
    }
    pub(super) fn adjusting_volume(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.adjusting)
    }
    pub(super) fn change_volume(&mut self, x: i32) {
        let bounds = self.media_bounds();
        let r = self.media_screen(bounds).area(Action::Volume);
        if let Some(p) = &mut self.player {
            let level = seek_position(x - bounds.left, r, 100) as u8;
            if p.volume != level || !p.adjusting {
                p.volume = level;
                p.send(&format!("volume {level}"));
            }
            p.adjusting = true;
            self.hover = Action::Volume;
            if p.video && !self.overlay.is_null() {
                self.redraw_overlay()
            } else {
                self.redraw()
            }
        }
    }
    pub(super) fn finish_volume(&mut self) {
        if let Some(p) = &mut self.player
            && std::mem::take(&mut p.adjusting)
        {
            unsafe {
                ReleaseCapture();
            }
            if !self.tabs[p.tab].private {
                p.save_volume();
            }
            self.reveal_controls();
            self.redraw_overlay();
            self.redraw();
        }
    }
    pub(super) fn scrubbing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.scrub.is_some())
    }
    pub(super) fn preview_seek(&mut self, x: i32) {
        let bounds = self.media_bounds();
        let r = self.media_screen(bounds).area(Action::Seek);
        if let Some(p) = &mut self.player
            && p.status.duration > 0
        {
            let begin = p.scrub.is_none();
            p.scrub = Some(seek_position(x - bounds.left, r, p.status.duration));
            self.hover = Action::Seek;
            if p.video && !self.overlay.is_null() {
                if begin {
                    self.position_video();
                }
                self.redraw_overlay()
            } else {
                self.redraw()
            }
        }
    }
    pub(super) fn finish_seek(&mut self, commit: bool) {
        if let Some(p) = &mut self.player
            && let Some(pos) = p.scrub.take()
        {
            if commit {
                p.send(&format!("seek {pos}"));
            }
            unsafe {
                ReleaseCapture();
            }
            self.reveal_controls();
            self.position_video();
            self.redraw_overlay();
            self.redraw();
        }
    }
    pub fn skip(&self, delta: i64) {
        if let Some(p) = &self.player {
            let t = p
                .status
                .pos
                .saturating_add_signed(delta)
                .min(p.status.duration);
            p.send(&format!("seek {t}"));
        }
    }
}
pub fn draw(c: &mut Canvas, s: Screen, player: &Player, title: &str, hover: Action, dirty: RECT) {
    use Action::*;
    let p = |n| s.px(n);
    let w = s.w;
    let h = s.h;
    let mid = w / 2;
    let top = h - panel(s, player);
    let y = (s.bar() + top) / 2;
    let mut status = player.status;
    if let Some(pos) = player.scrub {
        status.pos = pos;
    }
    let bottom = h - p(94);
    let muted = 0xbbc3cd;
    if dirty.top < top {
        c.fill(rect(0, s.bar(), w, s.view()), 0x181c21);
        if !player.video {
            let size = (top - s.bar() - p(84)).clamp(p(56), p(188));
            let icon = rect(mid - size / 2, y - size / 2 - p(32), size, size);
            c.rounded(offset(icon, p(6)), p(32), 0x14181d);
            c.rounded(icon, p(32), 0x354454);
            c.icon(icon, "\u{e8d6}", size / 2, WHITE);
            c.text(
                rect(p(18), icon.bottom + p(13), w - p(36), p(41)),
                title,
                p(22),
                BOLD,
                WHITE,
            );
        }
    }
    let dark = 0x12151b;
    let selected = 0xf5f5f6;
    let accent = 0xff0033;
    c.fill(rect(0, top, w, h - top), dark);
    if player.cc {
        let caption = player
            .local
            .as_ref()
            .map_or(player.cue.as_str(), |t| t.at(status.pos));
        c.fill(rect(0, top, w, p(58)), OVERLAY_KEY);
        let width = (w - p(42)).min(p(1240));
        c.subtitle(
            rect(mid - width / 2, top + p(3), width, p(53)),
            caption,
            p(20),
        );
    }
    if s.clean {
        return;
    }
    if player.settings {
        c.fill(rect(0, bottom - p(98), w, p(98)), 0x222327);
        let left = panel_left(s);
        for (i, label) in ["Качество", "Скорость"].iter().enumerate() {
            c.left(
                rect(left, bottom - p(92 - i as i32 * 44), p(93), p(38)),
                label,
                p(14),
                MEDIUM,
                muted,
            );
        }
        if !player.youtube {
            let label = if status.picture {
                format!("Оригинал   ·   {} × {}", status.width, status.height)
            } else {
                "Аудиодорожка".into()
            };
            c.left(
                rect(left + p(104), bottom - p(92), p(280), p(38)),
                &label,
                p(14),
                MEDIUM,
                WHITE,
            );
        }
        options(s, player, |action, r| {
            let (on, text) = match action {
                Rate(v) => (v == status.rate, speed(v)),
                Quality(v) => (
                    player.wanted == v,
                    match v {
                        0 => "Авто".into(),
                        2160 => "4K".into(),
                        _ => format!("{v}p"),
                    },
                ),
                _ => return,
            };
            c.rounded(
                r,
                p(10),
                if on {
                    selected
                } else if action == hover {
                    0x555861
                } else {
                    0x34353b
                },
            );
            c.text(r, &text, p(13), MEDIUM, if on { 0x101114 } else { WHITE });
        });
    }
    let r = s.area(Seek);
    let center = (r.top + r.bottom) / 2;
    c.rounded(
        rect(r.left, center - p(2), r.right - r.left, p(4)),
        p(2),
        0x505156,
    );
    let width = (status.pos.min(status.duration) * (r.right - r.left).max(0) as u64
        / status.duration.max(1)) as i32;
    c.rounded(rect(r.left, center - p(2), width, p(4)), p(2), accent);
    if player.scrub.is_some() && w >= p(110) && center >= p(40) && !player.settings && !player.cc {
        let left = (r.left + width - p(46)).clamp(p(4), w - p(96));
        let bubble = rect(left, center - p(36), p(92), p(28));
        c.rounded(bubble, p(8), 0x16171a);
        c.text(bubble, &time(status.pos), p(14), MEDIUM, WHITE);
    }
    let rad = p(if hover == Seek { 8 } else { 6 });
    c.rounded(
        rect(r.left + width - rad, center - rad, rad * 2, rad * 2),
        rad,
        accent,
    );
    let v = s.area(Volume);
    let cy = h - p(38);
    let length = v.right - v.left;
    if length > 0 {
        let fill = if status.muted {
            0
        } else {
            length * i32::from(player.volume) / 100
        };
        c.rounded(rect(v.left, cy - p(2), length, p(4)), p(2), 0x65676c);
        if fill > 0 {
            c.rounded(rect(v.left, cy - p(2), fill, p(4)), p(2), WHITE);
        }
        let rad = if hover == Volume || player.adjusting {
            p(7)
        } else {
            p(5)
        };
        c.rounded(
            rect(v.left + fill - rad, cy - rad, rad * 2, rad * 2),
            rad,
            WHITE,
        );
    }
    let text = if player.adjusting || hover == Volume {
        format!("{}%", player.volume)
    } else {
        format!("{}  /  {}", time(status.pos), time(status.duration))
    };
    c.left(
        rect(
            v.right + p(14),
            h - p(58),
            p(154).min(w - v.right - p(276)).max(0),
            p(40),
        ),
        &text,
        p(14),
        MEDIUM,
        WHITE,
    );
    let quality = if status.picture {
        format!("{}p", status.width.min(status.height))
    } else if status.limited {
        "Только звук · выше 4K".into()
    } else {
        "Аудио".into()
    };
    let label = if !status.ready {
        "Открываю поток…".to_owned()
    } else {
        format!("{}{quality}   ·   {}", player.note, speed(status.rate),)
    };
    c.text(
        rect(p(376), h - p(58), (w - p(644)).max(0), p(40)),
        &label,
        p(13),
        MEDIUM,
        muted,
    );
    for (a, icon) in [
        (
            Play,
            if status.playing {
                "\u{e769}"
            } else {
                "\u{e768}"
            },
        ),
        (
            Mute,
            if status.muted || player.volume == 0 {
                "\u{e74f}"
            } else {
                "\u{e767}"
            },
        ),
        (Captions, "CC"),
        (Settings, "\u{e713}"),
        (Mini, "\u{e8a7}"),
        (Full, if s.full { "\u{e73f}" } else { "\u{e740}" }),
        (EndMedia, "\u{e711}"),
    ] {
        let b = s.area(a);
        let on = (a == Captions && player.cc) || (a == Settings && player.settings);
        if hover == a || on || a == Play {
            c.rounded(b, p(24), if hover == a { 0x484a50 } else { 0x313238 });
        }
        if a == Captions {
            c.text(b, icon, p(16), BOLD, WHITE)
        } else {
            c.icon(b, icon, p(if a == Play { 22 } else { 19 }), WHITE)
        }
        if on {
            c.rounded(
                rect(b.left + p(10), b.bottom - p(4), p(22), p(3)),
                p(2),
                accent,
            )
        }
    }
}
pub(super) fn panel(s: Screen, player: &Player) -> i32 {
    s.px(if s.clean {
        0
    } else if player.scrub.is_some() && !player.settings && !player.cc {
        124
    } else {
        94
    } + if player.cc { 58 } else { 0 }
        + if player.settings { 98 } else { 0 })
}
fn panel_left(s: Screen) -> i32 {
    s.px(18).max((s.w - s.px(940)) / 2)
}
fn speed(v: u32) -> String {
    format!("{}×", v as f32 / 100.)
}
fn options(s: Screen, player: &Player, mut draw: impl FnMut(Action, RECT)) {
    let left = panel_left(s);
    let start = left + s.px(96);
    let cell = |n: usize, i: usize, offset| {
        let w = (s.w - left - start) / n as i32;
        rect(
            start + w * i as i32,
            s.h - s.px(offset),
            w - s.px(5),
            s.px(33),
        )
    };
    for (i, v) in media::RATES.iter().enumerate() {
        draw(Action::Rate(*v), cell(media::RATES.len(), i, 139));
    }
    if player.youtube {
        let sizes = &player.tracks.sizes;
        for (i, v) in std::iter::once(0).chain(sizes.iter().copied()).enumerate() {
            draw(Action::Quality(v), cell(sizes.len() + 1, i, 183));
        }
    }
}
pub fn hit(s: Screen, player: &Player, x: i32, y: i32) -> Action {
    use Action::*;
    if s.clean {
        return Play;
    }
    for a in [
        Play, Mute, Volume, Settings, Captions, Mini, Full, EndMedia, Seek,
    ] {
        if inside(s.area(a), x, y) {
            return a;
        }
    }
    let mut hit = None;
    if player.settings && player.status.ready {
        options(s, player, |a, r| {
            if inside(r, x, y) {
                hit = a;
            }
        });
    }
    hit
}
impl Browser {
    fn switch_stream(&mut self, resume: media::Resume, fallback: Option<media::Resume>) {
        let Some(mut old) = self.player.take() else {
            return;
        };
        if old.adjusting {
            if !self.tabs[old.tab].private {
                old.save_volume();
            }
            unsafe {
                ReleaseCapture();
            }
        }
        let tab = old.tab;
        let url = std::mem::take(&mut old.url);
        let local = old.local.take();
        let cc = old.cc;
        let lang = old.language.take();
        let settings = old.settings;
        // Never allocate a second decoder while the previous one owns surfaces.
        drop(old);
        self.reset_surface();
        match Player::start(self.video, tab, &url, "video/youtube", resume) {
            Ok(mut p) => {
                p.local = local;
                p.cc = cc;
                p.language = lang;
                p.settings = settings;
                p.fallback = fallback;
                if resume.compat {
                    p.note = "Совместимый поток · ".into();
                } else if fallback.is_none() {
                    p.note = "Возврат к прежнему качеству   ·   ".into();
                }
                if let Some(language) = &p.language {
                    p.send(&format!("cc {language}"));
                }
                self.player = Some(p);
                self.position_video();
                self.redraw();
            }
            Err(e) => {
                self.end_media();
                if tab == self.active {
                    self.show_doc(Document::message("Плеер недоступен", &e.to_string()), true);
                } else {
                    self.tabs[tab].stopped = true;
                }
            }
        }
    }
    pub fn toggle_cc(&mut self) {
        let Some(p) = &mut self.player else { return };
        if !p.cc && p.local.is_none() && p.language.is_none() {
            let Some(lang) = p.tracks.languages.first() else {
                self.media_option(Action::Captions);
                return;
            };
            p.language = Some(lang.clone());
            p.send(&format!("cc {lang}"));
        }
        p.cc = !p.cc;
        self.position_video();
        self.redraw();
    }
    pub fn media_option(&mut self, a: Action) {
        let bounds = self.media_bounds();
        let local = self.media_screen(bounds);
        let Some(p) = self.player.as_mut().filter(|p| p.tab == self.active) else {
            return;
        };
        match a {
            Action::Settings => p.settings = !p.settings,
            Action::Rate(v) => p.send(&format!("rate {v}")),
            Action::Quality(quality) if p.youtube && p.status.ready && p.wanted != quality => {
                let prev = media::Resume {
                    compat: p.compat,
                    pos: p.status.pos,
                    quality: p.wanted,
                    rate: p.status.rate,
                    paused: !p.status.playing,
                    muted: p.status.muted,
                };
                let target = if quality == 0 {
                    p.tracks
                        .sizes
                        .iter()
                        .rev()
                        .find(|&&x| x <= 1080)
                        .copied()
                        .unwrap_or_default()
                } else {
                    quality
                };
                if target == p.status.height.min(p.status.width) {
                    p.wanted = quality;
                } else {
                    self.switch_stream(
                        media::Resume {
                            quality,
                            compat: false,
                            ..prev
                        },
                        Some(prev),
                    );
                    return;
                }
            }
            Action::Captions => {
                let choice = caption_menu(self.hwnd, local, bounds, p);
                match choice {
                    1 => p.cc = false,
                    2 => {
                        if let Some(path) = caption_file(self.hwnd) {
                            if let Some(t) = media::captions::Timeline::file(&path) {
                                p.local = Some(t);
                                p.language = None;
                                p.cc = true;
                                p.send("cc off");
                            } else {
                                unsafe {
                                    MessageBoxW(
                                        self.hwnd,
                                        w!("Нужен SRT или WebVTT в UTF-8 размером до 1 МиБ."),
                                        w!("Субтитры"),
                                        MB_OK | MB_ICONINFORMATION,
                                    );
                                }
                            }
                        }
                    }
                    3 => p.cc = true,
                    10.. => {
                        if let Some(lang) = p.tracks.languages.get((choice - 10) as usize) {
                            p.local = None;
                            p.language = Some(lang.clone());
                            p.cc = true;
                            p.cue.clear();
                            p.send(&format!("cc {lang}"));
                        }
                    }
                    _ => {}
                }
            }
            _ => return,
        }
        self.reveal_controls();
        self.position_video();
        self.redraw();
    }
}
fn caption_menu(hwnd: HWND, s: Screen, bounds: RECT, p: &Player) -> i32 {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        let add = |id: usize, text: &str, checked: bool| {
            AppendMenuW(
                menu,
                if checked { MF_CHECKED } else { MF_STRING },
                id,
                wide(text).as_ptr(),
            );
        };
        add(1, "Выкл.", !p.cc);
        add(2, "Открыть SRT или WebVTT…", false);
        if p.local.is_some() {
            add(3, "Из файла", p.cc);
        }
        if !p.tracks.languages.is_empty() {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }
        for (i, lang) in p.tracks.languages.iter().enumerate() {
            let text = match lang.as_str() {
                "ru" => "Русский",
                "en" => "English",
                "de" => "Deutsch",
                "es" => "Español",
                "fr" => "Français",
                "uk" => "Українська",
                "it" => "Italiano",
                "ja" => "日本語",
                "pt" => "Português",
                _ => lang,
            };
            add(10 + i, text, p.cc && p.language.as_ref() == Some(lang));
        }
        let area = s.area(Action::Captions);
        let mut point = POINT {
            x: bounds.left + area.right,
            y: bounds.top + area.top,
        };
        ClientToScreen(hwnd, &mut point);
        let id = TrackPopupMenu(
            menu,
            TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        id
    }
}
fn caption_file(hwnd: HWND) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut name = [0u16; 4096];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("Субтитры UTF-8\0*.srt;*.vtt\0"),
        lpstrFile: name.as_mut_ptr(),
        nMaxFile: name.len() as u32,
        lpstrTitle: w!("Открыть субтитры"),
        Flags: OFN_DONTADDTORECENT
            | OFN_FILEMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    String::from_utf16(&name[..name.iter().position(|x| *x == 0)?]).ok()
}
