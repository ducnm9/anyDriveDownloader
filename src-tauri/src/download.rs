//! Hàng đợi tải: tải song song theo khúc (HTTP Range), resume, thử lại, kiểm tra MD5.

use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{stream, StreamExt, TryStreamExt};
use md5::{Digest, Md5};
use rand::Rng;
use serde::Serialize;
use tauri::{tray::TrayIcon, AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::db::{Db, Job, JobStatus};
use crate::drive::DriveClient;
use crate::error::{AppError, AppResult};

const MAX_RETRIES: u32 = 5;
/// MD5 lệch: tối đa N lượt thử (lần đầu + 1 lần tải lại từ đầu)
const MAX_MD5_ATTEMPTS: u32 = 2;
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress<'a> {
    id: &'a str,
    downloaded: u64,
    total: u64,
    speed: u64,
    status: JobStatus,
    error: Option<&'a str>,
}

enum Outcome {
    Done,
    Skipped,
}

/// Reporter sống đến khi `run` kết thúc — cancel tại mọi exit path.
/// Không có guard, các `?` giữa vòng retry (done_chunks, md5, clear_chunks)
/// return mà không cancel → task zombie tiếp tục emit status Downloading
/// đè lên Done/Error/Skipped trên UI.
struct ReporterGuard(CancellationToken);

impl Drop for ReporterGuard {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub struct Downloader {
    app: AppHandle,
    db: Arc<Db>,
    drive: Arc<DriveClient>,
    running: Mutex<HashMap<String, CancellationToken>>,
    tray: Mutex<Option<TrayIcon>>,
}

impl Downloader {
    pub fn new(app: AppHandle, db: Arc<Db>, drive: Arc<DriveClient>) -> Arc<Self> {
        Arc::new(Self { app, db, drive, running: Mutex::new(HashMap::new()), tray: Mutex::new(None) })
    }

    /// lib.rs gọi sau khi build tray để update_tray có handle.
    pub fn set_tray(&self, tray: TrayIcon) {
        *self.tray.lock().unwrap() = Some(tray);
    }

    /// Khởi chạy các job đang chờ, trong giới hạn số video tải cùng lúc.
    pub fn pump(self: &Arc<Self>) {
        let max = match self.db.settings() {
            Ok(s) => s.max_concurrent_files as usize,
            Err(e) => return tracing::error!("đọc cài đặt: {e}"),
        };
        let queued = match self.db.queued_jobs() {
            Ok(q) => q,
            Err(e) => return tracing::error!("đọc hàng đợi: {e}"),
        };
        let mut running = self.running.lock().unwrap();
        for job in queued {
            if running.len() >= max {
                break;
            }
            if running.contains_key(&job.id) {
                continue;
            }
            let token = CancellationToken::new();
            running.insert(job.id.clone(), token.clone());
            let this = Arc::clone(self);
            tauri::async_runtime::spawn(async move { this.run(job, token).await });
        }
    }

    pub fn pause(self: &Arc<Self>, id: &str) -> AppResult<()> {
        self.db.set_status(id, JobStatus::Paused, None)?;
        if let Some(t) = self.running.lock().unwrap().get(id) {
            t.cancel();
        }
        self.emit_status(id, JobStatus::Paused, None);
        self.update_tray();
        Ok(())
    }

    pub fn resume(self: &Arc<Self>, id: &str) -> AppResult<()> {
        self.db.set_status(id, JobStatus::Queued, None)?;
        self.emit_status(id, JobStatus::Queued, None);
        self.pump();
        self.update_tray();
        Ok(())
    }

    /// Tạm dừng mọi job đang tải/đang chờ. Trả về số job đã đổi trạng thái.
    pub fn pause_all(self: &Arc<Self>) -> AppResult<usize> {
        let mut n = 0;
        for job in self.db.jobs()? {
            if matches!(job.status, JobStatus::Downloading | JobStatus::Queued) {
                self.db.set_status(&job.id, JobStatus::Paused, None)?;
                if let Some(t) = self.running.lock().unwrap().get(&job.id) {
                    t.cancel();
                }
                self.emit_status(&job.id, JobStatus::Paused, None);
                n += 1;
            }
        }
        self.update_tray();
        Ok(n)
    }

    /// Tiếp tục mọi job tạm dừng/lỗi. Trả về số job đã đổi trạng thái.
    pub fn resume_all(self: &Arc<Self>) -> AppResult<usize> {
        let mut n = 0;
        for job in self.db.jobs()? {
            if matches!(job.status, JobStatus::Paused | JobStatus::Error) {
                self.db.set_status(&job.id, JobStatus::Queued, None)?;
                self.emit_status(&job.id, JobStatus::Queued, None);
                n += 1;
            }
        }
        self.pump();
        self.update_tray();
        Ok(n)
    }

    /// Cập nhật tooltip tray từ trạng thái hàng đợi.
    pub fn update_tray(&self) {
        let text = match self.db.jobs() {
            Ok(jobs) => {
                let active = jobs
                    .iter()
                    .filter(|j| matches!(j.status, JobStatus::Downloading | JobStatus::Queued))
                    .count();
                let errors = jobs.iter().filter(|j| j.status == JobStatus::Error).count();
                match (active, errors) {
                    (0, 0) => String::new(),
                    (a, 0) => format!("{a} đang tải"),
                    (a, e) => format!("{a} đang tải · {e} lỗi"),
                }
            }
            Err(_) => return,
        };
        if let Some(h) = self.tray.lock().unwrap().as_ref() {
            let _ = h.set_tooltip(Some(&text));
        }
    }

    pub fn remove(self: &Arc<Self>, id: &str) -> AppResult<()> {
        if let Some(t) = self.running.lock().unwrap().get(id) {
            t.cancel();
        }
        if let Some(job) = self.db.job(id)? {
            if !matches!(job.status, JobStatus::Done | JobStatus::Skipped) {
                let _ = std::fs::remove_file(part_path(Path::new(&job.dest_path)));
            }
        }
        self.db.delete_job(id)?;
        self.update_tray();
        Ok(())
    }

    async fn run(self: Arc<Self>, job: Job, token: CancellationToken) {
        let id = job.id.clone();
        let _ = self.db.set_status(&id, JobStatus::Downloading, None);
        self.emit_status(&id, JobStatus::Downloading, None);

        let result = self.download(&job, &token).await;

        // Khi bị huỷ (tạm dừng / xoá), trạng thái đã được ghi bởi pause/remove
        if !token.is_cancelled() {
            match result {
                Ok(Outcome::Done) => self.finish(&job, JobStatus::Done, None),
                Ok(Outcome::Skipped) => self.finish(&job, JobStatus::Skipped, None),
                Err(e) => {
                    tracing::warn!(job = %id, "tải lỗi: {e}");
                    self.finish(&job, JobStatus::Error, Some(&e.to_string()));
                }
            }
        }

        self.running.lock().unwrap().remove(&id);
        self.pump();
    }

    fn finish(&self, job: &Job, status: JobStatus, error: Option<&str>) {
        let _ = self.db.set_status(&job.id, status, error);
        if status == JobStatus::Done || status == JobStatus::Skipped {
            let _ = self.db.set_downloaded(&job.id, job.size);
            let _ = self.db.clear_chunks(&job.id);
        }
        let downloaded = if error.is_none() { job.size } else { self.db.job(&job.id).ok().flatten().map_or(0, |j| j.downloaded) };
        let _ = self.app.emit(
            "job-progress",
            Progress { id: &job.id, downloaded, total: job.size, speed: 0, status, error },
        );
        // OS notification: Done + Error (Skipped là "đã có sẵn" — im lặng)
        let body = match status {
            JobStatus::Done => Some(format!("Tải xong: {}", job.name)),
            JobStatus::Error => Some(format!("Lỗi: {} — {}", job.name, error.unwrap_or("?"))),
            _ => None,
        };
        if let Some(body) = body {
            let _ = self
                .app
                .notification()
                .builder()
                .title("Drive Downloader")
                .body(body)
                .show();
        }
        self.update_tray();
    }

    fn emit_status(&self, id: &str, status: JobStatus, error: Option<&str>) {
        if let Ok(Some(j)) = self.db.job(id) {
            let _ = self.app.emit(
                "job-progress",
                Progress { id, downloaded: j.downloaded, total: j.size, speed: 0, status, error },
            );
        }
    }

    async fn download(&self, job: &Job, token: &CancellationToken) -> AppResult<Outcome> {
        let dest = PathBuf::from(&job.dest_path);
        let part = part_path(&dest);

        // File đích đã có đúng dung lượng → coi như đã tải
        if let Ok(meta) = tokio::fs::metadata(&dest).await {
            if meta.len() == job.size {
                return Ok(Outcome::Skipped);
            }
        }
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let settings = self.db.settings()?;
        let chunk = job.chunk_size.max(1);
        let total_chunks = job.size.div_ceil(chunk);

        // Nếu file .part mất (người dùng xoá) thì tải lại từ đầu
        let part_exists = tokio::fs::try_exists(&part).await.unwrap_or(false);
        if !part_exists {
            self.db.clear_chunks(&job.id)?;
        }
        let file = tokio::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part).await?;
        file.set_len(job.size).await?;
        drop(file);

        // Reporter trải cả vòng retry — đọc counter qua Arc
        let counter = Arc::new(AtomicU64::new(0));
        let reporter = {
            let counter = Arc::clone(&counter);
            let app = self.app.clone();
            let db = Arc::clone(&self.db);
            let id = job.id.clone();
            let total = job.size;
            let stop = token.child_token();
            let reporter_stop = stop.clone();
            let handle = tauri::async_runtime::spawn(async move {
                let mut last = counter.load(Ordering::Relaxed);
                let mut last_t = Instant::now();
                let mut speed = 0f64;
                loop {
                    tokio::select! {
                        _ = reporter_stop.cancelled() => break,
                        _ = tokio::time::sleep(PROGRESS_EVERY) => {}
                    }
                    let now = counter.load(Ordering::Relaxed);
                    let dt = last_t.elapsed().as_secs_f64().max(0.001);
                    let inst = now.saturating_sub(last) as f64 / dt;
                    speed = if speed == 0.0 { inst } else { speed * 0.7 + inst * 0.3 };
                    last = now;
                    last_t = Instant::now();
                    let _ = db.set_downloaded(&id, now);
                    let _ = app.emit(
                        "job-progress",
                        Progress { id: &id, downloaded: now, total, speed: speed as u64, status: JobStatus::Downloading, error: None },
                    );
                }
            });
            (stop, handle)
        };
        let mut reporter_handle = Some(reporter.1);
        let _reporter_guard = ReporterGuard(reporter.0.clone());

        for attempt in 0..MAX_MD5_ATTEMPTS {
            let done = self.db.done_chunks(&job.id)?;
            let chunk_len = |i: u64| (job.size - i * chunk).min(chunk);
            let already: u64 = done.iter().map(|&i| chunk_len(i)).sum();
            counter.store(already, Ordering::Relaxed);
            let pending: Vec<u64> = (0..total_chunks).filter(|i| !done.contains(i)).collect();

            let result = stream::iter(pending)
                .map(|idx| {
                    let counter = Arc::clone(&counter);
                    let part = part.clone();
                    async move {
                        let start = idx * chunk;
                        let end = start + chunk_len(idx) - 1;
                        self.fetch_chunk_with_retry(job, &part, start, end, &counter, token).await?;
                        self.db.mark_chunk(&job.id, idx)
                    }
                })
                .buffer_unordered(settings.connections_per_file as usize)
                .try_collect::<Vec<()>>()
                .await;

            if result.is_err() || token.is_cancelled() {
                reporter.0.cancel();
                if let Some(h) = reporter_handle.take() {
                    let _ = h.await;
                }
                let _ = self.db.set_downloaded(&job.id, counter.load(Ordering::Relaxed));
                result?;
                if token.is_cancelled() {
                    return Err(AppError::Cancelled);
                }
            }

            // Kiểm tra MD5 (Drive trả md5Checksum cho file nhị phân)
            let mismatch = if let Some(expected) = &job.md5 {
                let _ = self.db.set_status(&job.id, JobStatus::Verifying, None);
                self.emit_status(&job.id, JobStatus::Verifying, None);
                let path = part.clone();
                let actual = tokio::task::spawn_blocking(move || md5_file(&path))
                    .await
                    .map_err(|e| AppError::Other(e.to_string()))??;
                !actual.eq_ignore_ascii_case(expected)
            } else {
                false
            };

            if mismatch {
                // shortcut: không xoá .part — clear_chunks khiến mọi khúc tải lại,
                // fetch_chunk mở + ghi đè tại chỗ nên file được phủ trọn.
                if checksum_retry_allowed(attempt, MAX_MD5_ATTEMPTS) {
                    tracing::warn!(job = %job.id, attempt, "MD5 lệch — tải lại từ đầu");
                    self.db.clear_chunks(&job.id)?;
                    continue;
                }
                reporter.0.cancel();
                if let Some(h) = reporter_handle.take() {
                    let _ = h.await;
                }
                let _ = self.db.set_downloaded(&job.id, counter.load(Ordering::Relaxed));
                return Err(AppError::ChecksumMismatch);
            }
            break;
        }

        reporter.0.cancel();
        if let Some(h) = reporter_handle.take() {
            let _ = h.await;
        }
        let _ = self.db.set_downloaded(&job.id, counter.load(Ordering::Relaxed));

        tokio::fs::rename(&part, &dest).await?;
        Ok(Outcome::Done)
    }

    async fn fetch_chunk_with_retry(
        &self,
        job: &Job,
        part: &Path,
        start: u64,
        end: u64,
        counter: &AtomicU64,
        token: &CancellationToken,
    ) -> AppResult<()> {
        let mut attempt = 0;
        loop {
            let mut written = 0u64;
            match self.fetch_chunk(job, part, start, end, counter, &mut written, token).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    // Trả lại phần đã cộng vào tiến độ của lần thử hỏng
                    counter.fetch_sub(written, Ordering::Relaxed);
                    attempt += 1;
                    if token.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }
                    if !e.is_retryable() || attempt > MAX_RETRIES {
                        return Err(e);
                    }
                    let retry_after = match &e {
                        AppError::Drive { retry_after, .. } => *retry_after,
                        _ => None,
                    };
                    let jitter = rand::thread_rng().gen_range(0..1000);
                    let wait = retry_delay(attempt, retry_after, jitter);
                    tracing::debug!(job = %job.id, start, attempt, "thử lại sau {wait:?}: {e}");
                    tokio::select! {
                        _ = token.cancelled() => return Err(AppError::Cancelled),
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_chunk(
        &self,
        job: &Job,
        part: &Path,
        start: u64,
        end: u64,
        counter: &AtomicU64,
        written: &mut u64,
        token: &CancellationToken,
    ) -> AppResult<()> {
        let resp = match &job.stream_url {
            Some(url) => self.drive.open_stream_range(url, start, end).await?,
            None => self.drive.open_range(&job.account, &job.file_id, start, end).await?,
        };
        let mut file = tokio::fs::OpenOptions::new().write(true).open(part).await?;
        file.seek(SeekFrom::Start(start)).await?;

        let expected = end - start + 1;
        let mut body = resp.bytes_stream();
        loop {
            let next = tokio::select! {
                _ = token.cancelled() => return Err(AppError::Cancelled),
                n = body.next() => n,
            };
            let Some(bytes) = next else { break };
            let bytes = bytes?;
            // Phòng trường hợp máy chủ trả nhiều hơn đoạn đã xin
            let take = (expected - *written).min(bytes.len() as u64) as usize;
            file.write_all(&bytes[..take]).await?;
            *written += take as u64;
            counter.fetch_add(take as u64, Ordering::Relaxed);
            if *written >= expected {
                break;
            }
        }
        file.flush().await?;
        if *written != expected {
            return Err(AppError::Other(format!("đoạn {start}-{end} bị thiếu dữ liệu")));
        }
        Ok(())
    }
}

pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

fn md5_file(path: &Path) -> AppResult<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Còn lượt tải lại khi MD5 lệch không? (attempt 0 của max 2 → còn)
pub fn checksum_retry_allowed(attempt: u32, max: u32) -> bool {
    attempt + 1 < max
}

/// Backoff mũ 2 có jitter; respect `Retry-After` của máy chủ (clamp 1–64s), trần 64s.
pub fn retry_delay(attempt: u32, retry_after_secs: Option<u64>, jitter_ms: u64) -> Duration {
    const CAP_MS: u64 = 64_000;
    let base_ms = match retry_after_secs {
        Some(s) => s.saturating_mul(1000).clamp(1_000, CAP_MS),
        None => (1u64 << (attempt - 1).min(5)) * 1000,
    };
    Duration::from_millis((base_ms + jitter_ms).min(CAP_MS))
}

#[cfg(test)]
mod tests {
    use super::{checksum_retry_allowed, retry_delay, MAX_MD5_ATTEMPTS};
    use std::time::Duration;

    #[test]
    fn checksum_retry_cap() {
        assert!(checksum_retry_allowed(0, 2));
        assert!(!checksum_retry_allowed(1, 2)); // attempt 1 là lần 2 → hết lượt
        assert_eq!(MAX_MD5_ATTEMPTS, 2);
    }

    #[test]
    fn reporter_guard_cancels_on_drop() {
        let parent = tokio_util::sync::CancellationToken::new();
        let token = parent.child_token();
        {
            let _guard = super::ReporterGuard(token.clone());
            assert!(!token.is_cancelled());
        }
        assert!(token.is_cancelled());
        assert!(!parent.is_cancelled()); // chỉ dừng reporter, không dừng job
    }

    #[test]
    fn retry_delay_rules() {
        assert_eq!(retry_delay(1, None, 0), Duration::from_secs(1));
        assert_eq!(retry_delay(3, None, 500), Duration::from_millis(4500)); // 2^2 + 0.5s
        assert_eq!(retry_delay(10, None, 0), Duration::from_secs(32)); // 1 << 5 — trần base
        assert_eq!(retry_delay(1, Some(30), 0), Duration::from_secs(30));
        assert_eq!(retry_delay(1, Some(3600), 0), Duration::from_secs(64)); // clamp
        assert_eq!(retry_delay(1, Some(0), 0), Duration::from_secs(1)); // clamp dưới
    }
}
