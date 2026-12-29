//! Bắt URL stream video của Google Drive qua Chrome DevTools Protocol (CDP).
//!
//! Cách làm tương tự extension DriveSnap (https://github.com/ducnm9/DriveSnap):
//! mở trang xem trước trong Chrome, theo dõi phản hồi `/playback?auditContext=…`
//! và lấy các URL trong `progressiveTranscodes` (360p / 720p / 1080p).
//! Không dùng cookie của trình duyệt từ app: người dùng đăng nhập Google ngay
//! trong cửa sổ Chrome mà app mở (profile riêng, lưu trong thư mục dữ liệu app).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use crate::error::{AppError, AppResult};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Nhãn chất lượng ("360p", "720p", "1080p") → URL stream.
pub type PlaybackUrls = BTreeMap<String, String>;

const CDP_PORT: u16 = 9222;

/// URL phản hồi playback của trình xem Drive: https://…/playback?auditContext=…
pub fn is_playback_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some((before_query, query)) = rest.split_once('?') else {
        return false;
    };
    !before_query.contains(['#', ' '])
        && before_query.ends_with("/playback")
        && query.starts_with("auditContext")
}

/// Chỉ chấp nhận URL media HTTPS thuộc hạ tầng Google.
pub fn is_allowed_media_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    ["google.com", "googleusercontent.com", "googlevideo.com"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

fn find_progressive_transcodes(value: &Value, depth: u8) -> Option<&Vec<Value>> {
    if depth == 0 || value.is_null() {
        return None;
    }
    if let Some(obj) = value.as_object() {
        if let Some(list) = obj.get("progressiveTranscodes").and_then(Value::as_array) {
            return Some(list);
        }
        for child in obj.values() {
            if let Some(found) = find_progressive_transcodes(child, depth - 1) {
                return Some(found);
            }
        }
    } else if let Some(arr) = value.as_array() {
        for child in arr {
            if let Some(found) = find_progressive_transcodes(child, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Phân tích JSON trả về của `/playback`. Trả về tối đa một URL cho mỗi chất lượng.
pub fn parse_playback_body(body: &str) -> Option<PlaybackUrls> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    let transcodes = find_progressive_transcodes(&parsed, 8)?;
    let mut urls = PlaybackUrls::new();
    for item in transcodes {
        if item.is_null() {
            continue;
        }
        let Some(obj) = item.as_object() else {
            continue;
        };
        let itag = obj
            .get("itag")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            })
            .unwrap_or(0);
        let itag_label = match itag {
            18 => "360p",
            22 => "720p",
            37 => "1080p",
            _ => "",
        };
        let quality = obj
            .get("qualityLabel")
            .and_then(Value::as_str)
            .unwrap_or(itag_label)
            .to_lowercase();
        let label = if quality.contains("1080") {
            "1080p"
        } else if quality.contains("720") {
            "720p"
        } else if quality.contains("360") {
            "360p"
        } else {
            continue;
        };
        if urls.contains_key(label) {
            continue; // ưu tiên bản xuất hiện đầu tiên cho mỗi chất lượng
        }
        let url = obj
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| obj.get("redirector").and_then(Value::as_str));
        if let Some(url) = url {
            if is_allowed_media_url(url) {
                urls.insert(label.to_string(), url.to_string());
            }
        }
    }
    if urls.is_empty() {
        None
    } else {
        Some(urls)
    }
}

/// Chọn chất lượng cao nhất có trong phản hồi: 1080p → 720p → 360p.
pub fn best_quality(urls: &PlaybackUrls) -> Option<(String, String)> {
    for label in ["1080p", "720p", "360p"] {
        if let Some(url) = urls.get(label) {
            return Some((label.to_string(), url.clone()));
        }
    }
    None
}

fn find_chrome() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DRIVE_CHROME_PATH") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        ] {
            candidates.push(PathBuf::from(path));
        }
    }
    #[cfg(target_os = "windows")]
    {
        for var in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                for rel in [
                    "Google\\Chrome\\Application\\chrome.exe",
                    "Microsoft\\Edge\\Application\\msedge.exe",
                    "BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                ] {
                    candidates.push(Path::new(&base).join(rel));
                }
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "brave-browser",
        ] {
            if let Ok(out) = Command::new("which").arg(name).output() {
                if out.status.success() {
                    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !path.is_empty() {
                        candidates.push(PathBuf::from(path));
                    }
                }
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn launch_chrome(binary: &Path, port: u16, profile_dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(profile_dir)?;
    let mut cmd = Command::new(binary);
    cmd.arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--new-window")
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn()
        .map_err(|e| AppError::Other(format!("không mở được Chrome: {e}")))?;
    Ok(())
}

fn local_http() -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .build()?)
}

async fn endpoint_ready(http: &reqwest::Client, endpoint: &str) -> bool {
    let Ok(resp) = http
        .get(format!("{endpoint}/json/version"))
        .timeout(Duration::from_millis(800))
        .send()
        .await
    else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(version) = resp.json::<Value>().await else {
        return false;
    };
    version
        .get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .is_some()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdpTab {
    web_socket_debugger_url: Option<String>,
}

async fn send_cdp(ws: &mut Ws, id: u64, method: &str, params: Value) -> AppResult<()> {
    let msg = json!({ "id": id, "method": method, "params": params }).to_string();
    ws.send(Message::text(msg))
        .await
        .map_err(|e| AppError::Other(format!("lỗi gửi lệnh tới Chrome: {e}")))
}

fn capture_timeout_error() -> AppError {
    AppError::Other(
        "Hết thời gian chờ Google Drive phát video. Hãy đăng nhập Google trong cửa sổ Chrome vừa mở (nếu được yêu cầu), đợi trang xem trước hiện ra, bấm Play nếu cần rồi thử lại."
            .into(),
    )
}

async fn run_cdp_session(
    ws: &mut Ws,
    viewer_url: &str,
    timeout: Duration,
    next_id: &mut u64,
) -> AppResult<(String, String)> {
    let mut id = *next_id;
    send_cdp(ws, id, "Network.enable", json!({})).await?;
    id += 1;
    send_cdp(
        ws,
        id,
        "Network.setCacheDisabled",
        json!({ "cacheDisabled": true }),
    )
    .await?;
    id += 1;
    send_cdp(ws, id, "Page.navigate", json!({ "url": viewer_url })).await?;
    id += 1;

    let deadline = Instant::now() + timeout;
    let mut playback_requests: HashSet<String> = HashSet::new();
    let mut body_requests: HashSet<u64> = HashSet::new();

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(capture_timeout_error());
        }
        let message = match tokio::time::timeout(remaining, ws.next()).await {
            Err(_) => return Err(capture_timeout_error()),
            Ok(None) => {
                return Err(AppError::Other(
                    "Chrome đã đóng kết nối khi đang bắt video".into(),
                ))
            }
            Ok(Some(Err(e))) => {
                return Err(AppError::Other(format!("lỗi kết nối Chrome: {e}")));
            }
            Ok(Some(Ok(message))) => message,
        };
        let text = match message {
            Message::Text(text) => text,
            Message::Ping(payload) => {
                let _ = ws.send(Message::Pong(payload)).await;
                continue;
            }
            Message::Close(_) => {
                return Err(AppError::Other("Chrome đã đóng tab xem trước".into()));
            }
            _ => continue,
        };
        let Ok(event) = serde_json::from_str::<Value>(text.as_str()) else {
            continue;
        };

        // Phản hồi cho lệnh Network.getResponseBody
        if let Some(response_id) = event.get("id").and_then(Value::as_u64) {
            if body_requests.remove(&response_id) {
                if let Some(result) = event.get("result") {
                    let body = result.get("body").and_then(Value::as_str).unwrap_or("");
                    let decoded;
                    let body_str: &str = if result
                        .get("base64Encoded")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        use base64::Engine;
                        decoded = base64::engine::general_purpose::STANDARD
                            .decode(body)
                            .unwrap_or_default();
                        std::str::from_utf8(&decoded).unwrap_or("")
                    } else {
                        body
                    };
                    if let Some(urls) = parse_playback_body(body_str) {
                        if let Some((quality, url)) = best_quality(&urls) {
                            *next_id = id;
                            return Ok((quality, url));
                        }
                    }
                }
            }
            continue;
        }

        let method = event.get("method").and_then(Value::as_str).unwrap_or("");
        let params = event.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "Network.requestWillBeSent" => {
                let url = params
                    .pointer("/request/url")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if is_playback_url(url) {
                    if let Some(rid) = params.get("requestId").and_then(Value::as_str) {
                        playback_requests.insert(rid.to_string());
                    }
                }
            }
            "Network.loadingFinished" | "Network.requestServedFromCache" => {
                let Some(rid) = params.get("requestId").and_then(Value::as_str) else {
                    continue;
                };
                if playback_requests.remove(rid) {
                    send_cdp(
                        ws,
                        id,
                        "Network.getResponseBody",
                        json!({ "requestId": rid }),
                    )
                    .await?;
                    body_requests.insert(id);
                    id += 1;
                }
            }
            "Network.loadingFailed" => {
                if let Some(rid) = params.get("requestId").and_then(Value::as_str) {
                    playback_requests.remove(rid);
                }
            }
            _ => {}
        }
    }
}

async fn capture_on_ws(
    ws_url: &str,
    viewer_url: &str,
    timeout: Duration,
) -> AppResult<(String, String)> {
    let (mut ws, _) = connect_async(ws_url).await.map_err(|e| {
        AppError::Other(format!(
            "không kết nối được thông tin debug của Chrome: {e}"
        ))
    })?;
    let mut next_id = 1u64;
    let result = run_cdp_session(&mut ws, viewer_url, timeout, &mut next_id).await;
    let _ = ws.close(None).await;
    result
}

/// Kết nối tới Chrome đang bật cổng debug (hoặc tự mở Chrome với profile riêng),
/// mở tab mới tại `viewer_url` và chờ phản hồi playback để lấy URL stream.
pub async fn capture_stream(
    profile_dir: &Path,
    viewer_url: &str,
    timeout: Duration,
) -> AppResult<(String, String)> {
    let port = std::env::var("DRIVE_CDP_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(CDP_PORT);
    capture_stream_from_endpoint(port, profile_dir, viewer_url, timeout).await
}

/// Như [`capture_stream`] nhưng chỉ rõ cổng CDP.
pub async fn capture_stream_from_endpoint(
    port: u16,
    profile_dir: &Path,
    viewer_url: &str,
    timeout: Duration,
) -> AppResult<(String, String)> {
    let endpoint = format!("http://127.0.0.1:{port}");
    let http = local_http()?;

    if !endpoint_ready(&http, &endpoint).await {
        let chrome = find_chrome().ok_or_else(|| {
            AppError::Other(
                "Không tìm thấy Google Chrome/Chromium/Edge. Hãy cài Chrome hoặc đặt biến môi trường DRIVE_CHROME_PATH."
                    .into(),
            )
        })?;
        launch_chrome(&chrome, port, profile_dir)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut ready = false;
        while Instant::now() < deadline {
            if endpoint_ready(&http, &endpoint).await {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if !ready {
            return Err(AppError::Other(format!(
                "Chrome không mở được cổng debug {port} (cổng có thể đang bị chiếm). Hãy đóng bớt cửa sổ Chrome/Công cụ khác rồi thử lại."
            )));
        }
    }

    let resp = http
        .put(format!("{endpoint}/json/new?about:blank"))
        .send()
        .await
        .map_err(|e| AppError::Other(format!("không tạo được tab Chrome: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "không tạo được tab Chrome ({})",
            resp.status()
        )));
    }
    let tab: CdpTab = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("phản hồi Chrome không hợp lệ: {e}")))?;
    let ws_url = tab
        .web_socket_debugger_url
        .ok_or_else(|| AppError::Other("Chrome không trả về địa chỉ debug của tab".into()))?;
    capture_on_ws(&ws_url, viewer_url, timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_https_google_media_hosts() {
        assert!(is_allowed_media_url("https://google.com/video"));
        assert!(is_allowed_media_url("https://drive.google.com/video"));
        assert!(is_allowed_media_url("https://googleusercontent.com/video"));
        assert!(is_allowed_media_url(
            "https://googlevideo.com/videoplayback"
        ));
        assert!(is_allowed_media_url(
            "https://lh3.googleusercontent.com/video"
        ));
        assert!(is_allowed_media_url(
            "https://redirector.googlevideo.com/videoplayback"
        ));
        assert!(!is_allowed_media_url("https://evilgoogle.com/video"));
        assert!(!is_allowed_media_url(
            "https://evilgooglevideo.com/videoplayback"
        ));
        assert!(!is_allowed_media_url("http://google.com/video"));
        assert!(!is_allowed_media_url("not a url"));
    }

    #[test]
    fn playback_url_matches_only_https_with_audit_context() {
        assert!(is_playback_url(
            "https://drive.usercontent.google.com/file/d/a/playback?auditContext=x"
        ));
        assert!(!is_playback_url(
            "https://drive.usercontent.google.com/file/d/a/playback?foo=x"
        ));
        assert!(!is_playback_url(
            "http://drive.usercontent.google.com/file/d/a/playback?auditContext=x"
        ));
        assert!(is_playback_url(
            "https://drive.usercontent.google.com/file/d/a/playback?auditContext=x#h"
        ));
    }

    #[test]
    fn parses_redirector_and_normalizes_qualities() {
        let urls = parse_playback_body(
            &json!({
                "progressiveTranscodes": [
                    null,
                    { "itag": 22, "redirector": "https://google.com/720" },
                    { "qualityLabel": "720p", "url": "https://googlevideo.com/720-second" },
                    { "qualityLabel": "360p", "url": "https://example.com/360" },
                    {
                        "itag": 18,
                        "url": "https://googlevideo.com/360-url",
                        "redirector": "https://google.com/360-redirector"
                    },
                    { "qualityLabel": "1080p60", "url": "https://lh3.googleusercontent.com/1080" }
                ]
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            urls.get("720p").map(String::as_str),
            Some("https://google.com/720")
        );
        assert_eq!(
            urls.get("360p").map(String::as_str),
            Some("https://googlevideo.com/360-url")
        );
        assert_eq!(
            urls.get("1080p").map(String::as_str),
            Some("https://lh3.googleusercontent.com/1080")
        );
        assert_eq!(urls.len(), 3);
    }

    #[test]
    fn string_itag_maps_via_number_fallback() {
        let urls = parse_playback_body(
            &json!({
                "progressiveTranscodes": [
                    { "itag": "022", "redirector": "https://googlevideo.com/720-str" }
                ]
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            urls.get("720p").map(String::as_str),
            Some("https://googlevideo.com/720-str")
        );
    }

    #[test]
    fn finds_nested_progressive_transcodes() {
        let urls = parse_playback_body(
            &json!({
                "playerResponse": {
                    "videoStreamingData": {
                        "progressiveTranscodes": [
                            { "itag": 37, "url": "https://redirector.googlevideo.com/1080-nested" }
                        ]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            urls.get("1080p").map(String::as_str),
            Some("https://redirector.googlevideo.com/1080-nested")
        );
    }

    #[test]
    fn picks_highest_available_quality() {
        let mut urls = PlaybackUrls::new();
        urls.insert("360p".into(), "https://googlevideo.com/360".into());
        urls.insert("720p".into(), "https://googlevideo.com/720".into());
        assert_eq!(
            best_quality(&urls).unwrap(),
            (
                "720p".to_string(),
                "https://googlevideo.com/720".to_string()
            )
        );
        urls.insert("1080p".into(), "https://googlevideo.com/1080".into());
        assert_eq!(best_quality(&urls).unwrap().0, "1080p");
        assert!(best_quality(&PlaybackUrls::new()).is_none());
    }

    #[test]
    fn rejects_bodies_without_supported_streams() {
        assert!(parse_playback_body("not json").is_none());
        assert!(parse_playback_body("{}").is_none());
        assert!(parse_playback_body(
            r#"{"progressiveTranscodes":[{"qualityLabel":"480p","url":"https://googlevideo.com/480"}]}"#
        )
        .is_none());
        assert!(parse_playback_body(
            r#"{"progressiveTranscodes":[{"itag":22,"url":"https://evil.test/720"}]}"#
        )
        .is_none());
    }
}
