//! Resolve public tracks only in the bounded decoder. Never expose CDN URLs to the UI.
use crate::{engine::youtube::valid, net};
use serde_json::Value;
use windows::Win32::System::Com::IStream;

#[derive(Debug, PartialEq)]
struct Video<'a> {
    url: &'a str,
    mime: &'static str,
    height: u32,
    preference: u8,
    bitrate: u64,
}
fn track<'a>(f: &'a Value, mime: &str, codec: &str) -> Option<&'a str> {
    let ty = f["mimeType"].as_str()?;
    if !ty.starts_with(mime)
        || !ty.contains(codec)
        || ["signatureCipher", "cipher", "drmFamilies", "drmTrackType"]
            .iter()
            .any(|&k| !f[k].is_null())
    {
        return None;
    }
    let raw = f["url"].as_str()?;
    net::video_cdn(&net::web(raw, None).ok()?).then_some(raw)
}
fn video(f: &Value) -> Option<Video<'_>> {
    let (w, h) = (f["width"].as_u64()?, f["height"].as_u64()?);
    if !super::fits(w, h) || f["fps"].as_u64().unwrap_or(30) > 60 {
        return None;
    }
    for (mime, codec, preference) in [
        ("video/mp4;", "avc1", 4),
        ("video/mp4;", "av01", 3),
        ("video/mp4;", "hvc1", 2),
        ("video/webm;", "vp09.00", 1),
    ] {
        if let Some(url) = track(f, mime, codec) {
            return Some(Video {
                url,
                mime: mime.trim_end_matches(';'),
                height: w.min(h) as u32,
                preference,
                bitrate: f["averageBitrate"]
                    .as_u64()
                    .or_else(|| f["bitrate"].as_u64())
                    .unwrap_or(0),
            });
        }
    }
    None
}
struct Selection<'a> {
    video: Video<'a>,
    audio: Option<&'a str>,
    choices: Vec<u32>,
}
fn select<'a>(o: &'a Value, id: &str, wanted: u32) -> Result<Selection<'a>, String> {
    choose(o, id, wanted, false)
}
fn choose<'a>(o: &'a Value, id: &str, wanted: u32, compat: bool) -> Result<Selection<'a>, String> {
    if o["playabilityStatus"]["status"] != "OK" || o["videoDetails"]["videoId"] != id {
        return Err("YouTube не разрешил воспроизведение без входа или проверки.".into());
    }
    let data = &o["streamingData"];
    let adaptive = || {
        data["adaptiveFormats"]
            .as_array()
            .into_iter()
            .flatten()
            .take(256)
    };
    let audio = adaptive()
        .filter_map(|f| {
            Some((
                (
                    f["audioTrack"]["audioIsDefault"] == true,
                    f["isDrc"] != true,
                    f["itag"] == 140,
                ),
                track(f, "audio/mp4;", "mp4a.40.2")?,
            ))
        })
        .max_by_key(|f| f.0)
        .map(|v| v.1);
    let mut tracks: Vec<_> = adaptive()
        .filter(|_| audio.is_some())
        .filter_map(video)
        .map(|v| (v, audio))
        .chain(
            data["formats"]
                .as_array()
                .into_iter()
                .flatten()
                .take(64)
                .filter_map(video)
                .map(|v| (v, None)),
        )
        .collect();
    tracks.sort_by_key(|(v, _)| (v.height, v.preference, v.bitrate));
    let mut choices: Vec<_> = tracks.iter().map(|t| t.0.height).collect();
    choices.dedup();
    choices.truncate(16);
    let target = if wanted != 0 {
        wanted
    } else {
        choices
            .iter()
            .copied()
            .rfind(|&h| h <= 1080)
            .or_else(|| choices.first().copied())
            .unwrap_or_default()
    };
    // Keep resolution first: a low-resolution muxed stream is not a quality upgrade.
    if compat
        && let Some((v, _)) = tracks
            .iter()
            .filter(|(v, _)| v.height <= target && v.preference == 4)
            .max_by_key(|(v, a)| (v.height, a.is_none()))
    {
        let height = v.height;
        tracks.retain(|(v, _)| v.preference == 4 && v.height == height);
    }
    let (video, audio) = tracks
        .into_iter()
        .rev()
        .find(|t| t.0.height == target || (compat && t.0.height <= target))
        .ok_or("Нет доступной дорожки этого качества. Попробуйте другое разрешение.")?;
    Ok(Selection {
        video,
        audio,
        choices,
    })
}
pub struct Input {
    pub video: IStream,
    pub audio: Option<IStream>,
    pub mime: &'static str,
    pub choices: Vec<u32>,
    pub captions: Vec<(String, url::Url)>,
}
fn captions(o: &Value, id: &str) -> Vec<(String, url::Url)> {
    let mut result = Vec::new();
    for t in o["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(96)
    {
        let Some(lang) = t["languageCode"]
            .as_str()
            .filter(|s| super::captions::language(s))
        else {
            continue;
        };
        let Some(mut url) = t["baseUrl"]
            .as_str()
            .and_then(|v| net::web(v, None).ok())
            .filter(|u| net::caption_url(u) && u.query_pairs().any(|(k, v)| k == "v" && v == id))
        else {
            continue;
        };
        if !url.query_pairs().any(|(k, _)| k == "fmt") {
            url.query_pairs_mut().append_pair("fmt", "vtt");
        }
        if !result.iter().any(|(l, _)| l == lang) {
            result.push((lang.to_owned(), url));
        }
    }
    result.sort_by_key(|(lang, _)| match lang.as_str() {
        "ru" => 0,
        "en" => 1,
        _ => 2,
    });
    result.truncate(32);
    result
}
pub fn open(url: &str, wanted: u32, compat: bool) -> Result<Input, String> {
    let u = net::web(url, None)?;
    let id = u
        .query_pairs()
        .find(|(key, _)| key == "v")
        .map(|(_, v)| v)
        .filter(|v| {
            valid(v)
                && u.origin().ascii_serialization() == "https://www.youtube.com"
                && u.path() == "/watch"
        })
        .ok_or("Неверный адрес YouTube.")?;
    let obj = net::youtube_player(&id)?;
    let Selection {
        video,
        audio,
        choices,
    } = if compat {
        choose(&obj, &id, wanted, true)?
    } else {
        select(&obj, &id, wanted)?
    };
    Ok(Input {
        video: super::stream::open(video.url, video.mime)?,
        audio: audio
            .map(|s| super::stream::open(s, "audio/mp4"))
            .transpose()?,
        mime: video.mime,
        choices,
        captions: captions(&obj, &id),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn pairs_clear_tracks_only() {
        let base = "https://r3.googlevideo.com/videoplayback";
        let mut o = json!({"videoDetails":{"videoId":"demo"},"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
            {"mimeType":"video/mp4; codecs=avc1","width":1920,"height":1080,"url":format!("{base}?v=1080")},
            {"mimeType":"video/mp4; codecs=avc1","width":1280,"height":720,"url":base},
            {"mimeType":"audio/mp4; codecs=mp4a.40.2","url":format!("{base}?lang=alt")},
            {"mimeType":"audio/mp4; codecs=mp4a.40.2","url":base,"audioTrack":{"audioIsDefault":true}}
        ]}});
        let pick = select(&o, "demo", 0).unwrap();
        assert_eq!(pick.video.height, 1080);
        assert_eq!(pick.audio, Some(base));
        assert_eq!(pick.choices, [720, 1080]);
        assert_eq!(select(&o, "demo", 1080).unwrap().video.height, 1080);
        assert!(select(&o, "demo", 2160).is_err());
        o["streamingData"]["formats"] = json!([{"mimeType":"video/mp4; codecs=avc1,mp4a.40.2","width":640,"height":360,"url":base}]);
        let safe = choose(&o, "demo", 720, true).unwrap();
        assert_eq!(safe.video.height, 720);
        assert!(safe.audio.is_some());
        let vp = json!({"width":3840,"height":2160,"fps":60,"mimeType":"video/webm; codecs=vp09.00.51.08","url":base});
        assert_eq!(video(&vp).unwrap().mime, "video/webm");
        assert!(select(&o, "wrong", 0).is_err());
        let v = &mut o["streamingData"]["adaptiveFormats"][1];
        v["signatureCipher"] = json!("disabled");
        assert!(select(&o, "demo", 720).is_err());
        o["playabilityStatus"]["status"] = json!("LOGIN_REQUIRED");
        assert!(select(&o, "demo", 720).is_err());
    }
    #[test]
    fn reject_foreign_streams() {
        for url in [
            "http://r1.googlevideo.com/videoplayback",
            "https://r1.googlevideo.com.evil.test/videoplayback",
            "https://r1.googlevideo.com:9443/videoplayback",
            "https://r1.googlevideo.com/bad",
            "https://127.0.0.1/videoplayback",
        ] {
            assert!(
                track(
                    &json!({"url":url,"mimeType":"video/mp4; codecs=avc1"}),
                    "video/mp4;",
                    "avc1"
                )
                .is_none()
            );
        }
    }
}
