//! SQLite lưu tài khoản, hàng đợi tải, các khúc đã tải xong (để resume) và cài đặt.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Downloading,
    Verifying,
    Paused,
    Done,
    Skipped,
    Error,
}

impl JobStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Skipped => "skipped",
            Self::Error => "error",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "queued" => Self::Queued,
            "downloading" => Self::Downloading,
            "verifying" => Self::Verifying,
            "paused" => Self::Paused,
            "done" => Self::Done,
            "skipped" => Self::Skipped,
            _ => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub account: String,
    pub file_id: String,
    pub name: String,
    pub size: u64,
    pub md5: Option<String>,
    pub dest_path: String,
    #[serde(skip)]
    pub chunk_size: u64,
    pub downloaded: u64,
    pub status: JobStatus,
    pub error: Option<String>,
    /// URL stream đã bắt từ trình xem Drive (chỉ có với video tải qua Chrome/CDP).
    /// Không gửi ra frontend và không ghi log vì đây là URL có chữ ký, sẽ hết hạn.
    #[serde(skip)]
    pub stream_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub max_concurrent_files: u32,
    pub connections_per_file: u32,
    pub chunk_size_mb: u32,
    pub last_dest_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_concurrent_files: 2,
            connections_per_file: 4,
            chunk_size_mb: 16,
            last_dest_dir: None,
        }
    }
}

impl Settings {
    pub fn clamped(mut self) -> Self {
        self.max_concurrent_files = self.max_concurrent_files.clamp(1, 8);
        self.connections_per_file = self.connections_per_file.clamp(1, 16);
        self.chunk_size_mb = self.chunk_size_mb.clamp(1, 256);
        self
    }
}

pub struct Db {
    conn: Mutex<Connection>,
}

const JOB_COLS: &str =
    "id, account, file_id, name, size, md5, dest_path, chunk_size, downloaded, status, error, stream_url";

fn row_to_job(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: r.get(0)?,
        account: r.get(1)?,
        file_id: r.get(2)?,
        name: r.get(3)?,
        size: r.get::<_, i64>(4)? as u64,
        md5: r.get(5)?,
        dest_path: r.get(6)?,
        chunk_size: r.get::<_, i64>(7)? as u64,
        downloaded: r.get::<_, i64>(8)? as u64,
        status: JobStatus::parse(&r.get::<_, String>(9)?),
        error: r.get(10)?,
        stream_url: r.get(11)?,
    })
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS accounts (
                 email TEXT PRIMARY KEY,
                 added_at INTEGER NOT NULL DEFAULT (unixepoch())
             );
             CREATE TABLE IF NOT EXISTS jobs (
                 id TEXT PRIMARY KEY,
                 account TEXT NOT NULL,
                 file_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 size INTEGER NOT NULL,
                 md5 TEXT,
                 dest_path TEXT NOT NULL,
                 chunk_size INTEGER NOT NULL,
                 downloaded INTEGER NOT NULL DEFAULT 0,
                 status TEXT NOT NULL,
                 error TEXT,
                 stream_url TEXT,
                 created_at INTEGER NOT NULL DEFAULT (unixepoch())
             );
             CREATE TABLE IF NOT EXISTS chunks (
                 job_id TEXT NOT NULL,
                 idx INTEGER NOT NULL,
                 PRIMARY KEY (job_id, idx)
             );
             CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             -- Việc đang dở khi app tắt: đưa về hàng đợi
             UPDATE jobs SET status = 'queued' WHERE status IN ('downloading', 'verifying');",
        )?;
        // Nâng cấp CSDL cũ đã tạo trước khi có cột stream_url
        let has_stream_url: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name = 'stream_url'",
            [],
            |r| r.get(0),
        )?;
        if has_stream_url == 0 {
            conn.execute("ALTER TABLE jobs ADD COLUMN stream_url TEXT", [])?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().expect("db mutex poisoned")
    }

    // ---- tài khoản ----

    pub fn add_account(&self, email: &str) -> AppResult<()> {
        self.conn()
            .execute("INSERT OR IGNORE INTO accounts (email) VALUES (?1)", [email])?;
        Ok(())
    }

    pub fn remove_account(&self, email: &str) -> AppResult<()> {
        self.conn().execute("DELETE FROM accounts WHERE email = ?1", [email])?;
        Ok(())
    }

    pub fn accounts(&self) -> AppResult<Vec<String>> {
        let conn = self.conn();
        let mut st = conn.prepare("SELECT email FROM accounts ORDER BY added_at")?;
        let rows = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    // ---- công việc ----

    pub fn insert_job(&self, j: &Job) -> AppResult<()> {
        self.conn().execute(
            &format!("INSERT INTO jobs ({JOB_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"),
            params![
                j.id,
                j.account,
                j.file_id,
                j.name,
                j.size as i64,
                j.md5,
                j.dest_path,
                j.chunk_size as i64,
                j.downloaded as i64,
                j.status.as_str(),
                j.error,
                j.stream_url
            ],
        )?;
        Ok(())
    }

    pub fn job(&self, id: &str) -> AppResult<Option<Job>> {
        Ok(self
            .conn()
            .query_row(&format!("SELECT {JOB_COLS} FROM jobs WHERE id = ?1"), [id], row_to_job)
            .optional()?)
    }

    pub fn jobs(&self) -> AppResult<Vec<Job>> {
        self.jobs_where("1 = 1")
    }

    pub fn queued_jobs(&self) -> AppResult<Vec<Job>> {
        self.jobs_where("status = 'queued'")
    }

    fn jobs_where(&self, cond: &str) -> AppResult<Vec<Job>> {
        let conn = self.conn();
        let mut st = conn.prepare(&format!(
            "SELECT {JOB_COLS} FROM jobs WHERE {cond} ORDER BY created_at, rowid"
        ))?;
        let rows = st.query_map([], row_to_job)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Có công việc chưa xong cho cùng file + đích không (tránh thêm trùng)
    pub fn has_active_job(&self, file_id: &str, dest_dir_prefix: &str) -> AppResult<bool> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM jobs WHERE file_id = ?1 AND dest_path LIKE ?2 || '%'
               AND status NOT IN ('done', 'skipped')",
            params![file_id, dest_dir_prefix],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn dest_in_use(&self, dest: &str) -> AppResult<bool> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM jobs WHERE lower(dest_path) = lower(?1) AND status NOT IN ('done', 'skipped')",
            [dest],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn set_status(&self, id: &str, status: JobStatus, error: Option<&str>) -> AppResult<()> {
        self.conn().execute(
            "UPDATE jobs SET status = ?2, error = ?3 WHERE id = ?1",
            params![id, status.as_str(), error],
        )?;
        Ok(())
    }

    pub fn set_downloaded(&self, id: &str, downloaded: u64) -> AppResult<()> {
        self.conn().execute(
            "UPDATE jobs SET downloaded = ?2 WHERE id = ?1",
            params![id, downloaded as i64],
        )?;
        Ok(())
    }

    pub fn delete_job(&self, id: &str) -> AppResult<()> {
        let conn = self.conn();
        conn.execute("DELETE FROM chunks WHERE job_id = ?1", [id])?;
        conn.execute("DELETE FROM jobs WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn clear_finished(&self) -> AppResult<()> {
        self.conn()
            .execute("DELETE FROM jobs WHERE status IN ('done', 'skipped')", [])?;
        Ok(())
    }

    // ---- khúc đã tải (resume) ----

    pub fn done_chunks(&self, job_id: &str) -> AppResult<HashSet<u64>> {
        let conn = self.conn();
        let mut st = conn.prepare("SELECT idx FROM chunks WHERE job_id = ?1")?;
        let rows = st
            .query_map([job_id], |r| r.get::<_, i64>(0).map(|v| v as u64))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub fn mark_chunk(&self, job_id: &str, idx: u64) -> AppResult<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO chunks (job_id, idx) VALUES (?1, ?2)",
            params![job_id, idx as i64],
        )?;
        Ok(())
    }

    pub fn clear_chunks(&self, job_id: &str) -> AppResult<()> {
        self.conn().execute("DELETE FROM chunks WHERE job_id = ?1", [job_id])?;
        Ok(())
    }

    // ---- cài đặt ----

    pub fn settings(&self) -> AppResult<Settings> {
        let raw: Option<String> = self
            .conn()
            .query_row("SELECT value FROM kv WHERE key = 'settings'", [], |r| r.get(0))
            .optional()?;
        Ok(raw
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default()
            .clamped())
    }

    pub fn save_settings(&self, s: &Settings) -> AppResult<()> {
        let json = serde_json::to_string(s).map_err(|e| crate::error::AppError::Other(e.to_string()))?;
        self.conn().execute(
            "INSERT INTO kv (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [json],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dest_in_use_is_case_insensitive() {
        let dir = std::env::temp_dir().join(format!("downloaddrive-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("app.db")).unwrap();
        db.insert_job(&Job {
            id: "j-case".into(),
            account: "a@b.c".into(),
            file_id: "f-case".into(),
            name: "a.MP4".into(),
            size: 1,
            md5: None,
            dest_path: "/x/a.MP4".into(),
            chunk_size: 1024,
            downloaded: 0,
            status: JobStatus::Queued,
            error: None,
            stream_url: None,
        })
        .unwrap();
        assert!(db.dest_in_use("/x/a.mp4").unwrap());
        assert!(db.dest_in_use("/x/a.MP4").unwrap());
        assert!(!db.dest_in_use("/x/b.mp4").unwrap());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_old_jobs_table_and_stores_stream_url() {
        let dir = std::env::temp_dir().join(format!("downloaddrive-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.db");
        {
            // CSDL kiểu cũ: bảng jobs chưa có cột stream_url
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE jobs (
                    id TEXT PRIMARY KEY, account TEXT NOT NULL, file_id TEXT NOT NULL,
                    name TEXT NOT NULL, size INTEGER NOT NULL, md5 TEXT,
                    dest_path TEXT NOT NULL, chunk_size INTEGER NOT NULL,
                    downloaded INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL,
                    error TEXT, created_at INTEGER NOT NULL DEFAULT (unixepoch())
                );",
            )
            .unwrap();
        }

        let db = Db::open(&path).unwrap();
        let job = Job {
            id: "job-1".into(),
            account: "a@example.com".into(),
            file_id: "file-1".into(),
            name: "video.mp4".into(),
            size: 1234,
            md5: None,
            dest_path: "/tmp/video.mp4".into(),
            chunk_size: 1024,
            downloaded: 0,
            status: JobStatus::Queued,
            error: None,
            stream_url: Some("https://redirector.googlevideo.com/videoplayback?x=1".into()),
        };
        db.insert_job(&job).unwrap();
        let loaded = db.job("job-1").unwrap().unwrap();
        assert_eq!(
            loaded.stream_url.as_deref(),
            Some("https://redirector.googlevideo.com/videoplayback?x=1")
        );
        assert_eq!(db.queued_jobs().unwrap().len(), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
