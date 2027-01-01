//! Standalone human-only window. No Browser instance or desktop state. Navigation
//! and memory policies are shared with the isolated desktop verification view.
use super::*;
use crate::mcp::handoff::{CLOSED, DECLINED, DONE};
use std::io::Read;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::*;
const FINISH: usize = 901;
const CANCEL: usize = 902;
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CLOSE => {
                PostQuitMessage(CLOSED);
                0
            }
            WM_COMMAND
                if matches!(wp, FINISH | CANCEL)
                    && lp != 0
                    && lp as HWND == GetDlgItem(hwnd, wp as i32) =>
            {
                PostQuitMessage(if wp == FINISH { DONE } else { CLOSED });
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
fn run(url: Url) -> i32 {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let title = w!("Rustotube · Запрос агента");
        let message = format!(
            "Открыть сайт для ручного действия?\n\n{}\n\nПроверьте адрес перед вводом данных. Используется отдельный временный профиль. Агент увидит только ваш выбор, без паролей и cookies. После завершения нажмите «Готово».",
            url.as_str()
        );
        if MessageBoxW(
            null_mut(),
            wide(&message).as_ptr(),
            title,
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND,
        ) != IDYES
        {
            return DECLINED;
        }
        let name = w!("RustotubeManual");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name,
            lpfnWndProc: Some(procedure),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return 1;
        }
        let mut s = Screen {
            dpi: GetDpiForSystem() as i32,
            tabs: 1,
            ..Default::default()
        };
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let w = s.px(1020).min(sw - 32);
        let h = s.px(820).min(sh - 80);
        let hwnd = CreateWindowExW(
            0,
            name,
            title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return 1;
        }
        let _icons = window_icons(hwnd);
        let result = manual_loop(hwnd, &mut s, url);
        DestroyWindow(hwnd);
        finish();
        result
    }
}
fn manual_loop(hwnd: HWND, s: &mut Screen, url: Url) -> i32 {
    unsafe {
        let mut fonts = Fonts::default();
        let control = |kind, text, id: usize| {
            CreateWindowExW(
                0,
                kind,
                text,
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                1,
                1,
                hwnd,
                id as HMENU,
                null_mut(),
                null(),
            )
        };
        let label = control(w!("STATIC"), w!("Открываем сайт…"), 900);
        let done = control(w!("BUTTON"), w!("Готово"), FINISH);
        let cancel = control(w!("BUTTON"), w!("Отмена"), CANCEL);
        for item in [label, done, cancel] {
            if item.is_null() {
                return 1;
            }
            SendMessageW(item, WM_SETFONT, fonts.get(s.px(15), 0) as usize, 0);
        }
        EnableWindow(done, 0);
        let (url, purpose) = account_target(url.as_str()).unwrap_or((url, Purpose::Handoff));
        let Ok(view) = View::create(hwnd, *s, url, purpose, 0, true) else {
            return 1;
        };
        if SetTimer(hwnd, TIMER, 500, None) == 0 {
            return 1;
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut msg = MSG::default();
        loop {
            let ready = GetMessageW(&mut msg, null_mut(), 0, 0);
            if ready <= 0 {
                return if ready == 0 { msg.wParam as i32 } else { 1 };
            }
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            if r.right > 0 && r.bottom > 0 && (r.right != s.w || r.bottom != s.h) {
                s.w = r.right;
                s.h = r.bottom;
                MoveWindow(
                    label,
                    s.px(16),
                    s.px(18),
                    (s.w - s.px(264)).max(1),
                    s.px(33),
                    1,
                );
                for (item, x) in [(done, 230), (cancel, 118)] {
                    MoveWindow(item, s.w - s.px(x), s.px(11), s.px(104), s.px(36), 1);
                }
                view.resize(*s, RECT::default(), 0);
            }
            if msg.hwnd == hwnd && msg.message == WM_TIMER && msg.wParam == TIMER {
                if view.signal.get().is_some()
                    || (view.controller.borrow().is_none()
                        && view.started.elapsed().as_secs() > START_TIMEOUT)
                {
                    return 1;
                }
                // Reserve room for the MCP process and both capped script workers.
                if let Ok(usage) = view.sample()
                    && usage.private.max(usage.working) > 300 * crate::isolation::MIB
                {
                    return 1;
                }
                EnableWindow(done, i32::from(view.controller.borrow().is_some()));
                let prefix = if view.blocked.get() {
                    "Переход заблокирован"
                } else {
                    "Только вы"
                };
                let hint = format!("{prefix}   ·   {}", view.origin());
                if read_text(label) != hint {
                    set_text(label, &hint);
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
pub(crate) fn manual_window() -> i32 {
    let mut raw = String::new();
    if std::io::stdin()
        .take(1025)
        .read_to_string(&mut raw)
        .is_err()
        || raw.len() > 1024
    {
        return 1;
    }
    let Some(url) = allowed(&raw) else { return 1 };
    if url.query().is_some() || url.fragment().is_some() {
        return 1;
    }
    run(url)
}
