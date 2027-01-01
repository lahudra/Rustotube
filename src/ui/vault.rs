//! Opt-in local records. No page hooks, cookie access or access to WebView's password database.
use super::*;
use std::{
    fs::File,
    io::{self, Write},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
};
use zeroize::{Zeroize, Zeroizing};
const FILE: &str = "logins.dpapi";
const LIMIT: usize = 2 * 1024 * 1024;
const MAX: usize = 2000;
#[derive(serde::Serialize, serde::Deserialize)]
struct Login {
    url: String,
    username: String,
    password: String,
}
impl Drop for Login {
    fn drop(&mut self) {
        self.password.zeroize();
        self.username.zeroize();
    }
}
fn login(site: &str, user: &str, password: &str) -> Option<Login> {
    let mut query = false;
    let url = net::web(
        &net::destination(site, net::Provider::Lite, &mut query).ok()?,
        None,
    )
    .ok()?;
    if query
        || url.scheme() != "https"
        || password.is_empty()
        || user.len() > 2048
        || password.len() > 8192
        || user.contains(char::is_control)
        || password.contains('\0')
    {
        return None;
    }
    Some(Login {
        url: url.origin().ascii_serialization(),
        username: user.into(),
        password: password.into(),
    })
}
fn parse(bytes: &[u8]) -> Option<(Vec<Login>, usize)> {
    let mut reader = csv::ReaderBuilder::new().from_reader(bytes);
    let header = reader.headers().ok()?;
    let find = |aliases: &[&str]| {
        header
            .iter()
            .position(|v| aliases.iter().any(|s| s.eq_ignore_ascii_case(v.trim())))
    };
    let site = find(&["url", "origin", "website", "login_uri"])?;
    let user = find(&["username", "login_username", "login"])?;
    let pass = find(&["password", "login_password"])?;
    let mut items = Vec::new();
    let mut skipped = 0;
    for row in reader.records() {
        let row = row.ok()?;
        if let Some(entry) = login(row.get(site)?, row.get(user)?, row.get(pass)?) {
            items.push(entry)
        } else {
            skipped += 1;
        }
        if items.len() > MAX {
            return None;
        }
    }
    (!items.is_empty()).then_some((items, skipped))
}
fn export(out: impl Write, items: &[Login]) -> io::Result<()> {
    let mut writer = csv::Writer::from_writer(out);
    writer.write_record(["name", "url", "username", "password", "note"])?;
    for l in items {
        writer.write_record([
            l.url.trim_start_matches("https://"),
            &l.url,
            &l.username,
            &l.password,
            "",
        ])?;
    }
    writer.flush()
}
fn pick(owner: HWND, save: bool) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = [0u16; 4096];
    let mut d = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFilter: w!("CSV UTF-8\0*.csv\0"),
        lpstrDefExt: w!("csv"),
        Flags: OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let success = unsafe {
        if save {
            GetSaveFileNameW(&mut d)
        } else {
            GetOpenFileNameW(&mut d)
        }
    };
    if success == 0 {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buf[..buf.iter().position(|&v| v == 0)?]).into())
}
fn confirm(owner: HWND, msg: &str) -> bool {
    unsafe {
        MessageBoxW(
            owner,
            wide(msg).as_ptr(),
            w!("Rustotube · Пароли"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}
// This is an additional consent gate for the two UI actions that reveal plaintext.
// DPAPI remains the on-disk boundary. No PIN, fingerprint or passkey enters Rustotube.
fn verify_owner(hwnd: HWND) -> windows::core::Result<bool> {
    use windows::{
        Security::Credentials::UI::{
            UserConsentVerificationResult as Outcome, UserConsentVerifier as Verifier,
            UserConsentVerifierAvailability as State,
        },
        Win32::System::WinRT::IUserConsentVerifierInterop,
    };
    use windows_future::{AsyncStatus, IAsyncOperation};
    super::challenge::init()?;
    match Verifier::CheckAvailabilityAsync()?.join()? {
        State::NotConfiguredForUser | State::DeviceNotPresent | State::DisabledByPolicy => {
            return Ok(true);
        }
        State::Available => (),
        _ => return Ok(false),
    }
    let api = windows::core::factory::<Verifier, IUserConsentVerifierInterop>()?;
    let op: IAsyncOperation<Outcome> = unsafe {
        api.RequestVerificationForWindowAsync(
            windows::Win32::Foundation::HWND(hwnd),
            &windows::core::HSTRING::from("Rustotube · Подтвердите доступ к сохранённым паролям"),
        )?
    };
    // Keep the owning STA responsive while Windows displays the modal Hello dialog.
    let start = std::time::Instant::now();
    while op.Status()? == AsyncStatus::Started {
        if start.elapsed().as_secs() > 90 {
            let _ = op.Cancel();
            return Ok(false);
        }
        unsafe {
            let mut msg = MSG::default();
            MsgWaitForMultipleObjects(0, null(), 0, 40, QS_ALLINPUT);
            for _ in 0..32 {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam as i32);
                    let _ = op.Cancel();
                    return Ok(false);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(op.GetResults()? == Outcome::Verified)
}
fn persist(items: &[Login]) -> io::Result<()> {
    if items.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    store::save(FILE, &items, LIMIT)
}
impl Browser {
    pub(super) fn passwords(&mut self) {
        if self.incognito() {
            return;
        }
        if self.manage_logins().is_err() {
            self.alert("Не удалось прочитать или записать данные. Хранилище ограничено 2000 записями и 2 МиБ.");
        }
        if self.loading {
            self.ready()
        }
        self.photo_ready();
        self.redraw();
    }
    fn allow_reveal(&self) -> bool {
        if matches!(verify_owner(self.hwnd), Ok(true)) {
            return true;
        }
        self.alert("Windows не подтвердила доступ. Пароли не показаны и не экспортированы.");
        false
    }
    fn manage_logins(&self) -> io::Result<()> {
        let mut items: Vec<Login> = store::load(FILE, LIMIT)?;
        let mut menu = dialog::Dialog {
            dark: self.dark(),
            rows: vec![],
            selected: 0,
            fields: vec![],
        };
        loop {
            menu.rows.zeroize();
            menu.rows = items
                .iter()
                .map(|l| format!("{}   ·   {}", l.url, l.username))
                .collect();
            menu.selected = menu.selected.min(items.len().saturating_sub(1));
            let id = menu.run(self.hwnd, 103);
            let selected = menu.selected;
            match id {
                220 => {
                    let origin = self
                        .challenge
                        .as_ref()
                        .map(|v| v.origin())
                        .or_else(|| {
                            net::web(self.url(), None)
                                .ok()
                                .map(|u| u.origin().ascii_serialization())
                        })
                        .unwrap_or_default();
                    let mut d = dialog::Dialog {
                        dark: self.dark(),
                        fields: vec![origin, String::new(), String::new()],
                        rows: vec![],
                        selected: 0,
                    };
                    if d.run(self.hwnd, 102) != IDOK {
                        continue;
                    }
                    let Some(next) = login(&d.fields[0], &d.fields[1], &d.fields[2]) else {
                        self.alert("Введите адрес сайта HTTPS и пароль.");
                        continue;
                    };
                    if let Some(i) = items
                        .iter()
                        .position(|l| l.url == next.url && l.username == next.username)
                    {
                        if !confirm(self.hwnd, "Заменить сохранённый пароль?")
                        {
                            continue;
                        }
                        items[i] = next;
                        menu.selected = i;
                    } else {
                        menu.selected = items.len();
                        items.push(next)
                    }
                    persist(&items)?;
                }
                221 if selected < items.len() => {
                    if confirm(
                        self.hwnd,
                        "Показать пароль на экране? Убедитесь, что его никто не увидит.",
                    ) && self.allow_reveal()
                    {
                        let value = Zeroizing::new(wide(&items[selected].password));
                        unsafe {
                            MessageBoxW(self.hwnd, value.as_ptr(), w!("Rustotube · Пароль"), MB_OK);
                        }
                    }
                }
                222 if selected < items.len() => {
                    if confirm(self.hwnd, "Удалить запись без возможности восстановления?")
                    {
                        items.remove(selected);
                        persist(&items)?;
                    }
                }
                223 => {
                    let Some(file) = pick(self.hwnd, false) else {
                        continue;
                    };
                    let data = store::bounded(File::open(file)?, LIMIT)?;
                    let Some((import, skipped)) = parse(&data) else {
                        self.alert("Нужен CSV UTF-8 с колонками url, username, password. Только HTTPS. Импорт отменён.");
                        continue;
                    };
                    let mut added = 0;
                    let valid = import.len();
                    for v in import {
                        if !items
                            .iter()
                            .any(|l| l.username == v.username && l.url == v.url)
                        {
                            items.push(v);
                            added += 1
                        }
                    }
                    persist(&items)?;
                    self.alert(&format!(
                        "Добавлено: {added}. Дубликатов: {}. Неподдерживаемых записей: {skipped}. Существующие пароли не заменены.",valid-added
                    ));
                }
                224 if !items.is_empty() => {
                    if !confirm(
                        self.hwnd,
                        "Экспортировать пароли в незашифрованный CSV? Любой с доступом к файлу сможет их прочитать. Не открывайте его в таблицах. Удалите после переноса.",
                    ) {
                        continue;
                    }
                    if !self.allow_reveal() {
                        continue;
                    }
                    let Some(path) = pick(self.hwnd, true) else {
                        continue;
                    };
                    if !path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("csv"))
                    {
                        self.alert("Укажите расширение .csv");
                        continue;
                    }
                    let mut file = tempfile::NamedTempFile::new_in(
                        path.parent().ok_or(io::ErrorKind::InvalidInput)?,
                    )?;
                    export(&mut file, &items)?;
                    file.persist(path)?;
                }
                _ => return Ok(()),
            }
        }
    }
}
#[test]
fn csv_browser_roundtrip() {
    let mut data = vec![];
    let test = login("example.org/path?tmp=123", "Иван, тест", "a\"b,\nx").unwrap();
    export(&mut data, &[test]).unwrap();
    let (result, skipped) = parse(&data).unwrap();
    assert_eq!(skipped, 0);
    assert_eq!(result[0].url, "https://example.org");
    assert_eq!(result[0].username, "Иван, тест");
    assert_eq!(result[0].password, "a\"b,\nx");
    assert_eq!(
        parse(b"url,username,password\nhttps://one.test,admin,strong\nhttp://two.test,admin,old")
            .unwrap()
            .1,
        1
    );
    assert!(parse(b"url,username,password\nhttp://site.test,a,b").is_none());
    assert!(
        parse(b"\xef\xbb\xbf\"url\",\"username\",\"password\",\"guid\"\r\nhttps://site.test,a,b,c")
            .is_some()
    );
}
#[test]
fn distinct_accounts_csv_and_windows_protection() {
    let items = vec![
        login(
            "accounts.google.com",
            "first@example.test",
            "some,\"test\"🚲",
        )
        .unwrap(),
        login(
            "accounts.google.com",
            "second@example.test",
            "例\nкириллица",
        )
        .unwrap(),
    ];
    let raw = Zeroizing::new(serde_json::to_vec(&items).unwrap());
    let sealed = store::crypt(&raw, FILE, true).unwrap();
    assert_ne!(*sealed, *store::crypt(&raw, FILE, true).unwrap());
    assert!(!sealed.windows(5).any(|s| s == b"first"));
    assert!(store::crypt(&sealed, "queries.dpapi", false).is_err());
    let decoded: Vec<Login> =
        serde_json::from_slice(&store::crypt(&sealed, FILE, false).unwrap()).unwrap();
    let mut csv = Zeroizing::new(vec![]);
    export(&mut *csv, &decoded).unwrap();
    let (got, n) = parse(&csv).unwrap();
    assert_eq!((got.len(), n), (2, 0));
    for (a, b) in got.iter().zip(&items) {
        assert!(a.url == b.url && a.username == b.username && a.password == b.password);
    }
}
