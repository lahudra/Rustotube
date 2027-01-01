//! Resource dialogs keep native tab order, keyboard handling and accessible labels.
use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::*, System::LibraryLoader::GetModuleHandleW, UI::HiDpi::GetDpiForWindow,
};
use zeroize::{Zeroize, Zeroizing};
#[derive(Default)]
pub(super) struct Dialog {
    pub dark: bool,
    pub fields: Vec<String>,
    pub rows: Vec<String>,
    pub selected: usize,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        self.fields.zeroize();
        self.rows.zeroize();
    }
}
impl Dialog {
    pub fn run(&mut self, owner: HWND, id: usize) -> i32 {
        // The modal loop returns before self can move. No reference to the Browser
        // is passed into it. Other messages may run while the dialog is displayed.
        unsafe {
            DialogBoxParamW(
                GetModuleHandleW(null()),
                std::ptr::without_provenance(id),
                owner,
                Some(proc),
                self as *mut Self as isize,
            ) as i32
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            let state = &*(lp as *const Dialog);
            SetWindowLongPtrW(h, GWLP_USERDATA, lp);
            let dark = i32::from(state.dark);
            DwmSetWindowAttribute(
                h,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast(),
                4,
            );
            for (i, value) in state.fields.iter().enumerate() {
                let e = GetDlgItem(h, 201 + i as i32);
                if state.dark {
                    SetWindowTheme(e, w!("DarkMode_Explorer"), null());
                }
                SendMessageW(
                    e,
                    EM_LIMITTEXT,
                    if i == 0 && state.fields.len() == 2 {
                        60
                    } else {
                        net::MAX_URL
                    },
                    0,
                );
                SendMessageW(e, EM_SETMARGINS, 3, 0x00060006);
                set_text(e, value);
            }
            let list = GetDlgItem(h, 210);
            if !list.is_null() {
                for row in &state.rows {
                    SendMessageW(list, LB_ADDSTRING, 0, wide(row).as_ptr() as isize);
                }
                SendMessageW(list, LB_SETCURSEL, state.selected, 0);
                for id in [221, 222, 224] {
                    EnableWindow(GetDlgItem(h, id), i32::from(!state.rows.is_empty()));
                }
            }
            return 1;
        }
        let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Dialog;
        if ptr.is_null() {
            return 0;
        }
        let dark = (*ptr).dark;
        let bg = if dark { 0x20232a } else { 0xf6f7fb };
        let fg = if dark { 0xf1f4fb } else { INK };
        let field = if dark { 0x2e333d } else { WHITE };
        match msg {
            WM_CTLCOLORSTATIC | WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let dc = wp as HDC;
                let fill = if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) {
                    field
                } else {
                    bg
                };
                SetTextColor(dc, rgb(fg));
                SetBkColor(dc, rgb(fill));
                SetDCBrushColor(dc, rgb(fill));
                GetStockObject(DC_BRUSH) as isize
            }
            WM_DRAWITEM if lp != 0 => {
                let d = &*(lp as *const DRAWITEMSTRUCT);
                let dc = d.hDC;
                let saved = SaveDC(dc);
                SetBkMode(dc, TRANSPARENT as i32);
                SelectObject(dc, GetStockObject(DC_BRUSH));
                SelectObject(dc, GetStockObject(NULL_PEN));
                let p = GetDpiForWindow(h) as i32;
                let primary = matches!(d.CtlID, 1 | 220);
                let accent = if dark { 0x98c3ff } else { ACCENT };
                let fill = if d.itemState & ODS_SELECTED != 0 {
                    if dark { 0x54637c } else { 0xcbd6ea }
                } else if primary {
                    accent
                } else {
                    field
                };
                let color = if d.itemState & ODS_DISABLED != 0 {
                    0x828899
                } else if primary && dark {
                    0x12253f
                } else if primary {
                    WHITE
                } else {
                    fg
                };
                let mut fonts = Fonts::default();
                let mut c = Canvas::from_dc(dc, &mut fonts);
                let r = d.rcItem;
                let radius = 9 * p / 96;
                c.fill(r, bg);
                c.rounded(
                    r,
                    radius,
                    if d.itemState & ODS_FOCUS != 0 {
                        accent
                    } else if dark {
                        0x454d5f
                    } else {
                        0xced6e1
                    },
                );
                c.rounded(inset(r, 1), radius - 1, fill);
                c.text(r, &read_text(d.hwndItem), 14 * p / 96, MEDIUM, color);
                RestoreDC(dc, saved);
                1
            }
            WM_COMMAND => {
                let id = wp as u16 as i32;
                if !matches!(id, IDOK | IDCANCEL | 220..=224) {
                    return 0;
                }
                if id == IDOK {
                    let n = (*ptr).fields.len();
                    if n == 0 {
                        return 1;
                    }
                    let mut values = Vec::new();
                    for i in 0..n {
                        let mut buf = Zeroizing::new(vec![0u16; net::MAX_URL + 1]);
                        let len =
                            GetDlgItemTextW(h, 201 + i as i32, buf.as_mut_ptr(), buf.len() as i32);
                        values.push(String::from_utf16_lossy(&buf[..len as usize]));
                    }
                    (*ptr).fields = values;
                } else if matches!(id, 221 | 222) {
                    let i = SendDlgItemMessageW(h, 210, LB_GETCURSEL, 0, 0);
                    if i < 0 {
                        return 1;
                    }
                    (*ptr).selected = i as usize;
                }
                EndDialog(h, id as isize);
                1
            }
            WM_CLOSE => {
                EndDialog(h, IDCANCEL as isize);
                1
            }
            _ => 0,
        }
    }
}
