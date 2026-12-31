//! Public, in-document media only. No proxy, certificate installation, extraction
//! of credentials or automatic requests to a player API. Selection is a click.
use crate::{
    engine::html::{Token, Tokens, attrs, decode},
    net,
    script::Snapshot,
};
use serde_json::Value;
use url::Url;

struct Sources<'a> {
    base: &'a Url,
    links: Vec<(String, String)>,
}
impl Sources<'_> {
    fn add(&mut self, kind: &str, raw: &str) {
        if self.links.len() >= 8 || raw.trim().is_empty() || raw.starts_with('#') {
            return;
        }
        let Ok(url) = net::web(raw.trim(), Some(self.base)) else {
            return;
        };
        if (self.base.scheme() == "https" && url.scheme() != "https")
            || url == *self.base
            || self.links.iter().any(|(_, u)| u == raw)
        {
            return;
        }
        let path = url.path().to_ascii_lowercase();
        if path.ends_with(".m3u8") || path.ends_with(".mpd") || path.contains("/embed/") {
            return;
        }
        let label = match kind {
            "video" => "Смотреть видео",
            "audio" => "Слушать аудио",
            _ => return,
        };
        self.links.push((
            format!("▶  {label}   ·   {}", url.host_str().unwrap_or_default()),
            raw.to_string(),
        ));
    }
    fn schema(&mut self, obj: &Value, depth: u8) {
        if depth > 8 || self.links.len() >= 8 {
            return;
        }
        if let Some(items) = obj.as_array() {
            for child in items {
                self.schema(child, depth + 1)
            }
        }
        if let Some(map) = obj.as_object() {
            if let (Some(t), Some(src)) = (obj["@type"].as_str(), obj["contentUrl"].as_str()) {
                match t {
                    "AudioObject" | "MusicRecording" => self.add("audio", src),
                    "VideoObject" => self.add("video", src),
                    _ => {}
                }
            }
            for child in map.values() {
                self.schema(child, depth + 1)
            }
        }
    }
    fn youtube(&mut self, obj: &Value) {
        if obj["playabilityStatus"]["status"] != "OK" {
            return;
        }
        let data = &obj["streamingData"];
        // Only an already-issued URL. Never attempt to interpret signatureCipher,
        // join split DASH tracks or present video-only tracks as a full video.
        for (key, kind, mime) in [
            ("formats", "video", "video/mp4"),
            ("adaptiveFormats", "audio", "audio/mp4"),
        ] {
            let Some(list) = data[key].as_array() else {
                continue;
            };
            let best = list
                .iter()
                .filter(|f| {
                    f["mimeType"].as_str().is_some_and(|v| v.starts_with(mime))
                        && f["signatureCipher"].is_null()
                        && f["cipher"].is_null()
                        && f["drmFamilies"].is_null()
                        && f["url"].is_string()
                        && (kind == "audio" || f["height"].as_u64().is_some_and(|n| n <= 1080))
                })
                .min_by_key(|f| f["height"].as_u64().unwrap_or(0).abs_diff(720));
            if let Some(src) = best.and_then(|f| f["url"].as_str()) {
                self.add(kind, src);
            }
        }
    }
    fn soundcloud(&mut self, obj: &Value) {
        let Some(items) = obj.as_array() else {
            return;
        };
        for row in items.iter().filter(|r| r["hydratable"] == "sound") {
            let track = &row["data"];
            if track["policy"] == "BLOCK" {
                continue;
            }
            if track["downloadable"] == true
                && let Some(src) = track["download_url"].as_str()
            {
                self.add("audio", src);
            }
            if track["streamable"] == true
                && let Some(src) = track["stream_url"].as_str()
            {
                self.add("audio", src);
            }
        }
    }
}
fn assignment(text: &str, key: &str) -> Option<Value> {
    let (_, right) = text.split_once(key)?;
    let raw = right.trim_start().strip_prefix('=')?.trim_start();
    // Allow a trailing semicolon / other statements but never evaluate them.
    let bytes = &raw.as_bytes()[..raw.len().min(256 * 1024)];
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .next()?
        .ok()
}
pub fn scan(source: &str, base: &Url, page: Option<&Snapshot>) -> Vec<(String, String)> {
    let mut out = Sources {
        base,
        links: vec![],
    };
    let host = base.host_str().unwrap_or("");
    let yt = matches!(
        host,
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
    ) && (base.path() == "/watch" || base.path().starts_with("/shorts/"));
    let sc = matches!(
        host,
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com"
    ) && base.path().trim_matches('/').split('/').count() >= 2;
    if let Some(doc) = page {
        for (kind, src) in doc.media.iter().take(24) {
            out.add(kind, src);
        }
    }
    for token in Tokens(source) {
        match token {
            Token::Open(t, raw) if t.eq_ignore_ascii_case("meta") => {
                let a = attrs(raw);
                let content = decode(a.content);
                match a.property.to_ascii_lowercase().as_str() {
                    "og:audio" | "og:audio:url" | "og:audio:secure_url" => {
                        out.add("audio", &content)
                    }
                    "og:video" | "og:video:url" | "og:video:secure_url" => {
                        out.add("video", &content)
                    }
                    _ => {}
                }
            }
            Token::Raw("script", raw, text) => {
                if yt && let Some(data) = assignment(text, "ytInitialPlayerResponse") {
                    out.youtube(&data);
                }
                if sc && let Some(data) = assignment(text, "__sc_hydration") {
                    out.soundcloud(&data);
                }
                if text.len() <= 128 * 1024
                    && attrs(raw)
                        .kind
                        .trim()
                        .eq_ignore_ascii_case("application/ld+json")
                    && let Ok(data) = serde_json::from_str(text)
                {
                    out.schema(&data, 0);
                }
            }
            _ => {}
        }
    }
    if (yt || sc) && out.links.is_empty() {
        out.links.push(("Сервис не предоставил прямой файл. Его веб-плеер, авторизация и адаптивные потоки не поддерживаются.".into(),String::new()));
    }
    out.links
}

#[cfg(test)]
mod tests {
    use super::*;
    fn extract(html: &str, url: &str) -> Vec<String> {
        scan(html, &Url::parse(url).unwrap(), None)
            .into_iter()
            .map(|(_, u)| u)
            .filter(|u| !u.is_empty())
            .collect()
    }
    #[test]
    fn metadata_is_bounded_and_safe() {
        let markup = r#"<meta property="og:audio" content="/a?x=1&amp;y=2">
        <meta property="og:audio:url" content="/a?x=1&amp;y=2">
        <meta property="og:video" content="file:///C:/foo.mp4">
        <meta property="og:video" content="http://example.test/v.mp4">
        <meta property="og:video" content="javascript:alert(1)">
        <meta property="og:audio" content="blob:https://example.test/a">
        <script type="application/ld+json">{"@graph":[{"@type":"VideoObject","contentUrl":"/clip.mp4"}]}</script>"#;
        assert_eq!(
            extract(markup, "https://example.test/page"),
            ["/a?x=1&y=2", "/clip.mp4"]
        );
        assert_eq!(
            extract(
                &"<meta property=og:audio content=x>".repeat(100),
                "https://site.test/"
            )
            .len(),
            1
        );
    }
    #[test]
    fn only_explicit_clear_sources() {
        let html = r#"<script>var ytInitialPlayerResponse = {"playabilityStatus":{"status":"OK"},"streamingData":{"formats":[{"mimeType":"video/mp4","height":1080,"url":"/large"},{"mimeType":"video/mp4","height":720,"signatureCipher":"not-an-url","url":"/skip"},{"mimeType":"video/mp4","height":720,"url":"/v?x=1\u0026y=2"}],"adaptiveFormats":[{"mimeType":"video/mp4","url":"/silent"},{"mimeType":"audio/mp4","url":"/a"}]}}; other();</script>"#;
        let watch = "https://www.youtube.com/watch?v=test";
        assert_eq!(extract(html, watch), ["/v?x=1&y=2", "/a"]);
        assert!(extract(&html.replace("OK", "LOGIN_REQUIRED"), watch).is_empty());
        assert!(extract(html, "https://youtube.com.example.test/watch").is_empty());
    }
    #[test]
    fn soundcloud_data_never_guesses_access() {
        let html = r#"<script>window.__sc_hydration = [{"hydratable":"sound","data":{"downloadable":false,"download_url":"/private","streamable":true,"stream_url":"/clip.mp3"}}];</script>"#;
        let url = "https://soundcloud.com/creator/track";
        assert_eq!(extract(html, url), ["/clip.mp3"]);
        assert!(extract(&html.replace("true", "false"), url).is_empty());
    }
}
