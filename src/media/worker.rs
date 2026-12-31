//! Runs only in the disposable decoder process. Pipes carry commands and counters, not frames.
use crate::wide;
use std::{
    io::{self, BufRead, Read, Write},
    sync::mpsc,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::HWND,
        Media::MediaFoundation::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
    core::{Interface, PCWSTR},
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn send(line: &str) {
    let mut pipe = io::stdout().lock();
    let _ = writeln!(pipe, "{line}");
    let _ = pipe.flush();
}
pub fn run() {
    let input = io::stdin();
    let mut header = String::new();
    if input.lock().take(16384).read_line(&mut header).is_err() {
        return;
    }
    let mut parts = header.trim_end().splitn(3, ' ');
    let Some(window) = parts.next().and_then(|v| v.parse::<usize>().ok()) else {
        return;
    };
    let (Some(mime), Some(url)) = (parts.next(), parts.next()) else {
        return;
    };
    if let Err(e) = play(window, mime, url) {
        send(&format!("error {}", e.replace(['\r', '\n'], " ")))
    }
}
fn play(window: usize, mime: &str, url: &str) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
    }
    let result = (|| {
        let mut opts = mime.split(':');
        let mime = opts.next().unwrap_or_default();
        let resume = super::Resume {
            quality: opts.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            pos: opts.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            rate: opts.next().and_then(|s| s.parse().ok()).unwrap_or(100),
            paused: opts.next() == Some("1"),
            muted: opts.next() == Some("1"),
            compat: opts.next() == Some("1"),
        };
        let volume = opts
            .next()
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(35)
            .min(100);
        let (mime, input, audio, cc) = if mime == "video/youtube" {
            let t = super::youtube::open(url, resume.quality, resume.compat)?;
            send(&format!(
                "tracks {}|{}",
                t.choices
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
                t.captions
                    .iter()
                    .map(|c| c.0.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            (t.mime, t.video, t.audio, t.captions)
        } else {
            (mime, super::stream::open(url, mime)?, None, Vec::new())
        };
        unsafe { session(window, mime, input, audio, resume, cc, volume) }
            .map_err(|e| format!("Ошибка плеера 0x{:08X}", e.code().0))
    })();
    unsafe { CoUninitialize() };
    result
}
unsafe fn session(
    window: usize,
    mime: &str,
    input: IStream,
    audio: Option<IStream>,
    resume: super::Resume,
    cc: Vec<(String, url::Url)>,
    volume: u8,
) -> windows_core::Result<()> {
    unsafe {
        let mut player = None;
        MFPCreateMediaPlayer(
            PCWSTR::null(),
            false,
            MFP_OPTION_NONE,
            None,
            Some(HWND(window as _)),
            Some(&mut player),
        )?;
        let p = player.unwrap();
        let resolve = |input: &IStream, mime: &str| -> windows_core::Result<IMFMediaSource> {
            let bytes = MFCreateMFByteStreamOnStream(input)?;
            let attrs: IMFAttributes = bytes.cast()?;
            attrs.SetString(&MF_BYTESTREAM_CONTENT_TYPE, PCWSTR(wide(mime).as_ptr()))?;
            // Check native dimensions before allocating decoder surfaces.
            let resolver = MFCreateSourceResolver()?;
            let mut object = None;
            resolver.CreateObjectFromByteStream(
                &bytes,
                PCWSTR::null(),
                MF_RESOLUTION_MEDIASOURCE.0 as u32,
                None,
                &mut MF_OBJECT_TYPE::default(),
                &mut object,
            )?;
            object.ok_or(MF_E_UNSUPPORTED_FORMAT)?.cast()
        };
        let video_source = resolve(&input, mime)?;
        // One presentation clock, one seek operation, no re-encoding or temporary file.
        let source = if let Some(a) = audio.as_ref() {
            let tracks = MFCreateCollection()?;
            tracks.AddElement(&video_source)?;
            tracks.AddElement(&resolve(a, "audio/mp4")?)?;
            MFCreateAggregateSource(&tracks)?
        } else {
            video_source
        };
        let descriptor = source.CreatePresentationDescriptor()?;
        let mut item = None;
        p.CreateMediaItemFromObject(&source, true, 0, Some(&mut item))?;
        let item = item.ok_or(MF_E_UNSUPPORTED_FORMAT)?;
        if item.IsProtected()?.as_bool() {
            return Err(MF_E_UNSUPPORTED_FORMAT.into());
        }
        let n = item.GetNumberOfStreams()?;
        if n > 32 {
            return Err(MF_E_UNSUPPORTED_FORMAT.into());
        }
        let (mut audio, mut video, mut large) = (false, false, false);
        let mut dims = (0, 0);
        for i in 0..n {
            let mut desc = None;
            descriptor.GetStreamDescriptorByIndex(
                i,
                &mut windows_core::BOOL::default(),
                &mut desc,
            )?;
            let handler = desc.ok_or(MF_E_UNSUPPORTED_FORMAT)?.GetMediaTypeHandler()?;
            let ty = handler.GetMajorType()?;
            let selected = if ty == MFMediaType_Audio && !audio {
                audio = true;
                true
            } else if ty == MFMediaType_Video && !video {
                let format = handler
                    .GetCurrentMediaType()
                    .or_else(|_| handler.GetMediaTypeByIndex(0))?;
                let size = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let (width, height) = (size >> 32, size & 0xffff_ffff);
                if super::fits(width, height) {
                    dims = (width, height);
                    video = true;
                    true
                } else {
                    large = true;
                    false
                }
            } else {
                false
            };
            if item.GetStreamSelection(i)?.as_bool() != selected {
                item.SetStreamSelection(i, selected)?;
            }
        }
        if !audio && !video {
            return Err(MF_E_UNSUPPORTED_FORMAT.into());
        }
        let kind = if video {
            "video"
        } else if large {
            "limited"
        } else {
            "audio"
        };
        p.SetMediaItem(&item)?;
        let (tx, rx) = mpsc::sync_channel(8);
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let id = &MFP_POSITIONTYPE_100NS;
        let mut started = false;
        let mut pending = Some(resume);
        let separate_audio = audio && video;
        let mut audio_repair = None;
        let mut captions = Subtitles::default();
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let state = p.GetState()?;
            if state == MFP_MEDIAPLAYER_STATE_EMPTY && started {
                return Err(MF_E_INVALIDREQUEST.into());
            }
            if state != MFP_MEDIAPLAYER_STATE_EMPTY && !started {
                let _ = p.SetVolume(volume as f32 / 100.);
                if resume.muted {
                    let _ = p.SetMute(true);
                }
                if resume.pos > 0 {
                    let _ = p.SetPosition(
                        id,
                        &PROPVARIANT::from((resume.pos.min(1 << 40) as i64) * 10000),
                    );
                }
                p.Play()?;
                started = true;
            }
            if state == MFP_MEDIAPLAYER_STATE_PLAYING
                && let Some(r) = pending.take()
            {
                if super::RATES.contains(&r.rate) && r.rate != 100 {
                    let _ = p.SetRate(r.rate as f32 / 100.0);
                }
                if r.paused {
                    let _ = p.Pause();
                }
            }
            if started {
                let ms = |v: windows_core::Result<PROPVARIANT>| {
                    v.ok()
                        .and_then(|v| u64::try_from(&v).ok())
                        .unwrap_or_default()
                        / 10000
                };
                let pos = ms(p.GetPosition(id));
                let duration = ms(p.GetDuration(id));
                // Recover a failed audio range even when video is still advancing.
                if separate_audio
                    && state == MFP_MEDIAPLAYER_STATE_PLAYING
                    && super::stream::audio_failed()
                {
                    if audio_repair.is_some_and(|last: std::time::Instant| {
                        last.elapsed() < Duration::from_secs(30)
                    }) {
                        return Err(MF_E_NET_READ.into());
                    }
                    audio_repair = Some(std::time::Instant::now());
                    let at = p.GetPosition(id)?;
                    p.SetPosition(id, &at)?;
                }
                let muted = p.GetMute().is_ok_and(|m| m.as_bool());
                captions.update(pos);
                let rate = (p.GetRate().unwrap_or(1.) * 100.).round() as u32;
                send(&format!(
                    "state {} {pos} {duration} {} {kind} {} {} {rate}",
                    state.0, muted as u8, dims.0, dims.1
                ));
            }
            match rx.recv_timeout(Duration::from_millis(if started && pending.is_none() {
                160
            } else {
                25
            })) {
                Ok(cmd) => match cmd.as_str() {
                    "quit" => break,
                    "update" => {
                        let _ = p.UpdateVideo();
                    }
                    "toggle" => {
                        if state == MFP_MEDIAPLAYER_STATE_PLAYING {
                            let _ = p.Pause();
                        } else {
                            let _ = p.Play();
                        }
                    }
                    "mute" => {
                        if let Ok(m) = p.GetMute() {
                            let _ = p.SetMute(!m.as_bool());
                        }
                    }
                    _ => {
                        if let Some(level) = cmd
                            .strip_prefix("volume ")
                            .and_then(|s| s.parse::<u8>().ok())
                            .filter(|v| *v <= 100)
                        {
                            let _ = p.SetVolume(level as f32 / 100.);
                            if level > 0 && p.GetMute().is_ok_and(|m| m.as_bool()) {
                                let _ = p.SetMute(false);
                            }
                        }
                        if let Some(lang) = cmd.strip_prefix("cc ") {
                            captions.select(&cc, lang);
                        }
                        if let Some(rate) = cmd
                            .strip_prefix("rate ")
                            .and_then(|s| s.parse::<u32>().ok())
                            .filter(|v| super::RATES.contains(v))
                        {
                            let _ = p.SetRate(rate as f32 / 100.);
                        }
                        if let Some(ms) = cmd
                            .strip_prefix("seek ")
                            .and_then(|s| s.parse::<u64>().ok())
                        {
                            let v = PROPVARIANT::from((ms as i64).saturating_mul(10000));
                            let _ = p.SetPosition(id, &v);
                        }
                    }
                },
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => {}
            }
        }
        let _ = p.Shutdown();
        let _ = source.Shutdown();
        Ok(())
    }
}

// A single pending transfer; never block the playback clock on subtitle I/O.
#[derive(Default)]
struct Subtitles {
    timeline: super::captions::Timeline,
    pending: Option<mpsc::Receiver<Option<super::captions::Timeline>>>,
    next: Option<url::Url>,
    last: String,
    discarded: bool,
}
impl Subtitles {
    fn select(&mut self, cc: &[(String, url::Url)], lang: &str) {
        self.discarded = self.pending.is_some();
        self.next = cc.iter().find(|t| t.0 == lang).map(|t| t.1.clone());
        self.timeline = Default::default();
        self.last.clear();
        send(if self.next.is_some() {
            "cue Загрузка субтитров…"
        } else {
            "cue "
        });
    }
    fn update(&mut self, pos: u64) {
        if let Some(r) = &self.pending {
            let timeline = match r.try_recv() {
                Ok(t) => t,
                Err(mpsc::TryRecvError::Empty) => return,
                _ => None,
            };
            self.pending = None;
            if !std::mem::take(&mut self.discarded) {
                if let Some(t) = timeline {
                    self.timeline = t;
                    self.last.push(' ');
                } else {
                    send(
                        "cue Сервер не вернул субтитры. Выберите другой язык или откройте файл SRT / VTT.",
                    );
                    return;
                }
            }
        }
        if let Some(url) = self.next.take() {
            let (tx, rx) = mpsc::sync_channel(1);
            self.pending = Some(rx);
            let _ = std::thread::Builder::new().spawn(move || {
                let _ = tx.send(
                    crate::net::caption(url).and_then(|s| super::captions::Timeline::parse(&s)),
                );
            });
            return;
        }
        let text = self.timeline.at(pos);
        if self.last != text {
            send(&format!("cue {text}"));
            self.last = text.to_owned();
        }
    }
}
