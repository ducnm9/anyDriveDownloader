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
use crate::playback::PlaybackStream;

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
    warnings: Vec<String>,
}

/// File bị bỏ qua khi enqueue, kèm lý do tiếng Việt.
#[derive(Serialize)]
pub struct SkippedFile {
    pub name: String,
    pub reason: String,
}

#[derive(Serialize)]
pub struct EnqueueResult {
    pub jobs: Vec<Job>,
    pub skipped: Vec<SkippedFile>,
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
    let all: Vec<&str> = text
        .split_whitespace()
        .filter(|l| !l.is_empty())
        .filter(|l| seen.insert(*l))
        .collect();
    let mut warnings = Vec::new();
    if all.len() > MAX_LINKS {
        warnings.push(format!(
            "Đã giới hạn {MAX_LINKS} link trong {} link dán vào.",
            all.len()
        ));
    }
    let links: Vec<&str> = all.into_iter().take(MAX_LINKS).collect();

    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut seen_ids = HashSet::new();
    for link in links {
        let Some(id) = extract_id(link) else {
            errors.push(LinkError { link: link.into(), message: "Không phải link Google Drive".into() });
            continue;
        };
        match state.drive.resolve(&account, &id).await {
            Ok(outcome) => {
                files.extend(outcome.files.into_iter().filter(|f| seen_ids.insert(f.id.clone())));
                warnings.extend(outcome.warnings.into_iter().map(|w| format!("“{link}”: {w}")));
            }
            // Hết phiên thì dừng luôn, báo lỗi cho cả lượt
            Err(e @ AppError::NotLoggedIn(_)) | Err(e @ AppError::MissingClient) => return Err(e),
            Err(e) => errors.push(LinkError { link: link.into(), message: e.to_string() }),
        }
    }
    Ok(ResolveResult { files, errors, warnings })
}

#[tauri::command]
pub fn enqueue(
    account: String,
    files: Vec<DriveFile>,
    dest_dir: String,
    state: State<'_, AppState>,
) -> AppResult<EnqueueResult> {
    let settings = state.db.settings()?;
    let chunk_size = settings.chunk_size_mb as u64 * 1024 * 1024;
    let base = PathBuf::from(&dest_dir);
    let (jobs, skipped) = build_jobs(&state.db, &account, files, &base, chunk_size)?;
    state.downloader.pump();
    Ok(EnqueueResult { jobs, skipped })
}

/// Thân hàm enqueue tách ra để test không cần Tauri runtime: lọc, chống trùng,
/// chọn đích; file bị bỏ qua trả kèm lý do thay vì im lặng.
fn build_jobs(
    db: &Db,
    account: &str,
    files: Vec<DriveFile>,
    base: &Path,
    chunk_size: u64,
) -> AppResult<(Vec<Job>, Vec<SkippedFile>)> {
    let base_prefix = base.to_string_lossy().into_owned();
    let mut created = Vec::new();
    let mut skipped = Vec::new();

    for f in files.into_iter().filter(|f| f.can_download) {
        let name = sanitize_name(&f.name);
        let Some(size) = f.size else {
            skipped.push(SkippedFile { name, reason: "Không có dung lượng".into() });
            continue;
        };
        if db.has_active_job(&f.id, &base_prefix)? {
            skipped.push(SkippedFile { name, reason: "Đã có trong hàng đợi".into() });
            continue;
        }
        let dir = rel_base(base, &f.rel_dir);
        let dest = pick_dest(db, &dir, &name, size)?;
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            account: account.to_string(),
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
        db.insert_job(&job)?;
        created.push(job);
    }
    Ok((created, skipped))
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
/// Lọc cả `.`/`..` — `rel_dir` đi từ command arg (IPC), không tin (`..` thoát khỏi dest_dir).
fn rel_base(base: &Path, rel_dir: &str) -> PathBuf {
    rel_dir
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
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
    state.db.clear_finished()?;
    state.downloader.update_tray();
    Ok(())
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
    finish_job(
        &state, &account, &file_id, &name, &dest_dir, &rel_dir, size, url, &quality,
    )
}

/// Dựng job từ stream URL đã có — dùng chung cho cả 3 tầng của download_file_smart.
#[allow(clippy::too_many_arguments)]
fn finish_job(
    state: &AppState,
    account: &str,
    file_id: &str,
    name: &str,
    dest_dir: &str,
    rel_dir: &str,
    size: u64,
    url: String,
    quality: &str,
) -> AppResult<ViewerDownload> {
    let base = rel_base(&PathBuf::from(dest_dir), rel_dir);
    std::fs::create_dir_all(&base)?;
    let file_name = viewer_filename(name);
    let dest = pick_dest(state.db.as_ref(), &base, &file_name, size)?;
    let settings = state.db.settings()?;
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        account: account.into(),
        file_id: file_id.into(),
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
    Ok(ViewerDownload {
        job,
        quality: quality.into(),
    })
}

/// Chọn luồng từ response /playback: progressive (filemuxed) trước —
/// adaptive chỉ có video thuần, tải một mình sẽ mất tiếng.
async fn job_from_streams(
    state: &AppState,
    account: &str,
    file_id: &str,
    name: &str,
    dest_dir: &str,
    rel_dir: &str,
    streams: Vec<PlaybackStream>,
) -> AppResult<ViewerDownload> {
    let stream = streams
        .iter()
        .find(|s| s.progressive)
        .or(streams.first())
        .expect("parse_streams không trả về danh sách rỗng");
    let size = match stream.content_length {
        Some(n) => n,
        None => state.drive.probe_stream(&stream.url).await?,
    };
    finish_job(
        state,
        account,
        file_id,
        name,
        dest_dir,
        rel_dir,
        size,
        stream.url.clone(),
        &format!("{}p", stream.height),
    )
}

/// Tải video chỉ-xem theo 3 tầng, tầng nào được thì dừng:
/// 1. Gọi thẳng endpoint `/playback` (video public — không cần trình duyệt).
/// 2. Kèm cookie web-login export từ profile Chrome của app.
/// 3. CDP: mở Chrome, tự phát, bắt phản hồi `/playback` (hành vi cũ).
#[tauri::command]
pub async fn download_file_smart(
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

    // Tier 1: endpoint /playback trực tiếp, không cookie
    if let Ok(streams) =
        crate::playback::fetch_playback(&state.drive.http(), &file_id, None, None).await
    {
        tracing::info!(tier = 1, file_id = %file_id, "viewer tier");
        return job_from_streams(&state, &account, &file_id, &name, &dest_dir, &rel_dir, streams).await;
    }

    // Tier 2: cookie web-login từ profile Chrome (video share trong account)
    if let Ok(cookie) = crate::viewer::export_cookies(&profile_dir).await {
        if !cookie.is_empty() {
            if let Ok(streams) = crate::playback::fetch_playback(
                &state.drive.http(),
                &file_id,
                None,
                Some(&cookie),
            )
            .await
            {
                tracing::info!(tier = 2, file_id = %file_id, "viewer tier");
                return job_from_streams(&state, &account, &file_id, &name, &dest_dir, &rel_dir, streams).await;
            }
        }
    }

    // Tier 3: CDP — mở Chrome, video tự phát, bắt phản hồi /playback
    tracing::info!(tier = 3, file_id = %file_id, "viewer tier");
    let (quality, url) = crate::viewer::capture_stream(
        &profile_dir,
        &viewer_url,
        Duration::from_secs(180),
    )
    .await?;
    let size = state.drive.probe_stream(&url).await?;
    finish_job(
        &state, &account, &file_id, &name, &dest_dir, &rel_dir, size, url, &quality,
    )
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
    use super::{drive_preview_url, build_jobs, rel_base, viewer_filename};
    use crate::db::{Db, Job, JobStatus};
    use crate::drive::DriveFile;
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
    fn rel_base_blocks_traversal() {
        let base = Path::new("/tmp/dest");
        assert_eq!(rel_base(base, "../../x"), base.join("x")); // .. bị lọc, không thoát ra ngoài
        assert_eq!(rel_base(base, "a/../../b"), base.join("a").join("b"));
        assert_eq!(rel_base(base, "a/./b"), base.join("a").join("b"));
    }

    #[test]
    fn build_jobs_reports_skipped() {
        let dir = std::env::temp_dir().join(format!("dlbuild-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("app.db")).unwrap();
        db.insert_job(&Job {
            id: "j-active".into(),
            account: "a@b.c".into(),
            file_id: "file-active".into(),
            name: "active.mp4".into(),
            size: 5,
            md5: None,
            dest_path: "/dest/active.mp4".into(),
            chunk_size: 1024,
            downloaded: 0,
            status: JobStatus::Queued,
            error: None,
            stream_url: None,
        })
        .unwrap();

        let mk = |id: &str, name: &str, size: Option<u64>| DriveFile {
            id: id.into(),
            name: name.into(),
            mime_type: "video/mp4".into(),
            size,
            md5_checksum: None,
            can_download: true,
            rel_dir: "A".into(),
        };
        let files = vec![
            mk("file-ok", "video.mp4", Some(10)),
            mk("file-nosize", "no-size.mp4", None),
            mk("file-active", "active.mp4", Some(5)),
        ];

        let (jobs, skipped) = build_jobs(&db, "a@b.c", files, Path::new("/dest"), 1024).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].dest_path, "/dest/A/video.mp4");
        assert_eq!(skipped.len(), 2); // 1 NoSize + 1 InQueue, đúng reason tiếng Việt
        assert_eq!(skipped[0].name, "no-size.mp4");
        assert_eq!(skipped[0].reason, "Không có dung lượng");
        assert_eq!(skipped[1].name, "active.mp4");
        assert_eq!(skipped[1].reason, "Đã có trong hàng đợi");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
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
