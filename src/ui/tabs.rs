use super::*;
use crate::media;

const MAX_TABS: usize = 8;
#[derive(Default)]
pub struct Tab {
    visits: Vec<Visit>,
    index: usize,
    zoom: i32,
    pub stopped: bool,
    pub private: bool,
    rail: Option<youtube::Rail>,
    pub engine: Option<net::Provider>,
}
impl Browser {
    pub fn incognito(&self) -> bool {
        self.tabs[self.active].private
    }
    fn park_private(&mut self) {
        if self.incognito() {
            let private =
                std::mem::replace(&mut self.rail, self.normal_rail.take().unwrap_or_default());
            self.tabs[self.active].rail = Some(private);
        }
    }
    fn save_tab(&mut self) {
        self.park_private();
        self.history[self.index].scroll = self.scroll;
        let tab = &mut self.tabs[self.active];
        *tab = Tab {
            visits: std::mem::take(&mut self.history),
            index: self.index,
            zoom: self.zoom,
            ..std::mem::take(tab)
        };
    }
    fn activate(&mut self, i: usize) {
        self.active = i;
        self.screen.tabs = self.tabs.len();
        let tab = std::mem::take(&mut self.tabs[i]);
        self.history = tab.visits;
        self.index = tab.index;
        self.zoom = tab.zoom;
        self.page = None;
        self.resize();
        self.tabs[i].stopped = tab.stopped;
        self.tabs[i].private = tab.private;
        self.tabs[i].engine = tab.engine;
        if tab.private {
            self.normal_rail = Some(std::mem::replace(
                &mut self.rail,
                tab.rail.unwrap_or_default(),
            ));
        }
        self.open(false)
    }
    pub fn switch_tab(&mut self, i: usize) {
        if i != self.active && i < self.tabs.len() {
            self.save_tab();
            self.activate(i)
        }
    }
    pub fn new_tab(&mut self) {
        self.add_tab(false)
    }
    pub fn add_tab(&mut self, private: bool) {
        if self.tabs.len() >= MAX_TABS {
            unsafe {
                MessageBoxW(
                    self.hwnd,
                    w!("Открыто 8 вкладок. Закройте одну из них, чтобы открыть новую."),
                    w!("Rustotube"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            return;
        }
        self.save_tab();
        self.tabs.push(Tab {
            visits: vec![Visit {
                url: HOME.into(),
                scroll: 0,
            }],
            index: 0,
            zoom: 100,
            stopped: false,
            private,
            rail: None,
            engine: None,
        });
        self.titles.push("Стартовая страница".into());
        self.activate(self.tabs.len() - 1);
        focus(self.address)
    }
    pub fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            unsafe {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            }
            return;
        }
        if self.player.as_ref().is_some_and(|p| p.tab == i) {
            self.end_media()
        }
        if let Some(p) = &mut self.player
            && p.tab > i
        {
            p.tab -= 1
        }
        if i == self.active {
            self.park_private()
        }
        self.tabs.remove(i);
        self.titles.remove(i);
        self.screen.tabs = self.tabs.len();
        self.hover = Action::None;
        if i == self.active {
            self.activate(i.min(self.tabs.len() - 1))
        } else {
            if self.active > i {
                self.active -= 1
            }
            self.resize()
        }
    }
    pub fn select_file(&mut self) {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut name = [0u16; 4096];
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.hwnd,
            lpstrFilter: w!(
                "Аудио и видео\0*.mp4;*.m4v;*.mov;*.webm;*.mp3;*.m4a;*.aac;*.flac;*.wav\0"
            ),
            lpstrFile: name.as_mut_ptr(),
            nMaxFile: name.len() as u32,
            lpstrTitle: w!("Открыть видео или аудио"),
            Flags: OFN_DONTADDTORECENT
                | OFN_FILEMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_PATHMUSTEXIST
                | OFN_HIDEREADONLY,
            ..Default::default()
        };
        if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
            let path = String::from_utf16_lossy(
                &name[..name.iter().position(|v| *v == 0).unwrap_or(name.len())],
            );
            if let Some(url) = media::local_path(std::path::Path::new(&path)) {
                self.visit(url)
            } else {
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        w!("Выберите поддерживаемый локальный медиафайл."),
                        w!("Rustotube"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
        }
        // A modal dialog may have pumped a pending worker notification.
        if self.loading {
            self.ready()
        }
        self.redraw()
    }
}
