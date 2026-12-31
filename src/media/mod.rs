pub mod captions;
pub mod discover;
mod stream;
pub mod worker;
mod youtube;
pub const RATES: [u32; 8] = [25, 50, 75, 100, 125, 150, 175, 200];
pub fn fits(w: u64, h: u64) -> bool {
    w.min(h) > 0 && w.max(h) <= 4096 && w.min(h) <= 2160
}
#[derive(Default, Clone, Copy)]
pub struct Resume {
    pub compat: bool,
    pub quality: u32,
    pub pos: u64,
    pub rate: u32,
    pub paused: bool,
    pub muted: bool,
}
#[derive(Clone, Default)]
pub struct Tracks {
    pub sizes: Vec<u32>,
    pub languages: Vec<String>,
}
impl Tracks {
    fn parse(s: &str) -> Self {
        let (a, b) = s.trim_end().split_once('|').unwrap_or_default();
        Self {
            sizes: a
                .split(',')
                .filter_map(|s| s.parse().ok())
                .filter(|h| (1..=2160).contains(h))
                .take(16)
                .collect(),
            languages: b
                .split(',')
                .filter(|s| captions::language(s))
                .take(32)
                .map(String::from)
                .collect(),
        }
    }
}
#[derive(Default)]
struct Events {
    state: Status,
    error: Option<String>,
    tracks: Option<Tracks>,
    cue: Option<String>,
}

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::io::AsRawHandle,
    process::Child,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::*, System::Threading::GetCurrentProcess};

use crate::isolation::{Job, MIB, cap_browser, working_set};
pub fn local_mime(url: &str) -> Option<&'static str> {
    if !url.starts_with("file:///") {
        return None;
    }
    Some(
        match url.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mov" => "video/quicktime",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            _ => return None,
        },
    )
}
pub fn local_path(path: &std::path::Path) -> Option<String> {
    // Not part of the address parser. Only the native file picker / launch argument calls this.
    if !path.is_absolute() {
        return None;
    }
    let url = url::Url::from_file_path(path).ok()?.to_string();
    local_mime(&url)?;
    (url.len() <= crate::net::MAX_URL).then_some(url)
}

#[derive(Default, Copy, Clone, Debug)]
pub struct Status {
    pub picture: bool,
    pub width: u32,
    pub height: u32,
    pub rate: u32,
    pub limited: bool,
    pub ready: bool,
    pub playing: bool,
    pub muted: bool,
    pub pos: u64,
    pub duration: u64,
}
impl Status {
    fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split_whitespace();
        if parts.next()? != "state" {
            return None;
        }
        let mut status = Self {
            ready: true,
            playing: parts.next()? == "2",
            pos: parts.next()?.parse::<u64>().ok()?.min(1 << 40),
            duration: parts.next()?.parse::<u64>().ok()?.min(1 << 40),
            muted: parts.next()? == "1",
            ..Self::default()
        };
        match parts.next()? {
            "video" => status.picture = true,
            "limited" => status.limited = true,
            "audio" => {}
            _ => return None,
        }
        status.width = parts
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or_default();
        status.height = parts
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or_default();
        status.rate = parts.next().and_then(|s| s.parse().ok()).unwrap_or(100);
        Some(status)
    }
}
fn volume_file() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Rustotube")
            .join("volume.txt"),
    )
}
fn load_volume() -> u8 {
    volume_file()
        .filter(|p| p.metadata().is_ok_and(|m| m.len() <= 8))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<u8>().ok())
        .filter(|v| *v <= 100)
        .unwrap_or(35)
}
pub struct Player {
    pub volume: u8,
    pub adjusting: bool,
    child: Child,
    _job: Job,
    commands: mpsc::SyncSender<String>,
    shared: Arc<Mutex<Events>>,
    pub tracks: Tracks,
    pub wanted: u32,
    pub youtube: bool,
    pub settings: bool,
    pub local: Option<captions::Timeline>,
    pub language: Option<String>,
    pub cue: String,
    pub cc: bool,
    pub fallback: Option<Resume>,
    pub note: String,
    pub status: Status,

    pub video: bool,
    pub tab: usize,
    pub url: String,
    started: Instant,
    pub compat: bool,
    pub scrub: Option<u64>,
    pub resume_pos: u64,
    progress: Instant,
    retried_seek: bool,
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Player {
    pub fn start(
        hwnd: HWND,
        tab: usize,
        url: &str,
        mime: &str,
        resume: Resume,
    ) -> io::Result<Self> {
        if hwnd.is_null() {
            return Err(io::Error::other("Нет окна для видео"));
        }
        cap_browser()?;
        let (job, mut child) = Job::spawn("--media-worker", 244, 316)?;
        let mut tx = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let shared = Arc::new(Mutex::new(Events::default()));
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("media-status".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut msg = String::new();
                loop {
                    msg.clear();
                    if !matches!(reader.by_ref().take(1024).read_line(&mut msg), Ok(1..))
                        || !msg.ends_with('\n')
                    {
                        break;
                    }
                    let mut events = worker.lock().unwrap();
                    if let Some(data) = msg.strip_prefix("tracks ") {
                        events.tracks = Some(Tracks::parse(data));
                    } else if let Some(data) = msg.strip_prefix("cue ") {
                        events.cue = Some(data.trim_end().to_owned());
                    } else if let Some(status) = Status::parse(&msg) {
                        events.state = status;
                    } else {
                        events.error = Some(msg.trim().trim_start_matches("error ").to_owned());
                        break;
                    }
                }
            })?;
        let (commands, queue) = mpsc::sync_channel::<String>(12);
        let volume = load_volume();
        let header = format!(
            "{} {mime}:{}:{}:{}:{}:{}:{}:{volume} {url}",
            hwnd as usize,
            resume.quality,
            resume.pos,
            resume.rate,
            resume.paused as u8,
            resume.muted as u8,
            resume.compat as u8
        );
        thread::Builder::new()
            .name("media-controls".into())
            .spawn(move || {
                if writeln!(tx, "{header}").is_err() {
                    return;
                }
                for cmd in queue {
                    if writeln!(tx, "{cmd}").is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            child,
            volume,
            adjusting: false,
            youtube: mime == "video/youtube",
            wanted: resume.quality,
            tracks: Tracks::default(),
            settings: false,
            local: None,
            language: None,
            cue: String::new(),
            cc: false,
            fallback: None,
            note: String::new(),
            _job: job,
            commands,
            shared,
            status: Status::default(),

            video: mime.starts_with("video/"),
            tab,
            url: url.to_owned(),
            started: Instant::now(),
            compat: resume.compat,
            scrub: None,
            resume_pos: resume.pos,
            progress: Instant::now(),
            retried_seek: false,
        })
    }
    pub fn save_volume(&self) {
        if let Some(path) = volume_file()
            && std::fs::create_dir_all(path.parent().unwrap()).is_ok()
        {
            let _ = std::fs::write(path, self.volume.to_string());
        }
    }
    pub fn send(&self, cmd: &str) {
        let _ = self.commands.try_send(cmd.into());
    }
    pub fn poll(&mut self) -> Result<(), String> {
        {
            let mut data = self.shared.lock().unwrap();
            if let Some(e) = data.error.take() {
                return Err(e);
            }
            if data.state.pos != self.status.pos || !data.state.playing || self.scrub.is_some() {
                self.progress = Instant::now();
                self.retried_seek = false;
            }
            self.status = data.state;
            if let Some(tracks) = data.tracks.take() {
                self.tracks = tracks;
            }
            if let Some(cue) = data.cue.take() {
                self.cue = cue;
            }
        }
        if self.youtube
            && self.status.playing
            && self.status.duration > self.status.pos + 1500
            && self.scrub.is_none()
        {
            if self.progress.elapsed() > Duration::from_secs(14) {
                return Err("Поток остановился".into());
            }
            if !self.retried_seek && self.progress.elapsed() > Duration::from_secs(5) {
                self.send(&format!("seek {}", self.status.pos));
                self.retried_seek = true;
            }
        }
        if self.status.playing
            && self
                .fallback
                .is_some_and(|r| self.status.pos > r.pos.saturating_add(250))
        {
            self.fallback = None;
        }
        if self.status.ready {
            self.video = self.status.picture;
        }
        if self.child.try_wait().ok().flatten().is_some() {
            return Err(
                "Плеер остановлен. Проверьте формат файла или выберите меньшее разрешение.".into(),
            );
        }
        if (!self.status.ready
            || self
                .fallback
                .is_some_and(|r| !r.paused && self.status.pos <= r.pos))
            && self.started.elapsed() > Duration::from_secs(22)
        {
            return Err("Плеер не смог открыть этот поток.".into());
        }
        let total = working_set(unsafe { GetCurrentProcess() })
            .and_then(|n| working_set(self.child.as_raw_handle()).map(|m| m + n))
            .map_err(|_| "Не удалось проверить память плеера.")?;
        let total = total + crate::script::script_bytes();
        if total >= 350 * MIB {
            return Err("Воспроизведение остановлено: рабочий набор достиг 350 МиБ.".into());
        }

        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolution_and_track_limits() {
        assert!(fits(3840, 2160) && fits(2160, 4096));
        assert!(!fits(0, 0) && !fits(4096, 2161) && !fits(7680, 4320));
        let tracks = Tracks::parse("720,2160,4320|ru,en,bad word");
        assert_eq!(tracks.sizes, [720, 2160]);
        assert_eq!(tracks.languages, ["ru", "en"]);
    }
    #[test]
    fn playback_bounds() {
        let state = Status::parse("state 2 123 12300 1 limited").unwrap();
        assert!(state.ready && state.limited && state.playing && state.muted && !state.picture);
        assert_eq!(state.pos, 123);
        assert!(Status::parse("state 2 -1 0 0 video").is_none());
        assert!(Status::parse("state 2 0 0 0 other").is_none());
    }
    #[test]
    fn no_implicit_file_links() {
        assert_eq!(local_mime("file:///C:/test.MP4"), Some("video/mp4"));
        assert!(local_mime("file://server/foo.mp4").is_none());
        assert!(local_mime("file:///C:/test.exe").is_none());
        assert!(crate::net::resolve("https://page.test/", "file:///C:/test.MP4").is_none());
    }
}
