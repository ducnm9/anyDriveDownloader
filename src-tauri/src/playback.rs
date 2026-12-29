//! Gọi trực tiếp JSON endpoint `/playback` của Drive — cùng response mà trình xem
//! trả về, nhưng không cần mở Chrome (video public/anyone-with-link).
//!
//! Nguồn thiết kế: `research_notes/…/lach-tai-view-only.md` — yt-dlp googledrive.py,
//! nianzhibai/91, tachiyomi đều gọi thẳng endpoint này. API key là public client key
//! hardcode trong extractor của yt-dlp.

use serde::Serialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};

/// Public client key của Google workspace-video API (yt-dlp googledrive extractor).
const PLAYBACK_KEY: &str = "AIzaSyDVQw45DwoYh632gvsP5vPDqEKvb-Ywnb8";

const HOSTS: [&str; 2] = [
    "content-workspacevideo-pa.googleapis.com",
    "workspacevideo-pa.clients6.google.com",
];

/// Một luồng phát đã parse: chất lượng theo `height` thật (không tin itag — nianzhibai/91).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStream {
    pub height: u32,
    pub url: String,
    pub content_length: Option<u64>,
    /// Param `expire` (unix giây) trong stream URL — biết chính xác khi nào hết hạn.
    pub expires_at: Option<u64>,
    /// Progressive = filemuxed (video+tiếng trong một file); adaptive là video
    /// thuần, tải một mình sẽ mất tiếng.
    pub progressive: bool,
}

/// Lấy param `expire` (unix giây) từ URL stream.
pub fn parse_expire(url: &str) -> Option<u64> {
    let parsed = url::Url::parse(url).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "expire")
        .and_then(|(_, v)| v.parse().ok())
}

fn find_transcodes<'a>(value: &'a Value, name: &str, depth: u8) -> Option<&'a Vec<Value>> {
    if depth == 0 || value.is_null() {
        return None;
    }
    if let Some(obj) = value.as_object() {
        if let Some(list) = obj.get(name).and_then(Value::as_array) {
            return Some(list);
        }
        for child in obj.values() {
            if let Some(found) = find_transcodes(child, name, depth - 1) {
                return Some(found);
            }
        }
    } else if let Some(arr) = value.as_array() {
        for child in arr {
            if let Some(found) = find_transcodes(child, name, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Parse JSON `/playback` thành quality map. Progressive đứng trước adaptive
/// (filemuxed); mỗi height giữ bản đầu tiên; sort giảm theo height.
pub fn parse_streams(body: &str) -> AppResult<Vec<PlaybackStream>> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AppError::Other(format!("response /playback không phải JSON: {e}")))?;
    let mut streams: Vec<PlaybackStream> = Vec::new();
    let mut seen_heights = std::collections::HashSet::new();
    for name in ["progressiveTranscodes", "adaptiveTranscodes"] {
        let Some(list) = find_transcodes(&parsed, name, 8) else {
            continue;
        };
        for item in list {
            let Some(obj) = item.as_object() else { continue };
            let url = obj
                .get("url")
                .and_then(Value::as_str)
                .or_else(|| obj.get("redirector").and_then(Value::as_str));
            let Some(url) = url else { continue };
            if !crate::viewer::is_allowed_media_url(url) {
                continue; // chống response độc dẫn về host lạ
            }
            let meta = obj.get("transcodeMetadata").and_then(Value::as_object);
            let Some(height) = meta.and_then(|m| m.get("height")).and_then(Value::as_u64) else {
                continue;
            };
            let height = height as u32;
            if !seen_heights.insert(height) {
                continue;
            }
            streams.push(PlaybackStream {
                height,
                url: url.to_string(),
                content_length: meta.and_then(|m| m.get("contentLength")).and_then(Value::as_u64),
                expires_at: parse_expire(url),
                progressive: name == "progressiveTranscodes",
            });
        }
    }
    streams.sort_by_key(|s| std::cmp::Reverse(s.height));
    if streams.is_empty() {
        return Err(AppError::Other(
            "Endpoint /playback không trả về luồng nào hỗ trợ".into(),
        ));
    }
    Ok(streams)
}

/// Gọi endpoint `/playback` một host/lượt. `cookie` = cookie web-login (tier 2).
/// `host` None → host googleapis mặc định.
pub async fn fetch_playback(
    http: &reqwest::Client,
    file_id: &str,
    host: Option<&str>,
    cookie: Option<&str>,
) -> AppResult<Vec<PlaybackStream>> {
    let host = host.unwrap_or(HOSTS[0]);
    let url = format!("https://{host}/v1/drive/media/{file_id}/playback?key={PLAYBACK_KEY}");
    let mut req = http
        .get(&url)
        .header(reqwest::header::REFERER, "https://drive.google.com/")
        .header(reqwest::header::ORIGIN, "https://drive.google.com/")
        .header(reqwest::header::USER_AGENT, crate::drive::STREAM_USER_AGENT);
    if let Some(cookie) = cookie {
        req = req
            .header(reqwest::header::COOKIE, cookie)
            .header("X-Goog-AuthUser", "0");
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let body = resp.text().await.unwrap_or_default();
        let reason = crate::drive::classify_403(&body).map(str::to_string);
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(AppError::Drive {
            status: status.as_u16(),
            message,
            reason,
            retry_after,
        });
    }
    let body = resp.text().await?;
    parse_streams(&body)
}

#[cfg(test)]
mod tests {
    use super::{parse_expire, parse_streams};

    #[test]
    fn parses_public_fixture() {
        let body = include_str!("../fixtures/playback_public.json");
        let streams = parse_streams(body).unwrap();
        assert!(!streams.is_empty());
        assert!(streams.windows(2).all(|w| w[0].height >= w[1].height)); // sorted giảm
        assert!(streams.iter().all(|s| s.url.contains("google")));
        assert!(streams.iter().all(|s| s.expires_at.is_some())); // fixture có expire
        // 1080p progressive đứng đầu (progressive trước adaptive cùng height)
        assert_eq!(streams[0].height, 1080);
        assert!(streams.iter().any(|s| s.height == 360));
    }

    #[test]
    fn parses_expire_param() {
        assert_eq!(
            parse_expire("https://x.googlevideo.com/videoplayback?expire=1798761234&x=1"),
            Some(1798761234)
        );
        assert_eq!(parse_expire("https://x/videoplayback?other=1"), None);
    }

    #[test]
    fn rejects_body_without_streams() {
        assert!(parse_streams(r#"{"error":{"message":"no permission"}}"#).is_err());
    }
}