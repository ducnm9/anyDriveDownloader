use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Chưa cấu hình OAuth client: đặt GOOGLE_CLIENT_ID và GOOGLE_CLIENT_SECRET")]
    MissingClient,
    #[error("Tài khoản {0} chưa đăng nhập hoặc phiên đã bị thu hồi, hãy đăng nhập lại")]
    NotLoggedIn(String),
    #[error("Đăng nhập thất bại: {0}")]
    Auth(String),
    #[error("Google Drive trả lỗi {status}: {message}")]
    Drive { status: u16, message: String },
    #[error("Không tìm thấy công việc {0}")]
    JobNotFound(String),
    #[error("Đã huỷ")]
    Cancelled,
    #[error("Checksum không khớp, file có thể bị hỏng")]
    ChecksumMismatch,
    #[error("Lỗi mạng: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Lỗi file: {0}")]
    Io(#[from] std::io::Error),
    #[error("Lỗi CSDL: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Lỗi kho khoá: {0}")]
    Keyring(#[from] keyring::Error),
    #[error("{0}")]
    Other(String),
}

impl AppError {
    /// Lỗi tạm thời, nên thử lại (mạng chập chờn, 429, 5xx)
    pub fn is_retryable(&self) -> bool {
        match self {
            // is_decode(): kết nối bị reset/ngắt giữa chừng khi đang đọc body (chunked/HTTP2)
            AppError::Http(e) => {
                e.is_timeout()
                    || e.is_connect()
                    || e.is_request()
                    || e.is_body()
                    || e.is_decode()
            }
            AppError::Drive { status, .. } => *status == 429 || *status >= 500,
            AppError::Io(_) => false,
            _ => false,
        }
    }
}

// Tauri trả lỗi về frontend dưới dạng chuỗi
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
