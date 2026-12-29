//! Gọi Google Drive API v3: đọc thông tin file, liệt kê thư mục, mở luồng tải.

use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::Auth;
use crate::error::{AppError, AppResult};

const API: &str = "https://www.googleapis.com/drive/v3";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const SHORTCUT_MIME: &str = "application/vnd.google-apps.shortcut";
const FILE_FIELDS: &str =
    "id,name,mimeType,size,md5Checksum,capabilities/canDownload,shortcutDetails/targetId";
/// Google Video Streaming (gvs) trả 403 với User-Agent không phải trình duyệt khi tải URL
/// `videoplayback` đã ký mà trình xem Drive vừa bắt được. Gửi UA Chrome khi request stream.
pub(crate) const STREAM_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

/// File đã xác minh, gửi cho frontend để xem trước
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    pub md5_checksum: Option<String>,
    /// false khi chủ sở hữu tắt quyền tải / sao chép với người xem
    pub can_download: bool,
    /// Thư mục con tương đối khi file lấy từ một thư mục
    pub rel_dir: String,
}

/// Kết quả resolve một link: danh sách file + cảnh báo (thư mục rỗng / 0 video…).
pub struct ResolveOutcome {
    pub files: Vec<DriveFile>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFile {
    id: String,
    name: String,
    mime_type: String,
    size: Option<String>,
    md5_checksum: Option<String>,
    capabilities: Option<Capabilities>,
    shortcut_details: Option<ShortcutDetails>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    can_download: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShortcutDetails {
    target_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    files: Vec<RawFile>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    error: ApiError,
}
#[derive(Deserialize)]
struct ApiError {
    message: String,
}

impl RawFile {
    fn into_file(self, rel_dir: &str) -> DriveFile {
        DriveFile {
            can_download: self
                .capabilities
                .and_then(|c| c.can_download)
                .unwrap_or(false),
            size: self.size.and_then(|s| s.parse().ok()),
            id: self.id,
            name: self.name,
            mime_type: self.mime_type,
            md5_checksum: self.md5_checksum,
            rel_dir: rel_dir.to_string(),
        }
    }
}

pub struct DriveClient {
    http: reqwest::Client,
    auth: Arc<Auth>,
}

impl DriveClient {
    pub fn new(http: reqwest::Client, auth: Arc<Auth>) -> Self {
        Self { http, auth }
    }

    /// Client dùng chung cho các lời gọi ngoài Drive API (endpoint /playback).
    pub fn http(&self) -> reqwest::Client {
        self.http.clone()
    }

    /// Gửi GET có xác thực; gặp 401 thì làm mới token và thử lại một lần.
    async fn send(
        &self,
        account: &str,
        url: &str,
        query: &[(&str, &str)],
        range: Option<(u64, u64)>,
    ) -> AppResult<reqwest::Response> {
        for attempt in 0..2 {
            let token = self.auth.access_token(account).await?;
            let mut req = self.http.get(url).bearer_auth(token).query(query);
            if let Some((start, end)) = range {
                req = req.header(reqwest::header::RANGE, format!("bytes={start}-{end}"));
            }
            let resp = req.send().await?;
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                self.auth.invalidate(account).await;
                continue;
            }
            return check(resp).await;
        }
        unreachable!()
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        account: &str,
        url: &str,
        query: &[(&str, &str)],
    ) -> AppResult<T> {
        Ok(self.send(account, url, query, None).await?.json().await?)
    }

    async fn get_raw(&self, account: &str, id: &str) -> AppResult<RawFile> {
        self.get_json(
            account,
            &format!("{API}/files/{id}"),
            &[("fields", FILE_FIELDS), ("supportsAllDrives", "true")],
        )
        .await
    }

    /// Đọc một link: file → 1 mục, thư mục → toàn bộ video bên trong (đệ quy).
    pub async fn resolve(&self, account: &str, id: &str) -> AppResult<ResolveOutcome> {
        let mut raw = self.get_raw(account, id).await?;
        if raw.mime_type == SHORTCUT_MIME {
            let target = raw
                .shortcut_details
                .as_ref()
                .and_then(|s| s.target_id.clone())
                .ok_or_else(|| AppError::Other("Lối tắt không có đích".into()))?;
            raw = self.get_raw(account, &target).await?;
        }
        if raw.mime_type == FOLDER_MIME {
            let mut outcome = ResolveOutcome { files: Vec::new(), warnings: Vec::new() };
            self.walk_folder(account, &raw.id, &sanitize_name(&raw.name), &mut outcome)
                .await?;
            return Ok(outcome);
        }
        if raw.mime_type.starts_with("application/vnd.google-apps.") {
            return Err(AppError::Other(
                "Đây là file Google Docs/Sheets, không phải video".into(),
            ));
        }
        Ok(ResolveOutcome { files: vec![raw.into_file("")], warnings: Vec::new() })
    }

    async fn walk_folder(
        &self,
        account: &str,
        folder_id: &str,
        rel_dir: &str,
        out: &mut ResolveOutcome,
    ) -> AppResult<()> {
        // Dùng hàng đợi thay cho đệ quy async
        let mut stack = vec![(folder_id.to_string(), rel_dir.to_string())];
        while let Some((id, dir)) = stack.pop() {
            let q = format!("'{id}' in parents and trashed = false");
            let fields = format!("nextPageToken,files({FILE_FIELDS})");
            let mut page: Option<String> = None;
            let (mut items, mut videos, mut non_video) = (0u32, 0u32, 0u32);
            loop {
                let mut query = vec![
                    ("q", q.as_str()),
                    ("fields", fields.as_str()),
                    ("pageSize", "1000"),
                    ("orderBy", "name_natural"),
                    ("supportsAllDrives", "true"),
                    ("includeItemsFromAllDrives", "true"),
                ];
                if let Some(p) = &page {
                    query.push(("pageToken", p));
                }
                let list: FileList = self.get_json(account, &format!("{API}/files"), &query).await?;
                for f in list.files {
                    items += 1;
                    if f.mime_type == FOLDER_MIME {
                        let sub = format!("{dir}/{}", sanitize_name(&f.name));
                        stack.push((f.id, sub));
                    } else if f.mime_type.starts_with("video/") {
                        videos += 1;
                        out.files.push(f.into_file(&dir));
                    } else {
                        non_video += 1;
                    }
                }
                match list.next_page_token {
                    Some(t) => page = Some(t),
                    None => break,
                }
            }
            // Hết "im lặng bỏ qua": folder không ra video nào thì phải nói lý do
            let name = dir.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("(gốc)");
            if items == 0 {
                out.warnings.push(format!("Thư mục “{name}”: không có mục nào"));
            } else if videos == 0 {
                out.warnings.push(format!(
                    "Thư mục “{name}”: 0 video trong {items} mục ({non_video} mục không phải video)"
                ));
            }
        }
        Ok(())
    }

    /// Mở luồng tải một đoạn byte [start, end] (bao gồm cả end).
    pub async fn open_range(
        &self,
        account: &str,
        file_id: &str,
        start: u64,
        end: u64,
    ) -> AppResult<reqwest::Response> {
        let resp = self
            .send(
                account,
                &format!("{API}/files/{file_id}"),
                &[("alt", "media"), ("supportsAllDrives", "true")],
                Some((start, end)),
            )
            .await?;
        if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT && start != 0 {
            return Err(AppError::Other("Máy chủ không hỗ trợ tải theo đoạn".into()));
        }
        Ok(resp)
    }

    /// Hỏi dung lượng thật của URL stream (thường khác dung lượng file gốc vì là bản transcode).
    pub async fn probe_stream(&self, url: &str) -> AppResult<u64> {
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, STREAM_USER_AGENT)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .send()
            .await?;
        let resp = check(resp).await?;
        if let Some(total) = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            return Ok(total);
        }
        if let Some(len) = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        {
            return Ok(len);
        }
        Err(AppError::Other(
            "Không xác định được dung lượng video từ URL stream".into(),
        ))
    }

    /// Tải một đoạn của URL stream đã bắt từ Chrome (không gắn OAuth token).
    pub async fn open_stream_range(
        &self,
        url: &str,
        start: u64,
        end: u64,
    ) -> AppResult<reqwest::Response> {
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, STREAM_USER_AGENT)
            .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            return Err(AppError::Other(
                "URL stream đã hết hạn hoặc bị Google từ chối. Hãy xoá mục này rồi bấm “Tải qua trình xem” để bắt lại luồng."
                    .into(),
            ));
        }
        let resp = check(resp).await?;
        if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT && start != 0 {
            return Err(AppError::Other("Máy chủ không hỗ trợ tải theo đoạn".into()));
        }
        Ok(resp)
    }
}

/// Reason của 403 từ Drive — userRateLimitExceeded là tạm thời (chờ được),
/// cannotDownloadFile là vĩnh viễn (quyền chủ sở hữu).
pub(crate) fn classify_403(body: &str) -> Option<&'static str> {
    if body.contains("userRateLimitExceeded") {
        Some("userRateLimitExceeded")
    } else if body.contains("cannotDownloadFile") {
        Some("cannotDownloadFile")
    } else {
        None
    }
}

async fn check(resp: reqwest::Response) -> AppResult<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    // Đọc header TRƯỚC khi consume body
    let retry_after = if status.as_u16() == 403 {
        resp.headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok()) // HTTP-date → None
    } else {
        None
    };
    let body = resp.text().await.unwrap_or_default();
    let reason = (status.as_u16() == 403)
        .then(|| classify_403(&body))
        .flatten()
        .map(str::to_string);
    let message = match status.as_u16() {
        404 => "Không tìm thấy file, hoặc tài khoản này không có quyền xem".to_string(),
        403 if body.contains("cannotDownloadFile") => {
            "Chủ sở hữu không cho phép tải file này".to_string()
        }
        _ => serde_json::from_str::<ApiErrorBody>(&body)
            .map(|b| b.error.message)
            .unwrap_or(body),
    };
    Err(AppError::Drive {
        status: status.as_u16(),
        message,
        reason,
        retry_after,
    })
}

/// Lấy ID file/thư mục Drive từ link hoặc ID trần.
pub fn extract_id(link: &str) -> Option<String> {
    let link = link.trim();
    let is_id = |s: &str| s.len() >= 20 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if is_id(link) {
        return Some(link.to_string());
    }
    let url = url::Url::parse(link).ok()?;
    let host = url.host_str()?;
    if host != "google.com" && !host.ends_with(".google.com") {
        return None;
    }
    if let Some((_, id)) = url.query_pairs().find(|(k, _)| k == "id") {
        return is_id(&id).then(|| id.into_owned());
    }
    let segs: Vec<_> = url.path_segments()?.collect();
    segs.windows(2)
        .find(|w| w[0] == "d" || w[0] == "folders")
        .map(|w| w[1].to_string())
        .filter(|id| is_id(id))
}

/// Bỏ ký tự không hợp lệ trong tên file trên Windows/macOS + quy tắc đặt tên Windows:
/// reserved stems (CON, NUL…) thêm "_", stem tối đa 150 ký tự.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').to_string();
    if trimmed.is_empty() {
        return "untitled".into();
    }
    let (stem, ext) = match trimmed.rfind('.') {
        Some(i) if i > 0 => (&trimmed[..i], &trimmed[i..]),
        _ => (trimmed.as_str(), ""),
    };
    const RESERVED: [&str; 18] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
        "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    ];
    let mut stem: String = stem.chars().take(150).collect();
    if RESERVED.iter().any(|r| stem.eq_ignore_ascii_case(r)) {
        stem.push('_');
    }
    format!("{stem}{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ids() {
        let id = "1Yx0Il3fo83N9P-4g6jUbJ83LBuoQ9bLY";
        assert_eq!(extract_id(&format!("https://drive.google.com/file/d/{id}/view?usp=drive_link")).as_deref(), Some(id));
        assert_eq!(extract_id(&format!("https://drive.google.com/open?id={id}")).as_deref(), Some(id));
        assert_eq!(extract_id(&format!("https://drive.google.com/drive/u/0/folders/{id}")).as_deref(), Some(id));
        assert_eq!(extract_id(id).as_deref(), Some(id));
        assert_eq!(extract_id("https://example.com/file/d/abc"), None);
    }

    #[test]
    fn sanitizes() {
        assert_eq!(sanitize_name("Bài 01: Giới thiệu?.mp4"), "Bài 01_ Giới thiệu_.mp4");
        assert_eq!(sanitize_name("  ..  "), "untitled");
    }

    #[test]
    fn sanitize_windows_rules() {
        assert_eq!(sanitize_name("CON.mp4"), "CON_.mp4");
        assert_eq!(sanitize_name("nul"), "nul_");
        assert_eq!(sanitize_name("com1"), "com1_"); // case-insensitive stem
        assert_eq!(
            sanitize_name(&format!("{}.mp4", "x".repeat(300))),
            format!("{}.mp4", "x".repeat(150))
        );
        assert_eq!(sanitize_name("Bài 01: Giới thiệu?.mp4"), "Bài 01_ Giới thiệu_.mp4"); // regression cũ
        assert_eq!(sanitize_name("  ..  "), "untitled"); // regression cũ
    }

    #[test]
    fn classifies_403_reasons() {
        assert_eq!(
            classify_403(r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#),
            Some("userRateLimitExceeded")
        );
        assert_eq!(
            classify_403(r#"{"error":{"errors":[{"reason":"cannotDownloadFile"}]}}"#),
            Some("cannotDownloadFile")
        );
        assert_eq!(classify_403("other body"), None);
    }

    #[test]
    fn host_check_rejects_lookalike_domains() {
        let id = "1Yx0Il3fo83N9P-4g6jUbJ83LBuoQ9bLY";
        assert!(extract_id(&format!("https://drive.google.com/file/d/{id}/view")).is_some());
        assert!(extract_id(&format!("https://docs.google.com/file/d/{id}/view")).is_some());
        assert_eq!(extract_id(&format!("https://evilgoogle.com/file/d/{id}/view")), None);
        assert_eq!(extract_id(&format!("https://notgoogle.com.evil.tld/d/{id}")), None);
    }

    #[tokio::test]
    async fn stream_probe_and_range_fetch() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let served = data.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let data = served.clone();
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        raw.extend_from_slice(&buf[..n]);
                    }
                    let request = String::from_utf8_lossy(&raw).to_lowercase();
                    // Mô phỏng gvs: từ chối User-Agent không phải trình duyệt
                    let browser_ua = request.lines().any(|line| {
                        line.strip_prefix("user-agent: ")
                            .is_some_and(|ua| ua.starts_with("mozilla/5.0"))
                    });
                    if !browser_ua {
                        let _ = socket
                            .write_all(
                                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        return;
                    }
                    let range = request.lines().find_map(|line| {
                        line.strip_prefix("range: bytes=")
                            .and_then(|v| v.split_once('-'))
                            .and_then(|(a, b)| Some((a.trim().parse::<usize>().ok()?, b.trim().parse::<usize>().ok()?)))
                    });
                    let (start, end) = range.unwrap_or((0, data.len() - 1));
                    let end = end.min(data.len() - 1);
                    let body = &data[start..=end];
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len(),
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let auth = Arc::new(Auth::from_env(http.clone()));
        let drive = DriveClient::new(http, auth);
        let url = format!("http://{addr}/video");

        assert_eq!(drive.probe_stream(&url).await.unwrap(), data.len() as u64);
        let resp = drive.open_stream_range(&url, 100, 199).await.unwrap();
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.bytes().await.unwrap().as_ref(), &data[100..200]);
    }
}
