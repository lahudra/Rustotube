//! One child video surface, re-positioned in the same native window.
use super::*;
use std::time::{Duration, Instant};
#[derive(Default)]
pub(super) struct Modes {
    pub mini: bool,
    saved: Option<(WINDOWPLACEMENT, i32)>,
    last: Option<Instant>,
}
impl Browser {
    pub(super) fn toggle_full(&mut self) {
        if self.screen.full {
            return self.exit_full();
        }
        if self.modes.mini {
            self.restore_video();
        }
        if !self.current_media() && !self.embedded() {
            return;
        }
        unsafe {
            let mut wp = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as _,
                ..Default::default()
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            if GetWindowPlacement(self.hwnd, &mut wp) == 0
                || GetMonitorInfoW(
                    MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                ) == 0
            {
                return;
            }
            let style = GetWindowLongW(self.hwnd, GWL_STYLE);
            self.modes.saved = Some((wp, style));
            self.screen.full = true;
            self.screen.clean = false;
            self.modes.last = Some(Instant::now());
            let r = info.rcMonitor;
            ShowWindow(self.address, SW_HIDE);
            ShowWindow(self.search, SW_HIDE);
            SetFocus(self.hwnd);
            SetWindowLongW(
                self.hwnd,
                GWL_STYLE,
                ((style as u32 & !(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE)) | WS_POPUP) as i32,
            );
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED,
            );
        }
        self.resize();
    }
    pub(super) fn exit_full(&mut self) {
        let Some((wp, style)) = self.modes.saved.take() else {
            return;
        };
        self.screen.full = false;
        self.screen.clean = false;
        unsafe {
            SetWindowLongW(self.hwnd, GWL_STYLE, style);
            SetWindowPlacement(self.hwnd, &wp);
            SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
            ShowWindow(self.address, SW_SHOWNOACTIVATE);
        }
        self.resize();
    }
    pub(super) fn reveal_controls(&mut self) {
        if !self.current_media() {
            return;
        }
        self.modes.last = Some(Instant::now());
        if self.screen.clean {
            self.screen.clean = false;
            self.position_video();
            self.redraw()
        }
    }
    pub(super) fn fade_controls(&mut self) {
        if self.current_media()
            && !self.screen.clean
            && self
                .modes
                .last
                .is_some_and(|at| at.elapsed() > Duration::from_secs(2))
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.video && p.status.playing && !p.settings)
        {
            self.screen.clean = true;
            self.hover = Action::None;
            self.position_video();
            self.redraw();
        }
    }
    pub(super) fn minimize_video(&mut self) {
        if !self.current_media() || !self.player.as_ref().is_some_and(|p| p.video) {
            return;
        }
        self.exit_full();
        self.modes.mini = true;
        self.screen.clean = false;
        if self.index > 0 {
            self.travel(-1)
        } else {
            self.visit(HOME.into())
        }
    }
    pub(super) fn restore_video(&mut self) {
        let Some(p) = self.player.as_ref() else {
            return;
        };
        let (tab, url) = (p.tab, p.url.clone());
        if tab != self.active {
            self.switch_tab(tab);
        }
        self.modes.mini = false;
        self.visit(url);
    }
}
pub(super) fn mini(s: Screen) -> RECT {
    let w = (s.w / 3)
        .clamp(s.px(252), s.px(408))
        .min((s.w - s.px(40)).max(1));
    let h = w * 9 / 16 + s.px(36);
    rect(s.w - w - s.px(22), s.h - h - s.px(16), w, h)
}
pub(super) fn strip(s: Screen) -> RECT {
    let mut r = mini(s);
    r.top = r.bottom - s.px(36);
    r
}
fn controls(s: Screen) -> [(Action, RECT); 4] {
    let r = strip(s);
    let b = |x| rect(x, r.top, s.px(42), s.px(36));
    [
        (Action::Play, b(r.left)),
        (Action::Mute, b(r.left + s.px(42))),
        (Action::RestoreVideo, b(r.right - s.px(84))),
        (Action::CloseMini, b(r.right - s.px(42))),
    ]
}
pub(super) fn mini_hit(s: Screen, x: i32, y: i32) -> Option<Action> {
    if !inside(mini(s), x, y) {
        return None;
    }
    Some(
        controls(s)
            .into_iter()
            .find(|(_, r)| inside(*r, x, y))
            .map_or(Action::RestoreVideo, |v| v.0),
    )
}
pub(super) fn mini_controls(c: &mut Canvas, s: Screen, playing: bool, muted: bool, hover: Action) {
    c.fill(strip(s), 0x121212);
    for (a, r) in controls(s) {
        let glyph = match a {
            Action::Play => {
                if playing {
                    "\u{e769}"
                } else {
                    "\u{e768}"
                }
            }
            Action::Mute => {
                if muted {
                    "\u{e74f}"
                } else {
                    "\u{e767}"
                }
            }
            Action::RestoreVideo => "\u{e740}",
            _ => "\u{e711}",
        };
        if hover == a {
            c.rounded(inset(r, s.px(3)), s.px(8), 0x393939)
        }
        c.icon(r, glyph, s.px(16), WHITE);
    }
}
