//! Plain UTF-8 cues only. No markup execution, external resources or persistent cache.
use std::io::Read;
pub const MAX: usize = 1024 * 1024;
pub fn language(s: &str) -> bool {
    (2..=15).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
struct Cue {
    start: u64,
    end: u64,
    text: String,
}
#[derive(Default)]
pub struct Timeline(Vec<Cue>);
fn timestamp(s: &str) -> Option<u64> {
    let (time, ms) = s.split_once(['.', ','])?;
    if ms.len() != 3 {
        return None;
    }
    let mut t = time.rsplit(':');
    let sec = t.next()?.parse::<u64>().ok()?;
    let min = t.next()?.parse::<u64>().ok()?;
    let hours = t.next().unwrap_or("0").parse::<u64>().ok()?;
    if hours >= 1000 || min >= 60 || sec >= 60 || t.next().is_some() {
        return None;
    }
    Some((hours * 3600 + min * 60 + sec) * 1000 + ms.parse::<u64>().ok()?)
}
impl Timeline {
    pub fn file(path: &str) -> Option<Self> {
        if !matches!(
            path.rsplit_once('.')?.1.to_ascii_lowercase().as_str(),
            "srt" | "vtt"
        ) {
            return None;
        }
        let mut data = String::new();
        let f = std::fs::File::open(path).ok()?;
        if !f.metadata().ok()?.is_file() {
            return None;
        }
        f.take(MAX as u64 + 1).read_to_string(&mut data).ok()?;
        Self::parse(&data)
    }
    pub fn parse(data: &str) -> Option<Self> {
        if data.len() > MAX {
            return None;
        }
        let mut cues = Vec::new();
        let mut lines = data.trim_start_matches('\u{feff}').lines();
        while let Some(line) = lines.next() {
            let Some((a, b)) = line.split_once("-->") else {
                continue;
            };
            let (Some(start), Some(end)) = (
                timestamp(a.trim()),
                b.split_whitespace().next().and_then(timestamp),
            ) else {
                continue;
            };
            if end <= start {
                continue;
            }
            let mut text = String::new();
            let mut tag = false;
            for line in lines.by_ref().take_while(|l| !l.trim().is_empty()) {
                if !text.is_empty() {
                    text.push(' ')
                }
                for c in line.chars() {
                    if text.len() >= 640 {
                        break;
                    }
                    match c {
                        '\u{200b}' | '\u{feff}' | '\u{202a}'..='\u{202e}' => {}
                        '<' => tag = true,
                        '>' => tag = false,
                        _ if !tag && !c.is_control() => text.push(c),
                        _ => {}
                    }
                }
                if text.len() >= 640 {
                    break;
                }
            }
            let text = crate::engine::html::decode(&text)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let text: String = text.chars().filter(|c| !c.is_control()).collect();
            if !text.is_empty() {
                cues.push(Cue { start, end, text })
            }
            if cues.len() >= 12000 {
                break;
            }
        }
        cues.sort_unstable_by_key(|c| c.start);
        (!cues.is_empty()).then_some(Self(cues))
    }
    pub fn at(&self, ms: u64) -> &str {
        let n = self.0.partition_point(|c| c.start <= ms);
        self.0[..n]
            .iter()
            .rev()
            .take(4)
            .find(|c| ms < c.end)
            .map_or("", |c| c.text.as_str())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeks_and_cleans() {
        let t=Timeline::parse("\u{feff}WEBVTT\r\n\r\n00:01.123 --> 00:03.200 align:center\r\n<i>Привет</i> &amp; <b>hello</b>\r\n\r\n2\n00:01:00,000 --> 00:01:02,000\nещё\nстрока").unwrap();
        assert_eq!(t.at(60001), "ещё строка");
        assert_eq!(t.at(3200), "");
        assert_eq!(t.at(1123), "Привет & hello");
        assert_eq!(t.at(100), "");
    }
    #[test]
    fn limits() {
        assert!(Timeline::parse("00:00.999 --> 00:00.100\nbad").is_none());
        assert!(!language("en\nerror"));
        assert!(timestamp("18446744073709551615:05:06.111").is_none());
    }
}
