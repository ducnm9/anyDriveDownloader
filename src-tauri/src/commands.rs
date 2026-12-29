//! Các lệnh frontend gọi qua `invoke`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::auth::Auth;
use crate::db::{Db, Job, JobStatus, Settings};
use crate::download::Downloader;
use crate::drive::{extract_id, sanitize_name, DriveClient, DriveFile};
use crate::error::{AppError, AppResult};

pub struct AppState {
    pub auth: Arc<Auth>,
    pub drive: Arc<DriveClient>,
    pub db: Arc<Db>,
    pub downloader: Arc<Downloader>,
}

#[derive(Serialize)]
pub struct Account {
    email: String,
}

#[derive(Serialize)]
pub struct LinkError {
    link: String,
    message: String,
}

#[derive(Serialize)]
pub struct ResolveResult {
    files: Vec<DriveFile>,
    errors: Vec<LinkError>,
}

const MAX_LINKS: usize = 200;

#[tauri::command]
pub async fn auth_login(app: tauri::AppHandle, state: State<'_, AppState>) -> AppResult<Account> {
    let email = state
        .auth
        .login(|url| {
            app.opener()
                .open_url(url, None::<&str>)
                .map_err(|e| AppError::Other(format!("không mở được trình duyệt: {e}")))
        })
        .await?;
    state.db.add_account(&email)?;
    Ok(Account { email })
}

#[tauri::command]
pub fn auth_list(state: State<'_, AppState>) -> AppResult<Vec<Account>> {
    Ok(state.db.accounts()?.into_iter().map(|email| Account { email }).collect())
}

#[tauri::command]
pub async fn auth_logout(email: String, state: State<'_, AppState>) -> AppResult<()> {
    state.auth.logout(&email).await?;
    state.db.remove_account(&email)
}

#[tauri::command]
pub async fn resolve_links(
    account: String,
    text: String,
    state: State<'_, AppState>,
) -> AppResult<ResolveResult> {
    let mut seen = HashSet::new();
    let links: Vec<&str> = text
        .split_whitespace()
        .filter(|l| !l.is_empty())
        .filter(|l| seen.insert(*l))
        .take(MAX_LINKS)
        .collect();

    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut seen_ids = HashSet::new();
    for link in links {
        let Some(id) = extract_id(link) else {
            errors.push(LinkError { link: link.into(), message: "Không phải link Google Drive".into() });
            continue;
        };
        match state.drive.resolve(&account, &id).await {
            Ok(list) => files.extend(list.into_iter().filter(|f| seen_ids.insert(f.id.clone()))),
            // Hết phiên thì dừng luôn, báo lỗi cho cả lượt
            Err(e @ AppError::NotLoggedIn(_)) | Err(e @ AppError::MissingClient) => return Err(e),
            Err(e) => errors.push(LinkError { link: link.into(), message: e.to_string() }),
        }
    }
    Ok(ResolveResult { files, errors })
}

#[tauri::command]
pub fn enqueue(
    account: String,
    files: Vec<DriveFile>,
    dest_dir: String,
    state: State<'_, AppState>,
) -> AppResult<Vec<Job>> {
    let settings = state.db.settings()?;
    let chunk_size = settings.chunk_size_mb as u64 * 1024 * 1024;
    let base = PathBuf::from(&dest_dir);
    let mut created = Vec::new();

    for f in files.into_iter().filter(|f| f.can_download) {
        let Some(size) = f.size else { continue };
        if state.db.has_active_job(&f.id, &dest_dir)? {
            continue;
        }
        let dir = rel_base(&base, &f.rel_dir);
        let dest = pick_dest(&state.db, &dir, &sanitize_name(&f.name), size)?;
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            account: account.clone(),
            file_id: f.id,
            name: f.name,
            size,
            md5: f.md5_checksum,
            dest_path: dest.to_string_lossy().into_owned(),
            chunk_size,
            downloaded: 0,
            status: JobStatus::Queued,
            error: None,
            stream_url: None,
        };
        state.db.insert_job(&job)?;
        created.push(job);
    }
    state.downloader.pump();
    Ok(created)
}

/// Chọn đường dẫn lưu: giữ tên gốc nếu trống hoặc đã có đúng file đó, ngược lại thêm " (1)", " (2)"…
fn pick_dest(db: &Db, dir: &Path, name: &str, size: u64) -> AppResult<PathBuf> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 0.. {
        let candidate = if n == 0 { dir.join(name) } else { dir.join(format!("{stem} ({n}){ext}")) };
        let key = candidate.to_string_lossy();
        if db.dest_in_use(&key)? {
            continue;
        }
        match std::fs::metadata(&candidate) {
            Err(_) => return Ok(candidate),
            // Cùng dung lượng: để downloader đánh dấu "Đã có sẵn"
            Ok(m) if m.len() == size => return Ok(candidate),
            Ok(_) => continue,
        }
    }
    unreachable!()
}

/// Fold các segment khác rỗng của `rel_dir` (kiểu "Bai giang/Ky 1") vào thư mục gốc.
fn rel_base(base: &Path, rel_dir: &str) -> PathBuf {
    rel_dir
        .split('/')
        .filter(|s| !s.is_empty())
        .fold(base.to_path_buf(), |p, s| p.join(s))
}

#[tauri::command]
pub fn list_jobs(state: State<'_, AppState>) -> AppResult<Vec<Job>> {
    state.db.jobs()
}

#[tauri::command]
pub fn pause_job(id: String, state: State<'_, AppState>) -> AppResult<()> {
    state.db.job(&id)?.ok_or_else(|| AppError::JobNotFound(id.clone()))?;
    state.downloader.pause(&id)
}

#[tauri::command]
pub fn resume_job(id: String, state: State<'_, AppState>) -> AppResult<()> {
    state.db.job(&id)?.ok_or_else(|| AppError::JobNotFound(id.clone()))?;
    state.downloader.resume(&id)
}

#[tauri::command]
pub fn remove_job(id: String, state: State<'_, AppState>) -> AppResult<()> {
    state.downloader.remove(&id)
}

#[tauri::command]
pub fn clear_finished(state: State<'_, AppState>) -> AppResult<()> {
    state.db.clear_finished()
}

#[tauri::command]
pub fn reveal_path(path: String) -> AppResult<()> {
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| AppError::Other(e.to_string()))
}

/// URL xem trước một file Drive. Chỉ chấp nhận ID hợp lệ để không mở URL tuỳ ý.
fn drive_preview_url(file_id: &str) -> AppResult<String> {
    let valid = !file_id.is_empty()
        && file_id.len() <= 256
        && file_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(AppError::Other("ID file Google Drive không hợp lệ".into()));
    }
    Ok(format!("https://drive.google.com/file/d/{file_id}/view"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerDownload {
    job: Job,
    quality: String,
}

/// Stream transcode của Drive luôn là MP4; đặt đuôi .mp4 cho đúng định dạng tải về.
fn viewer_filename(name: &str) -> String {
    let safe = sanitize_name(name);
    let stem = Path::new(&safe)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&safe);
    let stem = if stem.is_empty() { "video" } else { stem };
    format!("{stem}.mp4")
}

/// Tải video bằng cách bắt luồng phát trong trình xem Google Drive (giống extension DriveSnap).
///
/// App mở Chrome với profile riêng (đăng nhập Google một lần), theo dõi phản hồi `/playback`
/// của Drive để lấy URL stream chất lượng cao nhất, rồi thêm vào hàng đợi tải của app.
/// Cách này dùng được với video chỉ xem (`canDownload = false`) vì lấy đúng luồng mà trình xem
/// đang phát, không phụ thuộc quyền tải qua Drive API.
#[tauri::command]
pub async fn download_via_viewer(
    app: tauri::AppHandle,
    account: String,
    file_id: String,
    name: String,
    dest_dir: String,
    rel_dir: String,
    state: State<'_, AppState>,
) -> AppResult<ViewerDownload> {
    let viewer_url = drive_preview_url(&file_id)?;
    if dest_dir.trim().is_empty() {
        return Err(AppError::Other("Hãy chọn thư mục lưu trước khi tải".into()));
    }
    if state.db.has_active_job(&file_id, &dest_dir)? {
        return Err(AppError::Other(
            "File này đã có trong hàng đợi tải (hoặc đang tải dở)".into(),
        ));
    }

    let profile_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Other(format!("không lấy được thư mục dữ liệu app: {e}")))?
        .join("chrome-profile");
    let (quality, url) = crate::viewer::capture_stream(
        &profile_dir,
        &viewer_url,
        Duration::from_secs(180),
    )
    .await?;
    let size = state.drive.probe_stream(&url).await?;

    let base = rel_base(&PathBuf::from(&dest_dir), &rel_dir);
    std::fs::create_dir_all(&base)?;
    let file_name = viewer_filename(&name);
    let dest = pick_dest(&state.db, &base, &file_name, size)?;
    let settings = state.db.settings()?;
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        account,
        file_id,
        name: file_name,
        size,
        md5: None,
        dest_path: dest.to_string_lossy().into_owned(),
        chunk_size: settings.chunk_size_mb as u64 * 1024 * 1024,
        downloaded: 0,
        status: JobStatus::Queued,
        error: None,
        stream_url: Some(url),
    };
    state.db.insert_job(&job)?;
    state.downloader.pump();
    Ok(ViewerDownload { job, quality })
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppResult<Settings> {
    state.db.settings()
}

#[tauri::command]
pub fn set_settings(settings: Settings, state: State<'_, AppState>) -> AppResult<()> {
    state.db.save_settings(&settings.clamped())?;
    // Có thể đã tăng số video tải cùng lúc
    state.downloader.pump();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{drive_preview_url, rel_base, viewer_filename};
    use std::path::Path;

    #[test]
    fn rel_base_folds_non_empty_segments() {
        let base = Path::new("/tmp/dest");
        assert_eq!(rel_base(base, ""), base);
        assert_eq!(rel_base(base, "Bai giang"), base.join("Bai giang"));
        assert_eq!(rel_base(base, "A//B/"), base.join("A").join("B"));
        assert_eq!(rel_base(base, "  "), base.join("  ")); // chỉ segment Rỗng mới lọc — giữ nguyên ngữ nghĩa dòng 118 cũ
    }

    #[test]
    fn builds_preview_url_for_valid_id() {
        assert_eq!(
            drive_preview_url("AbC123_-xyz").unwrap(),
            "https://drive.google.com/file/d/AbC123_-xyz/view"
        );
    }

    #[test]
    fn rejects_ids_that_could_change_the_url() {
        for bad in [
            "",
            "../x",
            "id?x=1",
            "id#frag",
            "id/path",
            "id with space",
            "https://evil.test",
        ] {
            assert!(drive_preview_url(bad).is_err(), "phải từ chối: {bad:?}");
        }
    }

    #[test]
    fn viewer_filename_uses_mp4_extension() {
        assert_eq!(viewer_filename("Bài giảng 01.mp4"), "Bài giảng 01.mp4");
        assert_eq!(viewer_filename("Bài giảng 01.mkv"), "Bài giảng 01.mp4");
        assert_eq!(viewer_filename("Video không đuôi"), "Video không đuôi.mp4");
        assert_eq!(viewer_filename("a/b:c"), "a_b_c.mp4");
    }
}
