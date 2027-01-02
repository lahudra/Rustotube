//! Search preferences and a short-lived view of local, user-entered queries.
use super::*;
use crate::net::Provider;
use zeroize::{Zeroize, Zeroizing};
const FILE: &str = "queries.dpapi";
const LIMIT: usize = 160 * 1024;
const ENGINE: &str = "search.txt";
pub(super) fn load_provider() -> Provider {
    let saved = store::path(ENGINE)
        .and_then(std::fs::File::open)
        .and_then(|f| store::bounded(f, 32))
        .unwrap_or_default();
    Provider::ALL
        .into_iter()
        .find(|p| p.label().as_bytes() == saved.as_slice())
        .unwrap_or_default()
}
fn history() -> std::io::Result<Zeroizing<Vec<String>>> {
    store::load(FILE, LIMIT).map(Zeroizing::new)
}
fn insert(all: &mut Vec<String>, text: &str) {
    let text = text.trim();
    if text.is_empty() || text.len() > 512 || text.contains(char::is_control) {
        return;
    }
    let lower = text.to_lowercase();
    all.retain(|q| q.to_lowercase() != lower);
    all.insert(0, text.into());
    all.truncate(128);
}
#[derive(Default)]
pub(super) struct Suggestions {
    source: Option<Action>,
    all: Zeroizing<Vec<String>>,
    input: String,
    visible: Vec<usize>,
    selected: Option<usize>,
}
impl Drop for Suggestions {
    fn drop(&mut self) {
        self.input.zeroize()
    }
}
impl Browser {
    pub(super) fn engine(&self) -> Provider {
        self.tabs[self.active].engine.unwrap_or(self.provider)
    }
    pub(super) fn search_hint(&self) {
        cue(
            self.search,
            &format!("Поиск в {} или адрес сайта", self.engine().label()),
        )
    }
    pub(super) fn pick_engine(&mut self, home: bool) {
        let r = self.screen.area(if home {
            Action::Search
        } else {
            Action::Address
        });
        let mut pt = POINT {
            x: r.left,
            y: r.bottom,
        };
        let choice = unsafe {
            let m = CreatePopupMenu();
            if m.is_null() {
                return;
            }
            let icons =
                Provider::ALL.map(|provider| ProviderImage::new(provider, self.screen.px(18)));
            for (i, p) in Provider::ALL.iter().enumerate() {
                let active = self.engine() == *p;
                let label = format!("{}\t{}", p.label(), if active { "✓" } else { " " });
                AppendMenuW(
                    m,
                    MF_STRING | if active { MF_CHECKED } else { 0 },
                    i + 1,
                    wide(&label).as_ptr(),
                );
                if let Some(image) = &icons[i] {
                    let info = MENUITEMINFOW {
                        cbSize: size_of::<MENUITEMINFOW>() as _,
                        fMask: MIIM_BITMAP,
                        hbmpItem: image.bitmap(),
                        ..Default::default()
                    };
                    SetMenuItemInfoW(m, i as u32, 1, &info);
                }
            }
            ClientToScreen(self.hwnd, &mut pt);
            let id = TrackPopupMenu(
                m,
                TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            );
            DestroyMenu(m);
            id
        };
        if let Some(&p) = Provider::ALL.get(choice.wrapping_sub(1) as usize) {
            if self.incognito() {
                self.tabs[self.active].engine = Some(p)
            } else {
                self.provider = p;
                if store::write(ENGINE, p.label().as_bytes()).is_err() {
                    self.alert("Поисковик изменён только на этот сеанс: ошибка записи.")
                }
            }
            if self.home() {
                self.search_hint()
            }
            self.redraw();
        }
    }
    pub(super) fn alert(&self, text: &str) {
        unsafe {
            MessageBoxW(
                self.hwnd,
                wide(text).as_ptr(),
                w!("Rustotube"),
                MB_ICONINFORMATION,
            );
        }
    }
    pub(super) fn remember_query(&self, text: &str) {
        if self.incognito() || self.challenge.is_some() || text.len() > 512 {
            return;
        }
        if let Ok(mut all) = history() {
            insert(&mut all, text);
            let _ = store::save(FILE, &*all, LIMIT);
        }
    }
    pub(super) fn sync_suggestions(&mut self) {
        let f = unsafe { GetFocus() };
        let source = if self.incognito()
            || self.find
            || self.challenge.is_some()
            || self.current_media()
            || self.screen.fullscreen()
        {
            None
        } else if f == self.address {
            Some(Action::Address)
        } else if f == self.search && self.home() {
            Some(Action::Search)
        } else {
            None
        };
        let changed = source != self.suggestions.source;
        if changed {
            self.suggestions = Default::default();
            self.suggestions.source = source;
            if source.is_some() {
                self.suggestions.all = history().unwrap_or_default()
            }
            self.redraw();
        }
        if source.is_none() {
            return;
        }
        let text = read_text(f);
        let obscured = self.pins_obscured();
        let panel = self.suggestion_box();
        let s = &mut self.suggestions;
        if !changed && s.input == text {
            return;
        }
        s.input.zeroize();
        s.input = text;
        s.selected = None;
        let filter = s.input.trim().to_lowercase();
        s.visible = s
            .all
            .iter()
            .enumerate()
            .filter(|(_, q)| q.to_lowercase().contains(&filter))
            .map(|(i, _)| i)
            .collect();
        if obscured != self.pins_obscured() {
            self.redraw()
        }
        self.dirty(panel);
        self.dirty(self.suggestion_box());
    }
    pub(super) fn pins_obscured(&self) -> bool {
        self.suggestions.source == Some(Action::Search) && self.suggestion_rows() > 0
    }
    fn suggestion_rows(&self) -> usize {
        let s = self.screen;
        let top = if self.suggestions.source == Some(Action::Search) {
            s.area(Action::Search).bottom
        } else {
            s.bar()
        };
        self.suggestions
            .visible
            .len()
            .min(6)
            .min(((s.h - top - s.px(28)).max(0) / s.px(38)) as usize)
    }
    fn suggestion_box(&self) -> RECT {
        let s = self.screen;
        let home = self.suggestions.source == Some(Action::Search);
        let r = s.area(if home {
            Action::Search
        } else {
            Action::Address
        });
        rect(
            r.left,
            if home {
                r.bottom + s.px(8)
            } else {
                s.bar() + s.px(4)
            },
            r.right - r.left,
            self.suggestion_rows() as i32 * s.px(38) + s.px(12),
        )
    }
    pub(super) fn draw_suggestions(&self, c: &mut Canvas) {
        let n = self.suggestion_rows();
        if n == 0 {
            return;
        }
        let dark = self.dark();
        let p = |n| self.screen.px(n);
        let panel = self.suggestion_box();
        c.rounded(panel, p(16), if dark { 0x3c4552 } else { 0xcbd3df });
        c.rounded(inset(panel, 1), p(15), if dark { 0x1e222a } else { WHITE });
        let muted = if dark { 0xaab6ca } else { MUTED };
        for (i, &index) in self.suggestions.visible.iter().take(n).enumerate() {
            let r = rect(
                panel.left + p(6),
                panel.top + p(6) + i as i32 * p(38),
                panel.right - panel.left - p(12),
                p(38),
            );
            if self.suggestions.selected == Some(i) {
                c.rounded(r, p(10), if dark { 0x303e56 } else { 0xe1edff });
            }
            c.icon(rect(r.left, r.top, p(36), p(38)), "\u{e823}", p(15), muted);
            c.left(
                rect(r.left + p(38), r.top, r.right - r.left - p(80), p(38)),
                &self.suggestions.all[index],
                p(15),
                0,
                if dark { 0xf0f3fa } else { INK },
            );
            c.icon(
                rect(r.right - p(38), r.top, p(38), p(38)),
                "\u{e711}",
                p(13),
                muted,
            );
        }
    }
    fn choose_query(&mut self, i: usize, remove: bool) {
        let Some(&index) = self.suggestions.visible.get(i) else {
            return;
        };
        let q = self.suggestions.all[index].clone();
        if remove {
            let result = history().and_then(|mut all| {
                all.retain(|s| s != &q);
                store::save(FILE, &*all, LIMIT)
            });
            if result.is_err() {
                self.alert("Не удалось удалить запрос.");
                return;
            }
            self.suggestions = Default::default();
            self.sync_suggestions();
            self.redraw();
        } else {
            self.navigate(&q)
        }
    }
    pub(super) fn suggestion_click(&mut self, x: i32, y: i32) -> bool {
        let panel = self.suggestion_box();
        if self.suggestion_rows() > 0 && inside(panel, x, y) {
            let i = (y - panel.top - self.screen.px(6)).max(0) / self.screen.px(38);
            if (i as usize) < self.suggestion_rows() {
                self.choose_query(i as usize, x >= panel.right - self.screen.px(46))
            }
            return true;
        }
        if self.challenge.is_none() && !self.find && !self.screen.full {
            for home in [true, false] {
                if home && !self.home() {
                    continue;
                }
                let r = self.screen.area(if home {
                    Action::Search
                } else {
                    Action::Address
                });
                if inside(r, x, y)
                    && x < self.screen.edit(!home).left
                    && (home || self.home() || unsafe { GetFocus() } == self.address)
                {
                    self.pick_engine(home);
                    return true;
                }
            }
        }
        false
    }
    pub(super) fn suggestion_key(&mut self, k: u16) -> bool {
        let n = self.suggestion_rows();
        if n == 0 {
            return false;
        }
        let i = self.suggestions.selected;
        match k {
            VK_DOWN => self.suggestions.selected = Some(i.map_or(0, |i| (i + 1) % n)),
            VK_UP => self.suggestions.selected = Some(i.map_or(n - 1, |i| (i + n - 1) % n)),
            VK_RETURN if i.is_some() => self.choose_query(i.unwrap(), false),
            VK_DELETE if i.is_some() && unsafe { GetKeyState(VK_SHIFT as i32) } < 0 => {
                self.choose_query(i.unwrap(), true)
            }
            VK_ESCAPE => self.suggestions.visible.clear(),
            _ => return false,
        }
        self.redraw();
        true
    }
    pub(super) fn clear_queries(&mut self) {
        if self.incognito() {
            return;
        }
        if unsafe {
            MessageBoxW(
                self.hwnd,
                w!("Удалить все сохранённые поисковые запросы?"),
                w!("История поиска"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            )
        } != IDYES
        {
            return;
        }
        if let Err(e) = store::path(FILE).and_then(std::fs::remove_file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.alert("Не удалось очистить историю поиска.")
        }
        self.suggestions = Default::default();
        self.redraw();
    }
}
#[test]
fn history_is_recent_bounded_and_distinct() {
    let mut all = vec![];
    for i in 0..150 {
        insert(&mut all, &i.to_string())
    }
    insert(&mut all, " тест ");
    insert(&mut all, "Тест");
    insert(&mut all, "123");
    assert_eq!(all.len(), 128);
    assert_eq!(&all[..3], &["123", "Тест", "149"]);
}
#[test]
fn only_bare_queries_use_provider() {
    for p in Provider::ALL {
        let mut q = false;
        let dest = net::destination("игры & музыка", p, &mut q).unwrap();
        assert!(q);
        let u = net::web(&dest, None).unwrap();
        assert_eq!(u.query_pairs().next().unwrap().1, "игры & музыка");
        let yt = net::destination("yt кот", p, &mut q).unwrap();
        assert!(q);
        assert_eq!(yt, crate::engine::youtube::search("кот"));
        for text in ["yt", "example.org", "https://example.com/?token=1", HOME] {
            net::destination(text, p, &mut q).unwrap();
            assert!(!q);
        }
    }
}
