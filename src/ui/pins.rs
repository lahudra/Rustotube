use super::*;
const MAX: usize = 5;
const FILE: &str = "pins.json";
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Pin {
    pub title: String,
    pub url: String,
}
fn parse(title: &str, raw: &str) -> Option<Pin> {
    let mut query = false;
    let address = net::destination(raw, net::Provider::Lite, &mut query).ok()?;
    if query {
        return None;
    }
    let url = net::web(&address, None).ok()?;
    let host = url.host_str()?.trim_start_matches("www.");
    let title = match title.trim() {
        "" if host == "youtube.com" => "YouTube",
        "" => host,
        t => t,
    };
    Some(Pin {
        title: title.chars().filter(|c| !c.is_control()).take(60).collect(),
        url: url.into(),
    })
}
fn decode(bytes: &[u8]) -> Vec<Pin> {
    // Also read the original 0.14 array of URL strings.
    let Ok(entries) = serde_json::from_slice::<Vec<serde_json::Value>>(bytes) else {
        return vec![];
    };
    entries
        .into_iter()
        .filter_map(|v| {
            parse(
                v["title"].as_str().unwrap_or_default(),
                v.as_str().or_else(|| v["url"].as_str())?,
            )
        })
        .take(MAX)
        .collect()
}
pub(super) fn load() -> Vec<Pin> {
    store::path(FILE)
        .and_then(std::fs::File::open)
        .and_then(|f| store::bounded(f, 65536))
        .map(|b| decode(&b))
        .unwrap_or_default()
}
impl Browser {
    fn store_pins(&mut self, pins: Vec<Pin>) {
        if serde_json::to_vec(&pins).is_ok_and(|data| store::write(FILE, &data).is_ok()) {
            self.pins = pins;
            self.redraw()
        } else {
            self.alert("Не удалось сохранить ярлыки.")
        }
    }
    pub(super) fn pin_current(&mut self) {
        if self.incognito() {
            return;
        }
        if self.pins.len() >= MAX {
            self.alert("Уже пять ярлыков. Нажмите правой кнопкой на ярлык, чтобы его убрать.");
            return;
        }
        let addr = if self.home() {
            read_text(self.search)
        } else {
            self.url().to_string()
        };
        let title = if self.home() {
            String::new()
        } else {
            self.titles[self.active].chars().take(60).collect()
        };
        let mut d = dialog::Dialog {
            dark: self.dark(),
            fields: vec![title, addr],
            rows: vec![],
            selected: 0,
        };
        while d.run(self.hwnd, 101) == IDOK {
            let Some(pin) = parse(&d.fields[0], &d.fields[1]) else {
                self.alert("Укажите адрес HTTP или HTTPS, например example.org.");
                continue;
            };
            if self.pins.iter().any(|v| v.url == pin.url) {
                self.alert("Этот сайт уже закреплён.");
                continue;
            }
            let mut pins = self.pins.clone();
            pins.push(pin);
            self.store_pins(pins);
            break;
        }
        if self.loading {
            self.ready()
        }
        self.photo_ready();
        self.redraw();
    }
    pub(super) fn unpin(&mut self, i: usize) {
        if !self.incognito()
            && let Some(pin) = self.pins.get(i)
            && unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide(&format!("Убрать ярлык «{}»?", pin.title)).as_ptr(),
                    w!("Rustotube"),
                    MB_YESNO | MB_ICONQUESTION,
                )
            } == IDYES
        {
            let mut pins = self.pins.clone();
            pins.remove(i);
            self.store_pins(pins)
        }
    }
    pub(super) fn pin_click(&mut self, i: usize) {
        if let Some(pin) = self.pins.get(i) {
            self.navigate(&pin.url.clone());
        } else {
            self.pin_current()
        }
    }
}
#[test]
fn legacy_and_named_pins() {
    let list=decode(br#"["https://www.youtube.com/",{"title":"Example","url":"example.org"},"javascript:alert(1)","a query"]"#);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].title, "YouTube");
    assert_eq!(list[1].title, "Example");
    assert_eq!(list[1].url, "https://example.org/");
}
