#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod engine;
mod isolation;
mod mcp;
mod media;
mod net;
mod script;
mod ubo;
mod ui;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn main() {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    if std::env::args().nth(1).as_deref() == Some("--media-worker") {
        return media::worker::run();
    }
    if std::env::args().nth(1).as_deref() == Some("--script-worker") {
        return script::worker();
    }
    if isolation::cap_browser().is_err() {
        if std::env::args().nth(1).as_deref() != Some("--mcp") {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    wide("Windows не позволила установить лимит памяти. Запуск отменён.").as_ptr(),
                    wide("Rustotube").as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        return mcp::serve();
    }
    if std::env::args().nth(1).as_deref() == Some("--mcp-window") {
        std::process::exit(ui::manual_window());
    }
    ui::run()
}
