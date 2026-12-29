//! Đăng nhập Google bằng OAuth 2.0 cho ứng dụng desktop (loopback + PKCE).
//!
//! - refresh_token lưu trong kho khoá của hệ điều hành (Keychain / Credential Manager / Secret Service)
//! - access_token chỉ nằm trong bộ nhớ, tự làm mới trước khi hết hạn (~1 giờ)
//! - Không đụng tới cookie trình duyệt.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";
const KEYRING_SERVICE: &str = "io.downloaddrive.app";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// Làm mới token sớm hơn hạn thật một chút để tránh 401 giữa chừng
const EXPIRY_SKEW: Duration = Duration::from_secs(120);

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct UserInfo {
    email: String,
}

struct ClientCfg {
    id: String,
    secret: String,
}

pub struct Auth {
    /// None khi chưa cấu hình client OAuth: app vẫn mở được, chỉ báo lỗi khi đăng nhập
    client: Option<ClientCfg>,
    http: reqwest::Client,
    cache: Mutex<HashMap<String, CachedToken>>,
    /// Mỗi tài khoản một khoá để nhiều luồng tải không làm mới token cùng lúc
    refresh_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Auth {
    /// Đọc client OAuth từ biến môi trường lúc chạy, hoặc lúc build (option_env!).
    pub fn from_env(http: reqwest::Client) -> Self {
        let pick = |name: &str, built: Option<&'static str>| {
            std::env::var(name)
                .ok()
                .or_else(|| built.map(str::to_string))
                .map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
                .filter(|v| !v.is_empty())
        };
        let client_id = pick("GOOGLE_CLIENT_ID", option_env!("GOOGLE_CLIENT_ID"));
        let client_secret = pick("GOOGLE_CLIENT_SECRET", option_env!("GOOGLE_CLIENT_SECRET"));
        let client = match (client_id, client_secret) {
            (Some(id), Some(secret)) => Some(ClientCfg { id, secret }),
            _ => None,
        };
        Self {
            client,
            http,
            cache: Mutex::new(HashMap::new()),
            refresh_locks: Mutex::new(HashMap::new()),
        }
    }

    fn client(&self) -> AppResult<&ClientCfg> {
        self.client.as_ref().ok_or(AppError::MissingClient)
    }

    /// Chạy toàn bộ luồng đăng nhập; trả về email của tài khoản.
    /// `open_browser` mở URL bằng trình duyệt mặc định của hệ thống.
    pub async fn login(&self, open_browser: impl FnOnce(&str) -> AppResult<()>) -> AppResult<String> {
        let client = self.client()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());

        let verifier = random_token(64);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_token(24);

        let mut url = url::Url::parse(AUTH_URL).expect("static url");
        url.query_pairs_mut()
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &format!("openid email {DRIVE_SCOPE}"))
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            // offline + consent: luôn nhận refresh_token
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");

        open_browser(url.as_str())?;

        let code = tokio::time::timeout(LOGIN_TIMEOUT, wait_for_code(&listener, &state))
            .await
            .map_err(|_| AppError::Auth("hết thời gian chờ đăng nhập".into()))??;

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("code", code.as_str()),
                ("client_id", &client.id),
                ("client_secret", &client.secret),
                ("redirect_uri", &redirect_uri),
                ("grant_type", "authorization_code"),
                ("code_verifier", &verifier),
            ])
            .send()
            .await?;
        let token = parse_token_response(resp).await?;

        // Người dùng có thể bỏ tick quyền Drive ở màn hình đồng ý
        if !token.scope.as_deref().unwrap_or("").contains(DRIVE_SCOPE) {
            return Err(AppError::Auth("bạn chưa cấp quyền xem Google Drive".into()));
        }
        let refresh = token
            .refresh_token
            .clone()
            .ok_or_else(|| AppError::Auth("Google không trả refresh_token".into()))?;

        let info: UserInfo = self
            .http
            .get(USERINFO_URL)
            .bearer_auth(&token.access_token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        keyring::Entry::new(KEYRING_SERVICE, &info.email)?.set_password(&refresh)?;
        self.store(&info.email, &token).await;
        Ok(info.email)
    }

    /// Lấy access_token còn hạn, tự làm mới khi cần.
    pub async fn access_token(&self, email: &str) -> AppResult<String> {
        if let Some(t) = self.cached(email).await {
            return Ok(t);
        }
        let lock = {
            let mut locks = self.refresh_locks.lock().await;
            locks.entry(email.to_string()).or_default().clone()
        };
        let _guard = lock.lock().await;
        // Luồng khác có thể đã làm mới trong lúc ta chờ khoá
        if let Some(t) = self.cached(email).await {
            return Ok(t);
        }

        let client = self.client()?;
        let entry = keyring::Entry::new(KEYRING_SERVICE, email)?;
        let refresh = match entry.get_password() {
            Ok(r) => r,
            Err(keyring::Error::NoEntry) => return Err(AppError::NotLoggedIn(email.into())),
            Err(e) => return Err(e.into()),
        };

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", client.id.as_str()),
                ("client_secret", &client.secret),
                ("refresh_token", &refresh),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await?;
        let token = match parse_token_response(resp).await {
            Ok(t) => t,
            // invalid_grant: token bị thu hồi, đổi mật khẩu, hoặc hết hạn 7 ngày (app ở chế độ Testing)
            Err(AppError::Auth(msg)) if msg.starts_with("invalid_grant") => {
                let _ = entry.delete_credential();
                return Err(AppError::NotLoggedIn(email.into()));
            }
            Err(e) => return Err(e),
        };
        if let Some(new_refresh) = &token.refresh_token {
            entry.set_password(new_refresh)?;
        }
        self.store(email, &token).await;
        Ok(token.access_token)
    }

    /// Bỏ token đang cache (gọi khi API trả 401)
    pub async fn invalidate(&self, email: &str) {
        self.cache.lock().await.remove(email);
    }

    pub async fn logout(&self, email: &str) -> AppResult<()> {
        self.invalidate(email).await;
        let entry = keyring::Entry::new(KEYRING_SERVICE, email)?;
        if let Ok(refresh) = entry.get_password() {
            // Thu hồi phía Google; lỗi mạng ở đây không chặn việc đăng xuất cục bộ
            let _ = self.http.post(REVOKE_URL).form(&[("token", refresh)]).send().await;
        }
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    async fn cached(&self, email: &str) -> Option<String> {
        let cache = self.cache.lock().await;
        cache
            .get(email)
            .filter(|t| t.expires_at > Instant::now() + EXPIRY_SKEW)
            .map(|t| t.access_token.clone())
    }

    async fn store(&self, email: &str, token: &TokenResponse) {
        self.cache.lock().await.insert(
            email.to_string(),
            CachedToken {
                access_token: token.access_token.clone(),
                expires_at: Instant::now() + Duration::from_secs(token.expires_in),
            },
        );
    }
}

async fn parse_token_response(resp: reqwest::Response) -> AppResult<TokenResponse> {
    if resp.status().is_success() {
        return Ok(resp.json().await?);
    }
    let body = resp.text().await.unwrap_or_default();
    let msg = match serde_json::from_str::<TokenError>(&body) {
        Ok(e) => format!("{}: {}", e.error, e.error_description.unwrap_or_default()),
        Err(_) => body,
    };
    Err(AppError::Auth(msg))
}

/// Nhận redirect từ trình duyệt trên cổng loopback, trả về `code`.
async fn wait_for_code(listener: &TcpListener, expected_state: &str) -> AppResult<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut len = 0;
        while len < buf.len() {
            let n = sock.read(&mut buf[len..]).await?;
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let req = String::from_utf8_lossy(&buf[..len]);
        let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
        let url = url::Url::parse(&format!("http://localhost{path}")).expect("valid path");
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();

        // Bỏ qua các request phụ như /favicon.ico
        if !q.contains_key("code") && !q.contains_key("error") {
            respond(&mut sock, 404, "").await;
            continue;
        }

        let result = if let Some(err) = q.get("error") {
            Err(AppError::Auth(err.clone()))
        } else if q.get("state").map(String::as_str) != Some(expected_state) {
            Err(AppError::Auth("state không khớp".into()))
        } else {
            Ok(q["code"].clone())
        };

        let page = match &result {
            Ok(_) => "<h3>Đăng nhập thành công.</h3><p>Bạn có thể đóng tab này và quay lại Drive Downloader.</p>",
            Err(_) => "<h3>Đăng nhập không thành công.</h3><p>Hãy quay lại ứng dụng và thử lại.</p>",
        };
        respond(&mut sock, 200, page).await;
        return result;
    }
}

async fn respond(sock: &mut tokio::net::TcpStream, status: u16, body: &str) {
    let html = format!("<!doctype html><meta charset=utf-8><body style=\"font-family:sans-serif;padding:40px\">{body}");
    let reason = if status == 200 { "OK" } else { "Not Found" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}
