use super::*;
use crate::engine::{BOLD, youtube::topics};
const GREY: u32 = 0xb7b7b7;
const PANEL: u32 = 0x222222;
pub(super) fn field(s: Screen, y: i32, h: i32) -> RECT {
    let w = s.px(658).min(s.w - s.px(388)).max(s.px(130));
    rect((s.w - w) / 2, y + (h - s.px(42)) / 2, w, s.px(42))
}
pub(super) fn search(
    c: &mut Canvas,
    r: RECT,
    s: Screen,
    edit: HWND,
    active: bool,
    hovered: bool,
    en: bool,
) {
    let p = |v| s.px(v);
    let cy = (r.top + r.bottom) / 2;
    c.icon(
        rect(p(13), cy - p(20), p(43), p(40)),
        "\u{e700}",
        p(19),
        WHITE,
    );
    let logo = rect(p(68), cy - p(11), p(33), p(23));
    c.rounded(logo, p(7), 0xff0033);
    c.poly(
        &[(p(81), cy - p(6)), (p(81), cy + p(6)), (p(91), cy)],
        WHITE,
    );
    c.left(
        rect(p(105), r.top, p(103), r.bottom - r.top),
        "YouTube",
        p(21),
        BOLD,
        WHITE,
    );
    let f = field(s, r.top, r.bottom - r.top);
    c.rounded(f, p(21), if active { 0x327ed0 } else { 0x383838 });
    c.rounded(inset(f, 1), p(20), PANEL);
    let seam = f.right - p(62);
    let mut box1 = inset(f, 1);
    box1.right = seam;
    c.rounded(box1, p(20), 0x121212);
    c.fill(
        rect(seam - p(25), f.top + 1, p(25), f.bottom - f.top - 2),
        0x121212,
    );
    c.fill(rect(seam, f.top + 1, 1, f.bottom - f.top - 2), 0x383838);
    c.icon(
        rect(seam, f.top, p(62), f.bottom - f.top),
        "\u{e721}",
        p(20),
        WHITE,
    );
    if unsafe { IsWindowVisible(edit) } == 0 {
        let q = read_text(edit);
        c.left(
            rect(
                f.left + p(18),
                f.top,
                seam - f.left - p(29),
                f.bottom - f.top,
            ),
            if q.is_empty() {
                if en {
                    "Search"
                } else {
                    "Введите запрос"
                }
            } else {
                &q
            },
            p(16),
            0,
            if q.is_empty() { GREY } else { WHITE },
        );
    }
    let btn = signin(s, r.bottom - r.top);
    c.rounded(btn, p(19), 0x404040);
    c.rounded(
        inset(btn, 1),
        p(18),
        if hovered { 0x263850 } else { 0x0f0f0f },
    );
    c.icon(
        rect(btn.left + p(8), btn.top, p(26), p(38)),
        "\u{e77b}",
        p(17),
        0x52adff,
    );
    c.left(
        rect(btn.left + p(41), btn.top, p(72), p(38)),
        if en { "Account" } else { "Аккаунт" },
        p(15),
        MEDIUM,
        0x52adff,
    );
}
pub(super) fn signin(s: Screen, h: i32) -> RECT {
    rect(
        s.w - s.px(142),
        s.bar() + (h - s.px(38)) / 2,
        s.px(120),
        s.px(38),
    )
}
pub(super) fn welcome(c: &mut Canvas, s: Screen, dy: i32, margin: i32, en: bool) {
    let scale = c.scale;
    let p = |v: i32| (v * scale + 50) / 100;

    let x = (s.w + margin) / 2;
    let w = (s.w - margin - p(56)).min(p(740));
    let card = rect(x - w / 2, dy + p(86), w, p(110));
    c.rounded(card, p(13), 0x3e3e3e);
    c.rounded(inset(card, 1), p(12), PANEL);
    c.text(
        rect(card.left, card.top + p(19), w, p(36)),
        if en {
            "Start with a search"
        } else {
            "Начните с поиска"
        },
        p(24),
        BOLD,
        WHITE,
    );
    c.text(
        rect(card.left, card.top + p(60), w, p(30)),
        if w > p(490) {
            if en {
                "Search for videos or choose a topic."
            } else {
                "Введите запрос, чтобы найти видео, или выберите тему."
            }
        } else {
            if en {
                "Search or choose a topic."
            } else {
                "Найдите видео или выберите тему."
            }
        },
        p(16),
        0,
        GREY,
    );
}
pub(super) fn topic(c: &mut Canvas, r: RECT, index: usize, hover: bool, en: bool) {
    let scale = c.scale;
    let p = |v: i32| (v * scale + 50) / 100;
    c.rounded(r, p(10), if hover { 0x414141 } else { 0x282828 });
    c.text(r, topics(en)[index], p(14), MEDIUM, WHITE);
}
pub(super) fn initial(c: &mut Canvas, r: RECT, name: &[u16]) {
    let p = |v: i32| (c.scale * v + 50) / 100;
    let size = p(33);
    let x = r.left - p(44);
    if x < 0 {
        return;
    }
    let avatar = rect(x, r.top + p(2), size, size);
    let colors = [0x365686, 0x813957, 0x007363, 0x804426, 0x5e4694, 0x396775];
    let seed = name.iter().fold(0usize, |n, ch| {
        n.wrapping_mul(31).wrapping_add(*ch as usize)
    });
    let first = char::decode_utf16(name.iter().copied())
        .flatten()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•');
    c.rounded(avatar, size / 2, colors[seed % colors.len()]);
    c.text(
        avatar,
        &first.to_uppercase().to_string(),
        size * 46 / 100,
        MEDIUM,
        WHITE,
    );
}
pub(super) fn play(c: &Canvas, r: RECT, s: Screen, hover: bool) {
    let p = |v| s.px(v);
    let x = (r.left + r.right) / 2;
    let y = (r.top + r.bottom) / 2;
    c.rounded(
        rect(x - p(37), y - p(26), p(74), p(52)),
        p(15),
        if hover { 0xff1744 } else { 0xee0033 },
    );
    c.poly(
        &[(x - p(8), y - p(12)), (x - p(8), y + p(12)), (x + p(13), y)],
        WHITE,
    );
}

pub(super) fn official(s: Screen, r: RECT) -> RECT {
    let w = s.px(216).min(r.right - r.left);
    rect((r.left + r.right - w) / 2, r.bottom - s.px(57), w, s.px(40))
}
pub(super) fn unavailable(c: &mut Canvas, r: RECT, s: Screen, error: &str, hover: bool, en: bool) {
    let b = official(s, r);
    let p = |n| s.px(n);
    c.rounded(
        rect(r.left, b.top - p(47), r.right - r.left, p(104)),
        p(12),
        0x181818,
    );
    c.text(
        rect(
            r.left + p(10),
            b.top - p(42),
            r.right - r.left - p(20),
            p(38),
        ),
        error,
        p(15),
        0,
        WHITE,
    );
    c.rounded(b, p(20), if hover { 0xb2d9ff } else { 0xf1f1f1 });
    c.text(
        b,
        if en {
            "Open on YouTube"
        } else {
            "Открыть на YouTube"
        },
        p(15),
        MEDIUM,
        0x151515,
    )
}
// Local guest library. No fabricated account data and no writes to disk.
type Entry = (String, String);
#[derive(Default)]
pub(super) struct Rail {
    pub collapsed: bool,
    overlay: bool,
    offset: i32,
    closed: u8,
    history: Vec<Entry>,
    saved: Vec<Entry>,
    subscriptions: Vec<Entry>,
}
impl Rail {
    pub fn observe(&mut self, doc: &Document, url: String) {
        self.overlay = false;
        self.offset = 0;
        if doc.pictures.first().is_some_and(|p| p.card.is_none()) {
            self.history.retain(|v| v.1 != url);
            self.history
                .insert(0, (doc.title.trim_end_matches(" · YouTube").into(), url));
            self.history.truncate(32);
        }
    }
    fn rows(&self, page: &Document, url: &str, mut row: impl FnMut(usize, &str, &str)) {
        let en = page.youtube_en;
        row(0, "\u{e80f}", if en { "Home" } else { "Главная" });
        row(1, "\u{e8b2}", "Shorts");
        row(2, "\u{e77b}", if en { "You" } else { "Вы" });
        if self.closed & 1 == 0 {
            row(
                20,
                "\u{e81c}",
                if en {
                    "YouTube history"
                } else {
                    "История YouTube"
                },
            );
            row(
                3,
                "\u{e823}",
                if en {
                    "Recent here"
                } else {
                    "Недавние здесь"
                },
            );
            row(
                4,
                "\u{e8fd}",
                if en {
                    "Playlists"
                } else {
                    "Плейлисты"
                },
            );
            row(
                5,
                "\u{e823}",
                if en {
                    "Watch later"
                } else {
                    "Смотреть позже"
                },
            );
            if page.pictures.first().is_some_and(|p| p.card.is_none()) {
                row(
                    6,
                    "\u{e710}",
                    if self.saved.iter().any(|v| v.1 == url) {
                        if en {
                            "Remove from list"
                        } else {
                            "Убрать из списка"
                        }
                    } else {
                        if en {
                            "Save video"
                        } else {
                            "Сохранить видео"
                        }
                    },
                );
            }
        }
        row(
            7,
            "\u{e714}",
            if en {
                "Subscriptions"
            } else {
                "Подписки"
            },
        );
        if self.closed & 2 == 0 {
            row(
                21,
                "\u{e714}",
                if en {
                    "My subscriptions"
                } else {
                    "Мои подписки"
                },
            );
            if let Some(ch) = &page.channel {
                row(
                    8,
                    "\u{e8fa}",
                    if self.subscriptions.contains(ch) {
                        if en {
                            "Remove here"
                        } else {
                            "Убрать отсюда"
                        }
                    } else {
                        if en {
                            "Add here"
                        } else {
                            "Добавить здесь"
                        }
                    },
                );
            }
            if self.subscriptions.is_empty() {
                row(
                    9,
                    "\u{e716}",
                    if en {
                        "Browse channels"
                    } else {
                        "Каталог каналов"
                    },
                );
            }
            for (i, (name, _)) in self.subscriptions.iter().enumerate() {
                row(100 + i, "", name);
            }
        }
        row(10, "\u{e712}", if en { "Explore" } else { "Ещё" });
        if self.closed & 4 == 0 {
            for (i, (ico, t)) in [
                ("\u{e945}", if en { "Trending" } else { "В тренде" }),
                ("\u{e8d6}", if en { "Music" } else { "Музыка" }),
                ("\u{e8b2}", if en { "Movies" } else { "Фильмы" }),
                ("\u{e7f4}", if en { "Live" } else { "Трансляции" }),
                ("\u{e7fc}", if en { "Gaming" } else { "Видеоигры" }),
                ("\u{e900}", if en { "News" } else { "Новости" }),
                ("\u{e91c}", if en { "Sports" } else { "Спорт" }),
                ("\u{e7be}", if en { "Learning" } else { "Обучение" }),
                ("\u{e95e}", if en { "Podcasts" } else { "Подкасты" }),
            ]
            .iter()
            .enumerate()
            {
                row(11 + i, ico, t);
            }
        }
    }
}
// Only rewrite internal YouTube navigation, never a signed media link or a different host.
fn language(raw: &str, en: bool, replace: bool) -> Option<String> {
    let mut u = url::Url::parse(raw).ok()?;
    if u.scheme() != "https"
        || !matches!(
            u.domain()?,
            "www.youtube.com" | "youtube.com" | "m.youtube.com"
        )
        || !(matches!(
            u.path(),
            "/" | "/watch" | "/results" | "/shorts" | "/playlist"
        ) || ["/feed/", "/@", "/shorts/", "/channel/"]
            .iter()
            .any(|v| u.path().starts_with(v)))
    {
        return None;
    }
    if !replace && u.query_pairs().any(|(k, _)| k == "hl") {
        return None;
    }
    let pairs: Vec<_> = u
        .query_pairs()
        .filter(|(k, _)| k != "hl")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    u.query_pairs_mut()
        .clear()
        .extend_pairs(pairs)
        .append_pair("hl", if en { "en" } else { "ru" });
    Some(u.into())
}
impl Browser {
    pub(super) fn yt_en(&self) -> bool {
        self.page.as_ref().is_some_and(|d| d.youtube_en)
    }
    pub(super) fn switch_yt_locale(&mut self) {
        if let Some(url) = language(self.url(), !self.yt_en(), true) {
            self.visit(url)
        }
    }
    pub(super) fn localize(&self, url: String) -> String {
        if self.yt_en() {
            language(&url, true, false).unwrap_or(url)
        } else {
            url
        }
    }

    pub(super) fn discussion(&self) -> Option<&crate::engine::youtube::comments::Thread> {
        self.page.as_ref()?.discussion.as_deref()
    }
    pub(super) fn load_comments(&mut self, manual: bool) {
        let Some(state) = self.discussion() else {
            return;
        };
        if self.loading
            || self.program.is_some()
            || state.busy
            || !manual
                && (!state.pending()
                    || self
                        .layout
                        .boxes
                        .iter()
                        .find(|b| b.item as usize == state.marker)
                        .is_none_or(|b| {
                            b.y > self.scroll + self.screen.view() + self.screen.px(180)
                        }))
        {
            return;
        }
        if let Some(worker) = &self.loader
            && let Some(cursor) = self
                .page
                .as_mut()
                .and_then(|d| d.discussion.as_deref_mut())
                .and_then(|s| s.begin(manual))
        {
            worker.comments(cursor)
        }
    }
    pub(super) fn yt_top(&self) -> i32 {
        self.layout
            .boxes
            .first()
            .map_or(0, |b| b.y * 2 + b.height)
            .max(self.screen.px(58))
    }
    pub(super) fn rail_width(&self) -> i32 {
        if self.poster() && !self.rail.overlay {
            return 0;
        }
        let w = self.scale();
        if self.rail.overlay || (!self.rail.collapsed && self.screen.w >= w * 9) {
            (238 * w + 50) / 100
        } else {
            0
        }
    }
    pub(super) fn toggle_rail(&mut self) {
        if self.screen.w < self.scale() * 9 || self.poster() {
            self.rail.overlay = !self.rail.overlay;
        } else {
            self.rail.overlay = false;
            self.rail.collapsed = !self.rail.collapsed;
            if let Some(d) = &mut self.page {
                d.collapsed = self.rail.collapsed;
            }
            self.reflow()
        }
        self.redraw();
    }
    fn rows(&self, mut cb: impl FnMut(usize, RECT, &str, &str)) -> i32 {
        let w = self.rail_width();
        let sc = self.scale();
        let px = |n: i32| (sc * n + 50) / 100;
        let mut y = self.screen.bar() + self.yt_top() + px(6) - self.rail.offset;
        if let Some(doc) = &self.page {
            self.rail.rows(doc, self.url(), |id, ico, title| {
                if matches!(id, 2 | 7 | 10) {
                    y += px(10);
                }
                cb(id, rect(px(12), y, w - px(22), px(42)), ico, title);
                y += px(43);
            });
        }
        (y + self.rail.offset + px(10) - self.screen.h).max(0)
    }
    pub(super) fn rail_scroll(&mut self, x: i32, y: i32, delta: i32) -> bool {
        let mut pt = POINT { x, y };
        unsafe {
            ScreenToClient(self.hwnd, &mut pt);
        }
        if pt.x >= self.rail_width() || pt.y < self.screen.bar() + self.yt_top() {
            return false;
        }
        self.rail.offset =
            (self.rail.offset - (delta * self.scale() / 120)).clamp(0, self.rows(|_, _, _, _| {}));
        self.hover = Action::None;
        self.redraw();
        true
    }
    pub(super) fn rail_hit(&self, x: i32, y: i32) -> Option<Action> {
        if x >= self.rail_width() {
            return None;
        }
        let mut a = Action::None;
        self.rows(|id, r, _, _| {
            if inside(r, x, y) {
                a = Action::Rail(id)
            }
        });
        Some(a)
    }
    pub(super) fn draw_youtube(&self, c: &mut Canvas, focus: bool) {
        let s = self.screen;
        let top = s.bar();
        let h = self.yt_top();
        let sc = self.scale();
        let px = |n: i32| (sc * n + 50) / 100;
        let w = self.rail_width();
        let bg = crate::engine::youtube::BG;
        if w > 0 {
            c.fill(rect(0, top, w, s.view()), bg);
            self.rows(|id, r, ico, t| {
                if r.bottom < top + h || r.top >= s.h {
                    return;
                }
                if matches!(id, 2 | 7 | 10) {
                    c.fill(rect(r.left, r.top - px(5), w - px(22), 1), 0x303030);
                }
                let active = id == 0
                    && self
                        .url()
                        .split('?')
                        .next()
                        .is_some_and(|u| u.ends_with("youtube.com/"));
                if self.hover == Action::Rail(id) || active {
                    c.rounded(r, px(13), if active { 0x282828 } else { 0x383838 });
                }
                let icon = rect(px(25), r.top, px(29), px(42));
                if id >= 100 {
                    let b = rect(icon.left, r.top + px(7), px(28), px(28));
                    c.rounded(b, px(14), [0x156f68, 0x925128, 0x6354a4][id % 3]);
                    c.text(
                        b,
                        &t.chars().take(1).collect::<String>(),
                        px(15),
                        MEDIUM,
                        WHITE,
                    );
                } else {
                    c.icon(icon, ico, px(19), WHITE);
                }
                let group = match id {
                    2 => 1,
                    7 => 2,
                    10 => 4,
                    _ => 0,
                };
                if group != 0 {
                    c.icon(
                        rect(w - px(43), r.top, px(20), px(42)),
                        if self.rail.closed & group == 0 {
                            "\u{e70e}"
                        } else {
                            "\u{e70d}"
                        },
                        px(13),
                        WHITE,
                    );
                }
                c.left(
                    rect(
                        px(73),
                        r.top,
                        w - px(if group > 0 { 119 } else { 91 }),
                        px(42),
                    ),
                    t,
                    px(15),
                    if active { MEDIUM } else { 0 },
                    WHITE,
                );
            });
        }
        c.fill(rect(0, top, s.w, h), bg);
        search(
            c,
            rect(0, top, s.w, h),
            s,
            self.search,
            focus || self.hover == Action::Link(1),
            self.hover == Action::SignIn,
            self.yt_en(),
        );
    }
    pub(super) fn rail_click(&mut self, id: usize) {
        let Some(doc) = &self.page else { return };
        let url = self.url().to_owned();
        let path = match id {
            0 => "/",
            1 => "/shorts",
            2 | 7 | 10 => {
                self.rail.closed ^= match id {
                    2 => 1,
                    7 => 2,
                    _ => 4,
                };
                self.rail.offset = self.rail.offset.min(self.rows(|_, _, _, _| {}));
                self.redraw();
                return;
            }
            3 | 5 => {
                let list = if id == 3 {
                    &self.rail.history
                } else {
                    &self.rail.saved
                };
                unsafe {
                    let m = CreatePopupMenu();
                    if m.is_null() {
                        return;
                    }
                    if list.is_empty() {
                        AppendMenuW(
                            m,
                            MF_GRAYED,
                            0,
                            if doc.youtube_en {
                                w!("Nothing here yet")
                            } else {
                                w!("Список пока пуст")
                            },
                        );
                    }
                    for (i, (t, _)) in list.iter().enumerate() {
                        AppendMenuW(
                            m,
                            MF_STRING,
                            i + 1,
                            wide(&t.chars().take(64).collect::<String>().replace('&', "&&"))
                                .as_ptr(),
                        );
                    }
                    let mut pt = POINT::default();
                    GetCursorPos(&mut pt);
                    let picked = TrackPopupMenu(
                        m,
                        TPM_RETURNCMD | TPM_NONOTIFY,
                        pt.x,
                        pt.y,
                        0,
                        self.hwnd,
                        null(),
                    );
                    DestroyMenu(m);
                    if let Some((_, dest)) = list.get((picked - 1) as usize) {
                        self.visit(dest.clone());
                    }
                }
                self.photo_ready();
                return;
            }
            4 | 20 | 21 => {
                self.youtube_feed(id);
                return;
            }
            6 | 8 => {
                let (list, v) = if id == 6 {
                    (&mut self.rail.saved, (doc.title.clone(), url))
                } else if let Some(v) = &doc.channel {
                    (&mut self.rail.subscriptions, v.clone())
                } else {
                    return;
                };
                if let Some(i) = list.iter().position(|e| e.1 == v.1) {
                    list.remove(i);
                } else {
                    list.insert(0, v);
                    list.truncate(32);
                }
                self.redraw();
                return;
            }
            9 => "/feed/guide_builder",
            11..=19 => {
                let mut q = String::new();
                self.rail.rows(doc, &url, |i, _, t| {
                    if i == id {
                        q = t.into()
                    }
                });
                self.visit(crate::engine::youtube::search(&q));
                return;
            }
            100.. => {
                if let Some((_, ch)) = self.rail.subscriptions.get(id - 100) {
                    self.visit(format!("https://www.youtube.com{ch}"))
                }
                return;
            }
            _ => return,
        };
        self.visit(format!("https://www.youtube.com{path}"));
    }
}
#[test]
fn english_navigation_only_affects_youtube_pages() {
    let watch = "https://www.youtube.com/watch?v=abc12345678";
    let en = language(watch, true, false).unwrap();
    assert_eq!(en, format!("{watch}&hl=en"));
    assert_eq!(
        language(&en, false, true).unwrap(),
        format!("{watch}&hl=ru")
    );
    assert!(language(&en, true, false).is_none());
    for url in [
        "https://example.org/watch",
        "https://www.youtube.com/redirect",
        "https://www.youtube.com.evil.test/results",
    ] {
        assert!(language(url, true, false).is_none())
    }
}
