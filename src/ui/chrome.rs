use super::{INK, draw::*, glass::Glass, motion::Motion};

use windows_sys::Win32::Foundation::RECT;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Action {
    #[default]
    None,
    Close,
    Minimize,
    Maximize,
    Back,
    Forward,
    Refresh,
    Home,
    Address,
    Go,
    Find,
    Menu,
    Challenge,
    NewTab,
    Tab(usize),
    CloseTab(usize),
    Search,
    Submit,
    ResumeView,
    SignIn,
    OfficialVideo,
    Mail,
    Quick(usize),
    Theme,
    Link(u16),
    Track,
    Play,
    Mute,
    Volume,
    Seek,
    Full,
    Mini,
    RestoreVideo,
    CloseMini,
    Rail(usize),
    EndMedia,
    Settings,
    Captions,
    Rate(u32),
    Quality(u32),
}
use Action::*;
#[derive(Clone, Copy, Default)]
pub struct Screen {
    pub w: i32,
    pub h: i32,
    pub dpi: i32,
    pub tabs: usize,
    pub full: bool,
    pub window_full: bool,
    pub clean: bool,
}
impl Screen {
    pub fn px(self, v: i32) -> i32 {
        (v * self.dpi + 48 * v.signum()) / 96
    }
    pub fn fullscreen(self) -> bool {
        self.full || self.window_full
    }
    pub fn bar(self) -> i32 {
        if self.fullscreen() {
            return 0;
        }
        self.px(if self.tabs > 1 { 94 } else { 60 })
    }
    pub fn view(self) -> i32 {
        (self.h - self.bar()).max(1)
    }
    pub fn area(self, a: Action) -> RECT {
        let p = |v| self.px(v);
        let w = self.w;
        let mid = w / 2;
        let width = (w - p(56)).min(p(638));
        let y = self.bar()
            + (self.view() * 39 / 100)
                .max(p(115))
                .min((self.view() - p(201)).max(p(88)));
        let button = |x| rect(x, p(12), p(36), p(36));
        let ax = p(132).max(((w - p(724)) / 2).min(w - p(1004)));
        let end = (w - p(280)).min(ax + p(724));
        match a {
            Close | Minimize | Maximize => {
                let n = match a {
                    Close => 1,
                    Maximize => 2,
                    _ => 3,
                };
                let left = w - p(n * 46);
                rect(
                    left,
                    0,
                    w - p((n - 1) * 46) - left,
                    p(if self.tabs > 1 { 54 } else { 60 }),
                )
            }
            Back => button(p(12)),
            Forward => button(p(48)),
            Home => button(p(84)),
            Address => rect(ax, p(12), end - ax, p(36)),
            Go | Refresh => button(end - p(37)),
            Find => button(w - p(267)),
            NewTab => button(w - p(228)),
            Menu => button(w - p(189)),
            Tab(i) | CloseTab(i) => {
                let step = (w - p(20)) / self.tabs.max(1) as i32;
                let x = p(10) + step * i as i32;
                if a == Tab(i) {
                    rect(x, p(57), step - p(3), p(31))
                } else {
                    rect(x + step - p(31), p(60), p(25), p(25))
                }
            }
            Search => rect(mid - width / 2, y, width, p(60)),
            Submit => rect(mid + width / 2 - p(52), y + p(8), p(44), p(44)),
            Mail => rect(w - p(122), self.bar() + p(14), p(102), p(40)),
            Theme => rect(w - p(62), self.h - p(60), p(40), p(40)),
            Play => rect(p(18), self.h - p(61), p(46), p(46)),
            Volume => rect(
                p(114),
                self.h - p(54),
                p(94).min(self.w - p(379)).max(0),
                p(32),
            ),
            Mute => rect(p(70), self.h - p(58), p(40), p(40)),
            Full => rect(w - p(110), self.h - p(58), p(40), p(40)),
            Mini => rect(w - p(158), self.h - p(58), p(40), p(40)),
            Captions => rect(w - p(258), self.h - p(58), p(44), p(40)),
            Settings => rect(w - p(206), self.h - p(58), p(40), p(40)),
            EndMedia => rect(w - p(62), self.h - p(58), p(40), p(40)),
            Seek => rect(p(30), self.h - p(93), w - p(60), p(32)),
            _ => RECT::default(),
        }
    }
    pub fn pin_area(self, i: usize, count: usize) -> RECT {
        let step = ((self.w - self.px(44)) / 6).min(self.px(114));
        rect(
            self.w / 2 + (2 * i as i32 - count as i32 - 1) * step / 2,
            self.area(Search).bottom + self.px(27),
            step,
            self.px(96),
        )
    }
    pub fn edit(self, main: bool) -> RECT {
        let r = self.area(if main { Address } else { Search });
        let (x, h, tail) = if main { (47, 21, 39) } else { (57, 25, 65) };
        rect(
            r.left + self.px(x),
            (r.top + r.bottom - self.px(h)) / 2,
            r.right - r.left - self.px(x + tail),
            self.px(h),
        )
    }
    pub fn hit(self, x: i32, y: i32, home: bool) -> Action {
        if !self.fullscreen() {
            for a in [
                Close, Minimize, Maximize, Back, Forward, Refresh, Home, Address, Find, NewTab,
                Menu,
            ] {
                if inside(self.area(a), x, y) {
                    return a;
                }
            }
            if self.tabs > 1 {
                for i in 0..self.tabs {
                    if inside(self.area(CloseTab(i)), x, y) {
                        return CloseTab(i);
                    }
                    if inside(self.area(Tab(i)), x, y) {
                        return Tab(i);
                    }
                }
            }
        }
        if home {
            for a in [Submit, Search, Mail, Theme] {
                if inside(self.area(a), x, y) {
                    return a;
                }
            }
        }
        None
    }
    pub fn toolbar(self, c: &mut Canvas, state: &Bar, g: Option<&Glass>, dirty: RECT) {
        let p = |v| self.px(v);
        let w = self.w;
        let r = rect(dirty.left, 0, dirty.right - dirty.left, self.bar());
        let tone = |light, dark| if state.dark { dark } else { light };
        Glass::bar(g, c, r, state.dark);
        c.fill(rect(0, self.bar() - 1, w, 1), tone(0xd9dce0, 0x2c3038));
        for (action, glyph) in [
            (Minimize, "\u{e921}"),
            (
                Maximize,
                if state.maximized {
                    "\u{e923}"
                } else {
                    "\u{e922}"
                },
            ),
            (Close, "\u{e8bb}"),
        ] {
            let area = self.area(action);
            let over = state.hover == action && (state.pressed == None || state.pressed == action);
            let down = state.pressed == action;
            if over {
                c.fill(
                    area,
                    match (action, down) {
                        (Close, true) => 0xb82b36,
                        (Close, false) => 0xc42b1c,
                        (_, true) => tone(0xdcdfe4, 0x393c43),
                        _ => tone(0xe7e9ec, 0x2c2f36),
                    },
                );
            }
            let fg = if action == Close && over {
                WHITE
            } else if state.active_window || over {
                tone(0x202124, 0xf3f4f6)
            } else {
                tone(0x676b72, 0xa2a7ae)
            };
            c.icon(area, glyph, p(10), fg);
        }
        let r = self.area(Address);
        let focused = state.focus == Address;
        if focused {
            c.rounded(inset(r, -2), p(14), tone(0x88b2e5, 0x37567d))
        }
        c.rounded(
            r,
            p(12),
            if focused {
                tone(ACCENT, 0x81baff)
            } else {
                tone(0xd7dbe0, 0x373c45)
            },
        );
        c.rounded(inset(r, 1), p(11), tone(WHITE, super::theme::FIELD));
        if !state.find && (focused || state.local && !state.loading && state.home) {
            c.provider(state.engine, r.left + p(10), r.top + p(9), p(18));
            c.icon(
                rect(r.left + p(29), r.top, p(16), p(36)),
                "\u{e70d}",
                p(10),
                tone(MUTED, 0xb3bbc7),
            );
        } else {
            let (symbol, col) = if state.find {
                ("\u{e721}", tone(MUTED, 0xb3bbc7))
            } else if state.loading {
                ("\u{e895}", tone(MUTED, 0xb3bbc7))
            } else if state.private {
                ("\u{e72e}", tone(ACCENT, 0x81baff))
            } else if state.local {
                ("\u{e80f}", tone(MUTED, 0xb3bbc7))
            } else if state.secure {
                ("\u{e72e}", tone(0x168471, 0x72d7ba))
            } else {
                ("\u{e7ba}", 0xc0693a)
            };
            c.icon(rect(r.left + p(7), r.top, p(32), p(36)), symbol, p(15), col);
        }
        for (a, glyph, enabled) in [
            (Back, "\u{e76b}", state.back),
            (Forward, "\u{e76c}", state.forward),
            (
                Refresh,
                if state.find || focused {
                    "\u{e72a}"
                } else if state.loading {
                    "\u{e711}"
                } else {
                    "\u{e72c}"
                },
                true,
            ),
            (Home, "\u{e80f}", true),
            (Find, if state.find { "\u{e711}" } else { "\u{e721}" }, true),
            (NewTab, "\u{e710}", true),
            (Menu, "\u{e712}", true),
        ] {
            let r = self.area(a);
            let t = state.motion.level(a, state.hover);
            if t > 0. && enabled {
                c.rounded(
                    inset(r, p(2)),
                    p(10),
                    mix(
                        if a == Refresh {
                            tone(WHITE, super::theme::FIELD)
                        } else {
                            tone(0xf0f1f3, 0x17191e)
                        },
                        tone(0xdfe3e8, 0x373d46),
                        t,
                    ),
                )
            }
            c.icon(
                r,
                glyph,
                p(if a == Refresh { 15 } else { 18 }),
                if !enabled {
                    tone(0xa4a9b0, 0x656b75)
                } else {
                    mix(tone(0x444b55, 0xe0e4eb), tone(ACCENT, 0x81baff), t)
                },
            );
        }
        if self.tabs > 1 {
            for (i, title) in state.titles.iter().enumerate() {
                let r = self.area(Tab(i));
                let active = state.active == i;
                if active {
                    c.rounded(r, p(10), tone(WHITE, super::theme::FIELD))
                } else if matches!(state.hover,Tab(j)|CloseTab(j) if j==i) {
                    c.rounded(r, p(10), tone(0xe5e8ec, 0x30343b))
                }
                let mut text = r;
                text.left += p(9);
                text.right -= p(28);
                if state.tabs[i].private {
                    c.icon(
                        rect(text.left, text.top, p(20), text.bottom - text.top),
                        "\u{e890}",
                        p(15),
                        tone(0x683991, 0xc8a7ff),
                    );
                    text.left += p(22);
                }
                if state.playing == Some(i) {
                    c.icon(
                        rect(text.left, text.top, p(20), text.bottom - text.top),
                        "\u{e767}",
                        p(14),
                        tone(ACCENT, 0x81baff),
                    );
                    text.left += p(21)
                }
                c.text(
                    text,
                    title,
                    p(13),
                    if active { MEDIUM } else { 0 },
                    tone(0x333942, 0xf1f4fa),
                );
                let close = self.area(CloseTab(i));
                if state.hover == CloseTab(i) {
                    c.rounded(inset(close, p(2)), p(6), tone(0xdadddf, 0x494e58))
                }
                c.icon(close, "\u{e711}", p(11), tone(MUTED, 0xb3bbc7));
            }
        }
        if state.tabs[state.active].private {
            c.rounded(
                rect(
                    r.left + p(8),
                    r.bottom - p(2),
                    r.right - r.left - p(16),
                    p(3),
                ),
                p(1),
                0xa779ee,
            );
            if self.tabs == 1 && self.area(Find).left - r.right >= p(102) {
                c.text(
                    rect(r.right + p(6), r.top, p(93), p(36)),
                    "Инкогнито",
                    p(13),
                    MEDIUM,
                    tone(0x683991, 0xc8a7ff),
                );
            }
        }
        if state.loading {
            let q = state.motion.progress();
            c.rounded(
                rect(
                    r.left,
                    r.bottom - 2,
                    ((r.right - r.left) as f32 * q) as i32,
                    2,
                ),
                1,
                tone(ACCENT, 0x81baff),
            )
        }
    }
    pub fn home(self, c: &mut Canvas, state: &Bar, dirty: RECT, g: &Glass) {
        let p = |v| self.px(v);
        let tone = |light, dark| if state.dark { dark } else { light };
        let field = tone(WHITE, super::theme::FIELD);
        let mid = self.w / 2;
        g.wallpaper(c, self, dirty);
        let search = self.area(Search);
        let y = search.top;
        let x = search.left;
        // Logo and dock float up once, without a continuous timer.
        let rise = p((state.motion.entrance() * 13.) as i32);
        let l = mid - p(146);
        let b = y - p(92) + rise;
        if dirty.top < y - p(10) {
            g.mark(c, l + p(2), b - p(4), p(64));
            c.text(
                rect(l + p(72), b - p(6), p(228), p(66)),
                "Rustotube",
                p(44),
                MEDIUM,
                tone(0x202b38, 0xeff4fa),
            );
        }
        if intersects(dirty, inset(search, -p(11))) {
            let t = state.motion.level(Submit, state.hover);
            g.shape(c, self, search, p(30), field, 0.88 + 0.10 * t);
            if state.focus == Search {
                c.rounded(search, p(30), tone(ACCENT, 0x85bcff));
                c.rounded(inset(search, 2), p(29), field)
            } else {
                c.left(
                    self.edit(false),
                    &format!("Поиск в {} или адрес сайта", state.engine.label()),
                    p(17),
                    0,
                    tone(0x646d79, 0xb3bbc9),
                )
            }
            c.icon(
                rect(x + p(35), y, p(19), p(60)),
                "\u{e70d}",
                p(11),
                tone(0x616d7c, 0xb3bbc9),
            );
            c.provider(state.engine, x + p(13), y + p(19), p(22));
            let send = inset(self.area(Submit), p(1) - (2. * t) as i32);
            c.rounded(send, p(24), mix(0x397cc2, 0x205b9a, t));
            c.icon(send, "\u{e72a}", p(20), field);
        }
        let mail = self.area(Mail);
        if intersects(dirty, mail) {
            if state.hover == Mail {
                c.rounded(mail, p(20), field);
            }
            c.icon(
                rect(mail.left + p(6), mail.top, p(30), p(40)),
                "\u{e715}",
                p(17),
                tone(INK, 0xe3e8ef),
            );
            c.left(
                rect(mail.left + p(43), mail.top, p(56), p(40)),
                "Почта",
                p(15),
                MEDIUM,
                tone(INK, 0xe3e8ef),
            );
        }
        if state.tabs[state.active].private {
            c.text(
                rect(x, y + p(86), search.right - x, p(35)),
                "Инкогнито",
                p(21),
                MEDIUM,
                tone(0x683991, 0xc8a7ff),
            );
            c.text(
                rect(x, y + p(124), search.right - x, p(27)),
                "Запросы и входы не сохраняются после закрытия вкладки.",
                p(15),
                0,
                tone(MUTED, 0xb3bbc9),
            );
        } else if !state.show_history {
            for i in 0..=state.pins.len() {
                let url = state.pins.get(i).and_then(|v| url::Url::parse(&v.url).ok());
                let host = url
                    .as_ref()
                    .and_then(|u| u.host_str())
                    .unwrap_or("")
                    .trim_start_matches("www.");
                let title = state.pins.get(i).map_or("Добавить", |v| v.title.as_str());
                let a = Quick(i);
                let t = state.motion.level(a, state.hover);
                let r = offset(self.pin_area(i, state.pins.len()), rise);
                if !intersects(dirty, inset(r, -p(8))) {
                    continue;
                }
                let x = (r.left + r.right) / 2;
                let y = r.top + p(5) - p((3. * t) as i32);
                let tile = inset(rect(x - p(30), y, p(60), p(60)), -p((2. * t) as i32));
                g.shape(c, self, tile, p(17), field, 0.78 + 0.22 * t);
                match host {
                    "" => c.icon(tile, "\u{e710}", p(23), tone(ACCENT, 0x85bcff)),
                    "youtube.com" => {
                        let cy = (tile.top + tile.bottom) / 2;
                        c.rounded(rect(x - p(20), cy - p(14), p(40), p(28)), p(8), 0xff0033);
                        c.poly(
                            &[(x - p(4), cy - p(7)), (x - p(4), cy + p(7)), (x + p(7), cy)],
                            WHITE,
                        );
                    }
                    _ => c.text(
                        tile,
                        &title.chars().take(1).collect::<String>().to_uppercase(),
                        p(26),
                        MEDIUM,
                        tone(INK, 0xe3e8ef),
                    ),
                }
                let caption = rect(r.left, r.top + p(71), r.right - r.left, p(25));
                c.text(caption, title, p(14), MEDIUM, tone(0x414d5b, 0xd8e0ed));
            }
        }
        if self.view() > p(378) {
            let r = self.area(Theme);
            if intersects(dirty, r) {
                c.rounded(
                    r,
                    p(20),
                    mix(
                        tone(0xe7edf2, 0x252e3c),
                        tone(WHITE, 0x364254),
                        state.motion.level(Theme, state.hover),
                    ),
                );
                c.icon(r, "\u{e790}", p(18), tone(0x435162, 0xd4dce9))
            }
        }
    }
}
pub struct Bar<'a> {
    pub dark: bool,
    pub hover: Action,
    pub focus: Action,
    pub pressed: Action,
    pub maximized: bool,
    pub active_window: bool,
    pub back: bool,
    pub forward: bool,
    pub loading: bool,
    pub secure: bool,
    pub private: bool,
    pub local: bool,
    pub find: bool,
    pub motion: &'a Motion,
    pub titles: &'a [String],
    pub active: usize,
    pub playing: Option<usize>,
    pub(super) tabs: &'a [super::Tab],
    pub show_history: bool,
    pub home: bool,
    pub engine: crate::net::Provider,
    pub(super) pins: &'a [super::pins::Pin],
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_caption_hit_targets_at_each_dpi() {
        for dpi in [96, 120, 144, 192] {
            let s = Screen {
                clean: false,
                full: false,
                window_full: false,
                dpi,
                w: 604 * dpi / 96,
                h: 540 * dpi / 96,
                tabs: 2,
            };
            for (pos, action) in [(23, Close), (69, Maximize), (115, Minimize)] {
                assert_eq!(s.hit(s.w - s.px(pos), s.px(30), false), action);
            }
            assert!(s.area(Address).right < s.area(Find).left);
            assert!(s.area(Menu).right < s.area(Minimize).left);
            assert_eq!(s.area(Close).right, s.w);
            assert_eq!(s.area(Close).left, s.area(Maximize).right);
            assert_eq!(s.area(Maximize).left, s.area(Minimize).right);
            assert!(s.area(Close).bottom <= s.area(Tab(1)).top);
            assert_eq!(s.hit(s.w - 1, 0, false), Close);
        }
    }
}
