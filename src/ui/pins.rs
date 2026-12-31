//! Only explicit, validated bookmarks are persisted. Never import history.
use super::*;
use std::{fs, path::PathBuf};
const MAX: usize = 5;
fn file() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Rustotube")
            .join("pins.json"),
    )
}
pub(super) fn load() -> Vec<String> {
    let Some(path) = file().filter(|p| p.metadata().is_ok_and(|m| m.len() < 65536)) else {
        return vec![];
    };
    let saved: Vec<String> = fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    saved
        .iter()
        .filter_map(|s| net::web(s, None).ok().map(Into::into))
        .take(MAX)
        .collect()
}
fn save(pins: &[String]) -> std::io::Result<()> {
    use std::io::Write;
    let path = file().ok_or_else(|| std::io::Error::other("No profile directory"))?;
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&serde_json::to_vec(pins)?)?;
    tmp.persist(path)?;
    Ok(())
}
impl Browser {
    fn pin_dialog(&self, msg: &str, style: u32) -> bool {
        unsafe {
            MessageBoxW(
                self.hwnd,
                wide(msg).as_ptr(),
                w!("Rustotube · Ярлыки"),
                style,
            ) == IDYES
        }
    }
    fn store_pins(&mut self, pins: Vec<String>) {
        if save(&pins).is_ok() {
            self.pins = pins;
            self.redraw()
        } else {
            self.pin_dialog("Не удалось сохранить ярлыки.", MB_ICONERROR);
        }
    }
    fn add_pin(&mut self, s: &str) {
        if self.pins.len() >= MAX {
            self.pin_dialog(
                "Уже пять ярлыков. Чтобы удалить один, нажмите его правой кнопкой.",
                MB_ICONINFORMATION,
            );
            return;
        }
        let Ok(url) = net::web(s, None) else {
            self.pin_dialog("Откройте сайт и нажмите Ctrl+D.", MB_ICONINFORMATION);
            return;
        };
        if self.pins.iter().any(|v| v == url.as_str()) {
            self.pin_dialog("Этот адрес уже закреплён.", MB_ICONINFORMATION);
            return;
        }
        if self.pin_dialog(
            &format!("Добавить на стартовую страницу?\n\n{url}"),
            MB_YESNO | MB_ICONQUESTION,
        ) {
            let mut pins = self.pins.clone();
            pins.push(url.into());
            self.store_pins(pins)
        }
    }
    pub(super) fn pin_current(&mut self) {
        if self.home() {
            self.pin_click(self.pins.len())
        } else {
            let dest = self.url().to_owned();
            self.add_pin(&dest)
        }
    }
    pub(super) fn unpin(&mut self, i: usize) {
        if let Some(url) = self.pins.get(i)
            && self.pin_dialog(
                &format!("Убрать ярлык?\n\n{url}"),
                MB_YESNO | MB_ICONQUESTION,
            )
        {
            let mut pins = self.pins.clone();
            pins.remove(i);
            self.store_pins(pins)
        }
    }
    pub(super) fn pin_click(&mut self, i: usize) {
        if let Some(url) = self.pins.get(i) {
            self.visit(url.clone());
            return;
        }
        let picked = unsafe {
            let m = CreatePopupMenu();
            if m.is_null() {
                return;
            }
            AppendMenuW(m, MF_STRING, 1, w!("YouTube"));
            AppendMenuW(m, MF_STRING, 2, w!("Википедия"));
            AppendMenuW(m, MF_STRING, 3, w!("Адрес из строки поиска…"));
            AppendMenuW(m, MF_STRING, 4, w!("Как добавить другой сайт?"));
            let r = self.screen.pin_area(i, self.pins.len());
            let mut pt = POINT {
                x: (r.left + r.right) / 2,
                y: r.bottom,
            };
            ClientToScreen(self.hwnd, &mut pt);
            let id = TrackPopupMenu(
                m,
                TPM_CENTERALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            );
            DestroyMenu(m);
            id
        };
        match picked {
            1 => self.add_pin("https://www.youtube.com/"),
            2 => self.add_pin("https://ru.wikipedia.org/"),
            3 => {
                let q = read_text(self.search);
                if q.trim().is_empty() || !q.contains('.') || q.contains(char::is_whitespace) {
                    self.pin_dialog(
                        "Введите адрес сайта в поле поиска, затем снова нажмите «Добавить».",
                        MB_ICONINFORMATION,
                    );
                    self.act(Action::Search)
                } else if let Ok(url) = net::address(&q) {
                    self.add_pin(&url)
                }
            }
            4 => {
                self.pin_dialog("Откройте любой сайт и нажмите Ctrl+D. Чтобы убрать ярлык, нажмите его правой кнопкой мыши.",MB_ICONINFORMATION);
            }
            _ => {}
        }
    }
}
