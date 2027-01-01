//! Windows app preference, read once and again on system notifications. No polling.
use super::*;
use std::{fs, path::PathBuf};
use windows_sys::Win32::System::Registry::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
impl Theme {
    const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
    fn file() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join("Rustotube")
                .join("theme.txt"),
        )
    }
    pub fn load() -> Self {
        match Self::file()
            .filter(|p| p.metadata().is_ok_and(|m| m.len() < 32))
            .and_then(|p| fs::read_to_string(p).ok())
            .as_deref()
        {
            Some("dark") => Self::Dark,
            Some("light") => Self::Light,
            _ => Self::System,
        }
    }
    fn save(self) -> std::io::Result<()> {
        let path = Self::file().ok_or_else(|| std::io::Error::other("Missing profile"))?;
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(
            path,
            match self {
                Self::System => "system",
                Self::Light => "light",
                Self::Dark => "dark",
            },
        )
    }
    fn dark(self, system: bool, youtube: bool) -> bool {
        self == Self::Dark || self == Self::System && (system || youtube)
    }
}
pub(super) fn system_dark() -> bool {
    let mut value = 1u32;
    let mut size = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        ) == 0
            && value == 0
    }
}
pub(super) const FIELD: u32 = 0x24272e;
impl Browser {
    pub(super) fn dark(&self) -> bool {
        self.theme.dark(
            self.system_dark,
            [
                "https://www.youtube.com/",
                "https://youtube.com/",
                "https://m.youtube.com/",
                "https://youtu.be/",
            ]
            .iter()
            .any(|s| self.url().starts_with(s)),
        )
    }
    pub(super) fn color_edits(&self) {
        let dark = self.dark();
        let field = if dark { FIELD } else { 0 };
        unsafe {
            for (edit, color) in [
                (self.address, field),
                (
                    self.search,
                    if self.home() {
                        field
                    } else if self.video_search() {
                        0x121212
                    } else if self.duck() {
                        0x191919
                    } else {
                        0
                    },
                ),
            ] {
                if GetWindowLongPtrW(edit, GWLP_USERDATA) != color as isize {
                    SetWindowLongPtrW(edit, GWLP_USERDATA, color as isize);
                    InvalidateRect(edit, null(), 1);
                }
            }
        }
    }
    pub(super) fn update_theme(&mut self) {
        self.system_dark = system_dark();
        let dark = self.dark();
        self.color_edits();
        if self.home() {
            self.glass = Some(Glass::new(dark));
        }
        if let Some(view) = &self.challenge {
            view.apply_theme(dark);
        }
        self.redraw();
    }
    pub(super) fn choose_theme(&mut self, id: usize) {
        if let Some(&choice) = Theme::ALL.get(id.wrapping_sub(30)) {
            self.theme = choice;
            if !self.incognito() && choice.save().is_err() {
                self.notice = Some("Не удалось сохранить тему");
            }
            self.update_theme();
        }
    }
    pub(super) fn theme_menu(&self) -> HMENU {
        unsafe {
            let m = CreatePopupMenu();
            if !m.is_null() {
                for (i, label) in ["Системная", "Светлая", "Тёмная"].iter().enumerate()
                {
                    AppendMenuW(
                        m,
                        MF_STRING
                            | if self.theme == Theme::ALL[i] {
                                MF_CHECKED
                            } else {
                                0
                            },
                        30 + i,
                        wide(label).as_ptr(),
                    );
                }
            }
            m
        }
    }
    pub(super) fn show_themes(&mut self) {
        unsafe {
            let m = self.theme_menu();
            if m.is_null() {
                return;
            }
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            let id = TrackPopupMenu(
                m,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            );
            DestroyMenu(m);
            self.choose_theme(id as usize);
        }
    }
}
#[test]
fn system_and_override() {
    assert!(Theme::System.dark(false, true));
    assert!(!Theme::System.dark(false, false));
    assert!(Theme::System.dark(true, false));
    assert!(!Theme::Light.dark(true, true));
    assert!(Theme::Dark.dark(false, false));
}
