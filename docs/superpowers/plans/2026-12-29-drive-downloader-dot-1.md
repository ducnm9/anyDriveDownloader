# Drive Downloader — Đợt 1 cải tiến: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Đóng đợt 1 của report cải tiến: mirror cây thư mục nhất quán cả 2 engine, hết "im lặng bỏ qua", tự chữa lành (MD5, quota), chạy nền (tray + notification), ít bấm tay (auto-resolve), và batch tải video chỉ-xem qua direct playback endpoint với fallback CDP.

**Architecture:** Giữ nguyên kiến trúc hiện có (14 Tauri command bọc Drive API + CDP viewer, SQLite, Downloader chunked). Thêm: helper `rel_base` dùng chung 2 nhánh tải; `playback.rs` mới gọi trực tiếp JSON endpoint `/playback` (3 tầng: anonymous → cookie → CDP fallback); tray + notification từ Rust; frontend debounce auto-resolve + nút batch.

**Tech Stack:** Tauri 2 (Rust, edition 2021) + React 18 + TypeScript + Vite, pnpm; SQLite qua rusqlite (bundled); reqwest 0.12 (rustls); rand 0.8 (đã có).

**Spec:** `reports/Cải tiến trải nghiệm Drive Downloader.md` + 4 file notes trong `research_notes/Cải tiến trải nghiệm Drive Downloader/` (hien-trang-codebase, best-practices-tai-va-ux, prior-art-app-tai-drive, **lach-tai-view-only** — round 2, nguồn thiết kế T9/T10). Plan này thay thế mục "Roadmap đợt 1" của report; chi tiết endpoint/cookie/expire nằm trong lach-tai-view-only.md.

## Global Constraints

- Lệnh Rust test: `cargo test` chạy trong `src-tauri/`. Lệnh typecheck frontend: `pnpm build` (tsc -b && vite build) từ gốc repo. **Không có test framework JS** — task UI xác minh bằng `pnpm build` + checklist thủ công ghi trong từng task.
- Chuỗi UI + doc-comment tiếng Việt, theo_style hiện có. Serialize camelCase cho frontend (serde `rename_all = "camelCase"`), command arg camelCase → Rust snake_case tự chuyển.
- Dependency mới CHỈ: `tauri` feature `tray-icon`, `tauri-plugin-notification = "2"`, `tauri-plugin-window-state = "2"`. Không thêm gì khác (rand 0.8 đã có sẵn).
- `AppError::Drive` thêm field `reason: Option<String>` + `retry_after: Option<u64>` → grep mọi chỗ construct `AppError::Drive` và cập nhật đủ.
- Giá trị chốt: backoff trần **64s** (kèm jitter 0–1000ms, respect `Retry-After` clamp 1–64s); MD5 mismatch tối đa **2 lần thử**; sanitize stem tối đa **150 ký tự**; MAX_LINKS giữ **200**; pacing batch viewer **4s** giữa các file.
- Windows là nền tảng thứ cấp: reserved names, so sánh dest không phân biệt hoa thường, path sâu cộng dồn theo cây.
- Playback API key là public client key của yt-dlp (hardcode trong source họ) — đặt hằng số trong `playback.rs` kèm comment nguồn.
- Mỗi task: tự chứa, test được độc lập, commit riêng (`feat:`/`fix:` prefix, message tiếng Việt ngắn như commit đầu tiên của repo).
- Executors đọc spec + plan; notes lach-tai-view-only.md là nguồn chi tiết cho T9/T10 (endpoint, header, expire, cookie recipe) — plan chốt tên/signature, notes chốt giá trị API.

## Review Focus

Những input class spec implication mà test task không trực tiếp chạm — mỗi dòng kèm test ở task sở hữu:

1. `rel_dir` chứa segment rỗng / tên lạ đi qua `rel_base` phía viewer → không thoát khỏi `dest_dir`, không panic. *(Test: T1 `rel_base`)*
2. `403 userRateLimitExceeded` giữa chừng tải → chờ rồi thử lại, KHÔNG fail ngay; `Retry-After: 3600` → clamp 64s. *(Test: T4 `classify_403` + `retry_delay`)*
3. MD5 trượt 2 lần liên tiếp → job Error, KHÔNG lặp vô hạn. *(Test: T5 `checksum_retry_allowed`)*
4. Tên `CON.mp4` / stem 300 ký tự / 2 job `a.mp4` + `A.MP4` cùng batch → dest hợp lệ, không chồng nhau. *(Test: T3 sanitize + dest_in_use)*
5. User dán ID trần (không `http`) → nút không disabled oan, resolve được. *(Test: T2 extract_id + T8 checklist)*
6. Batch viewer dính rate limit ở file thứ 3 → tier fallback + pacing, không sập cả batch. *(Checklist: T10)*

## File Structure

**Tạo mới:**
- `src-tauri/src/playback.rs` — gọi trực tiếp JSON playback endpoint, parse quality map, export cookie từ chrome-profile (T9).
- `src-tauri/fixtures/playback_public.json` — fixture response thật để test parser (T9).

**Sửa:**
- `src-tauri/src/commands.rs` — `rel_base` (T1); warnings + `build_jobs`/`EnqueueResult` (T2); `download_file_smart` + đăng ký batch (T10).
- `src-tauri/src/download.rs` — `retry_delay` + jitter (T4); vòng MD5 tự chữa (T5); `pause_all`/`resume_all`/`update_tray`/notification (T6).
- `src-tauri/src/drive.rs` — `ResolveOutcome` + đếm walk_folder (T2); host check (T2); sanitize Windows (T3); `classify_403` + retry_after trong `check` (T4).
- `src-tauri/src/error.rs` — field mới của `AppError::Drive`, `is_retryable` (T4).
- `src-tauri/src/db.rs` — `dest_in_use` so sánh lower (T3).
- `src-tauri/src/viewer.rs` — autoplay flag, nới regex `/playback`, đóng tab sau capture (T10).
- `src-tauri/src/lib.rs` — plugins notification + window-state, tray, close-to-tray, command mới (T6, T7, T10).
- `src-tauri/Cargo.toml`, `src-tauri/capabilities/default.json` — deps + permissions (T6, T7).
- `src/api.ts`, `src/App.tsx`, `src/styles.css` — wiring types, notices, debounce, aggregate speed, nút batch (T1, T2, T7, T8, T10).

**Thứ tự thực hiện (bắt buộc tuần tự — T2–T6 cùng chạm `commands.rs`/`download.rs`/`drive.rs`):** T1 → T2 → T3 → T4 → T5 → T6 → T7 → T8 → T9 → T10.

---
### Task 1: M1 — Nhánh viewer nhận `relDir`, mirror cây nhất quán 2 engine

**Files:**
- Modify: `src-tauri/src/commands.rs` (thêm helper `rel_base`; `enqueue` dòng 118 dùng lại helper; `download_via_viewer` dòng 232–286 thêm tham số)
- Modify: `src/api.ts:82-83`
- Modify: `src/App.tsx:163`
- Test: `src-tauri/src/commands.rs` (mod tests có sẵn dòng 301)

**Interfaces:**
- Consumes: không có (task đầu).
- Produces: `commands::rel_base(base: &Path, rel_dir: &str) -> PathBuf` — fold các segment khác rỗng của `rel_dir` vào `base`, cùng ngữ nghĩa dòng 118 cũ. `download_via_viewer(app, account, file_id: String, name: String, dest_dir: String, rel_dir: String, state)` — invoke arg mới `relDir: string`. `api.downloadViaViewer(account, fileId, name, destDir, relDir)`.

- [x] **Step 1: Viết test fail cho `rel_base`** (mod tests trong commands.rs)

```rust
#[test]
fn rel_base_folds_non_empty_segments() {
    let base = Path::new("/tmp/dest");
    assert_eq!(rel_base(base, ""), base);
    assert_eq!(rel_base(base, "Bai giang"), base.join("Bai giang"));
    assert_eq!(rel_base(base, "A//B/"), base.join("A").join("B"));
    assert_eq!(rel_base(base, "  "), base.join(" ")); // chỉ segment Rỗng mới lọc — giữ nguyên ngữ nghĩa dòng 118 cũ
}
```

Lưu ý: ngữ nghĩa chốt là `filter(|s| !s.is_empty())` giống dòng 118 (segment chỉ-space KHÔNG lọc — giữ nguyên hành vi cũ, đổi ngữ nghĩa là việc của sanitize ở T3 về sau).

- [x] **Step 2: Chạy test thấy fail**

Run: `cargo test rel_base` (trong `src-tauri/`)
Expected: FAIL — `cannot find function rel_base`

- [x] **Step 3: Implement**

- `commands.rs`: thêm `fn rel_base(base: &Path, rel_dir: &str) -> PathBuf { rel_dir.split('/').filter(|s| !s.is_empty()).fold(base.to_path_buf(), |p, s| p.join(s)) }`.
- Dòng 118 (`enqueue`): thay fold inline bằng `let dir = rel_base(&base, &f.rel_dir);`.
- `download_via_viewer`: thêm tham số `rel_dir: String` (đặt sau `dest_dir`); dòng 264–267 đổi thành:
  ```rust
  let base = rel_base(&PathBuf::from(&dest_dir), &rel_dir);
  std::fs::create_dir_all(&base)?;
  ```
  Giữ nguyên `has_active_job(&file_id, &dest_dir)` (prefix theo gốc — LIKE `dest_dir%` vẫn khớp subfolder).
- Test mod: `use super::rel_base;` + `use std::path::Path;`.

- [x] **Step 4: Chạy test thấy pass**

Run: `cargo test` (src-tauri) — toàn bộ suite phải xanh (có 3 test commands + 3 drive + 1 db + 1 tokio stream).
Expected: PASS全部

- [x] **Step 5: Wire frontend**

- `api.ts`: `downloadViaViewer: (account: string, fileId: string, name: string, destDir: string, relDir: string) => invoke<ViewerDownload>("download_via_viewer", { account, fileId, name, destDir, relDir })`.
- `App.tsx:163`: `api.downloadViaViewer(account, file.id, file.name, dir, file.relDir)`.

- [x] **Step 6: Typecheck + commit**

Run: `pnpm build` từ gốc repo → Expected: tsc + vite xanh.

```bash
git add src-tauri/src/commands.rs src/api.ts src/App.tsx
git commit -m "feat: nhánh viewer mirror cây thư mục theo relDir (nhất quán 2 engine)"
```

### Task 2: S-A2 — Hết "im lặng bỏ qua": warnings resolve, skipped enqueue, host check, nhãn Skipped

**Files:**
- Modify: `src-tauri/src/drive.rs` (`resolve` dòng 145–168, `walk_folder` dòng 170–211, `extract_id` dòng 313–332, mod tests dòng 352)
- Modify: `src-tauri/src/commands.rs` (`resolve_links` dòng 69–99, `enqueue` dòng 101–139, `ResolveResult` dòng 36–40)
- Modify: `src/api.ts`, `src/App.tsx` (lineCount dòng 170–173, `start` dòng 139–151, notice, `STATUS_LABEL.skipped`)
- Test: `src-tauri/src/drive.rs` mod tests + `src-tauri/src/commands.rs` mod tests

**Interfaces:**
- Consumes: `rel_base` (T1).
- Produces:
  - `drive::ResolveOutcome { pub files: Vec<DriveFile>, pub warnings: Vec<String> }`; `DriveClient::resolve(account, id) -> AppResult<ResolveOutcome>`.
  - `commands::SkippedFile { pub name: String, pub reason: String }` (reason tiếng Việt: `"Không có dung lượng"` | `"Đã có trong hàng đợi"`), `commands::EnqueueResult { pub jobs: Vec<Job>, pub skipped: Vec<SkippedFile> }` (serde camelCase).
  - `commands::build_jobs(db: &Db, account: &str, files: Vec<DriveFile>, base: &Path, chunk_size: u64) -> AppResult<(Vec<Job>, Vec<SkippedFile>)>` — thân hàm enqueue hiện tại tách ra, test được với Db thật.
  - `ResolveResult` thêm `warnings: Vec<String>`; `enqueue` trả `EnqueueResult`.
  - `api.enqueue(...)` → `Promise<EnqueueResult>`; type `EnqueueResult`, `SkippedFile` trong api.ts.

- [x] **Step 1: Viết test fail — host check + build_jobs**

drive.rs mod tests:

```rust
#[test]
fn host_check_rejects_lookalike_domains() {
    let id = "1Yx0Il3fo83N9P-4g6jUbJ83LBuoQ9bLY";
    assert!(extract_id(&format!("https://drive.google.com/file/d/{id}/view")).is_some());
    assert!(extract_id(&format!("https://docs.google.com/file/d/{id}/view")).is_some());
    assert_eq!(extract_id(&format!("https://evilgoogle.com/file/d/{id}/view")), None);
    assert_eq!(extract_id(&format!("https://notgoogle.com.evil.tld/d/{id}")), None);
}
```

commands.rs mod tests (Db tạm theo mẫu db.rs:340–384):

```rust
#[test]
fn build_jobs_reports_skipped() {
    // temp dir + Db::open; insert 1 job active cho "file-active" tại "/dest"
    // files: [f_ok(size 10, rel_dir "A"), f_no_size(size None), f_active(id trùng job đã insert)]
    let (jobs, skipped) = build_jobs(&db, "a@b.c", files, Path::new("/dest"), 1024).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].dest_path, "/dest/A/video.mp4");
    assert_eq!(skipped.len(), 2); // 1 NoSize + 1 InQueue, đúng reason tiếng Việt
}
```

- [x] **Step 2: Chạy test thấy fail**

Run: `cargo test host_check build_jobs` → FAIL (chưa có).

- [x] **Step 3: Implement backend**

- `drive.rs`:
  - `extract_id`: `url.host_str()?` → kiểm `host == "google.com" || host.ends_with(".google.com")`.
  - Thêm `pub struct ResolveOutcome { files, warnings }`; `resolve()` trả outcome: shortcut/file thường như cũ (warnings rỗng; folder-leaf trả `into_file("")`); nhánh folder: `walk_folder` đổi sang thu `&mut ResolveOutcome` hoặc trả `(Vec<DriveFile>, counts)` — đếm `items_seen`, `non_video_skipped`, đếm theo từng thư mục con: folder rỗng → warning `Thư mục “{name}”: không có mục nào`; có mục nhưng 0 video → `Thư mục “{name}”: 0 video trong {n} mục ({m} mục không phải video)`. `name` là tên đã sanitize của folder đó (truyền xuống qua stack).
- `commands.rs`:
  - `resolve_links`: `links` Collect đủ trước `.take` để biết tổng → nếu `total > MAX_LINKS` push warning `"Đã giới hạn {MAX_LINKS} link trong {total} link dán vào."`; mỗi link resolve → `files.extend(...)` + warnings kèm ngữ cảnh link (prefix `"“{link}”: {warning}"` khi warning có nội dung); `ResolveResult` thêm `warnings`.
  - Tách `build_jobs` (thân `enqueue` hiện tại + `rel_base`): `let Some(size) = f.size else { skipped.push(SkippedFile{name: sanitize_name(&f.name), reason: "Không có dung lượng".into()}); continue };` tương tự `has_active_job` → `"Đã có trong hàng đợi"`. `enqueue` command gọi `build_jobs` rồi `pump()`, trả `EnqueueResult`.

- [x] **Step 4: Chạy test thấy pass**

Run: `cargo test` → PASS全部.

- [x] **Step 5: Wire frontend**

- `api.ts`: `ResolveResult` += `warnings: string[]`; thêm `SkippedFile`, `EnqueueResult`; `enqueue` trả `EnqueueResult`.
- `App.tsx`:
  - `lineCount`: `new Set(links.split(/\s+/).filter(Boolean)).size` (khớp `split_whitespace` backend, chấp nhận ID trần — hết disabled oan).
  - `resolve()`: sau khi set preview/errors, nếu `r.warnings.length` → `notify(r.warnings.join(" "), "warn")`.
  - `start()`: `const res = await api.enqueue(...)` → `notify(res.skipped.length ? `Đã thêm ${res.jobs.length} video, bỏ qua ${res.skipped.length}: ${res.skipped.map(s => `${s.name} (${s.reason})`).join(", ")}` : `Đã thêm ${res.jobs.length} video vào hàng đợi.`, res.skipped.length ? "warn" : "info")`.
  - `STATUS_LABEL.skipped` giữ nguyên; thêm title giải thích ở tag: `<span className={...} title={j.error ?? "Đã có file cùng dung lượng tại đích — bỏ qua, không tải lại"}>`.

- [x] **Step 6: Typecheck + checklist thủ công**

Run: `pnpm build` → xanh.
Checklist (`pnpm tauri dev`): dán link thư mục chỉ có ảnh → notice "0 video trong N mục"; dán 1 link file thiếu size (khó tạo thật — verify bằng unit test là đủ); dán ID trần → nútenabled.

- [x] **Step 7: Commit**

```bash
git add src-tauri/src/drive.rs src-tauri/src/commands.rs src/api.ts src/App.tsx
git commit -m "feat: hết im lặng bỏ qua — warnings resolve, lý do skip, host check chặt hơn"
```

### Task 3: S-A3 — Sanitize chuẩn Windows + va chạm tên hoa/thường

**Files:**
- Modify: `src-tauri/src/drive.rs:334-350` (`sanitize_name`), mod tests
- Modify: `src-tauri/src/db.rs:250-257` (`dest_in_use`)
- Test: cả hai mod tests

**Interfaces:**
- Consumes: không có.
- Produces: `sanitize_name` giữ nguyên signature `(name: &str) -> String` nhưng thêm: (a) stem (phần trước dấu `.` cuối) thuộc reserved set `{CON, PRN, AUX, NUL, COM1..COM9, LPT1..LPT9}` so sánh case-insensitive → append `_` sau stem; (b) stem dài quá **150 ký tự** → cắt còn 150 (giữ extension). `dest_in_use` giữ nguyên signature, SQL đổi sang so sánh `lower()`.

- [x] **Step 1: Viết test fail**

drive.rs:

```rust
#[test]
fn sanitize_windows_rules() {
    assert_eq!(sanitize_name("CON.mp4"), "CON_.mp4");
    assert_eq!(sanitize_name("nul"), "nul_");
    assert_eq!(sanitize_name("com1"), "com1_");          // case-insensitive stem
    assert_eq!(sanitize_name(&format!("{}.mp4", "x".repeat(300))), format!("{}.mp4", "x".repeat(150)));
    assert_eq!(sanitize_name("Bài 01: Giới thiệu?.mp4"), "Bài 01_ Giới thiệu_.mp4"); // regression cũ
    assert_eq!(sanitize_name("  ..  "), "untitled");     // regression cũ
}
```

db.rs:

```rust
#[test]
fn dest_in_use_is_case_insensitive() {
    // Db tạm; insert job status Queued dest "/x/a.MP4"
    assert!(db.dest_in_use("/x/a.mp4").unwrap());
    assert!(db.dest_in_use("/x/a.MP4").unwrap());
    assert!(!db.dest_in_use("/x/b.mp4").unwrap());
}
```

- [x] **Step 2: Chạy test thấy fail**

Run: `cargo test sanitize dest_in_use` → FAIL.

- [x] **Step 3: Implement**

- `sanitize_name`: sau khi thay ký tự + trim hiện tại → tách `(stem, ext)` tại `rfind('.')` cuối (stem khác rỗng, ext có `.`); kiểm reserved (uppercase ASCII so sánh); cắt stem `chars().take(150)`; ghì lại `stem + ext`. Reserved append `_` VÀO STEM (trước ext).
- `db.rs::dest_in_use`: `SELECT COUNT(*) FROM jobs WHERE lower(dest_path) = lower(?1) AND status NOT IN ('done','skipped')`.
- Ghi chú (không cần code): `lower()` của SQLite chỉ lowercase ASCII — đủ cho tên file; FS macOS/Windows vốn case-insensitive, Linux case-sensitive nhưng `pick_dest` vẫn chặn qua `fs::metadata`.

- [x] **Step 4: Chạy test thấy pass**

Run: `cargo test` → PASS全部.

- [x] **Step 5: Commit**

```bash
git add src-tauri/src/drive.rs src-tauri/src/db.rs
git commit -m "fix: sanitize tên chuẩn Windows (reserved names, độ dài) + dest_in_use không phân biệt hoa thường"
```

### Task 4: S4 — Backoff jitter + `Retry-After` + phân loại 403 theo reason

**Files:**
- Modify: `src-tauri/src/drive.rs` (struct `ApiError` dòng 71–74, hàm `check` dòng 295–311, mod tests)
- Modify: `src-tauri/src/error.rs:11-12` (variant Drive), `:31-47` (`is_retryable`)
- Modify: `src-tauri/src/download.rs:260-293` (`fetch_chunk_with_retry`)
- Test: drive.rs + error.rs (thêm mod tests) + download.rs mod tests (tạo mới)

**Interfaces:**
- Consumes: không có.
- Produces:
  - `drive::classify_403(body: &str) -> Option<&'static str>` — trả `"userRateLimitExceeded"` / `"cannotDownloadFile"` / None theo `body.contains`.
  - `AppError::Drive { status: u16, message: String, reason: Option<String>, retry_after: Option<u64> }` (retry_after là **giây**, parse header `Retry-After`).
  - `is_retryable`: thêm `(403 && reason.as_deref() == Some("userRateLimitExceeded"))`.
  - `download::retry_delay(attempt: u32, retry_after_secs: Option<u64>, jitter_ms: u64) -> Duration` — pure: `retry_after` Some → `clamp(s,1,64)`; None → `min(1 << (attempt-1).min(5), 64)`; cộng `jitter_ms`; clamp trần 64s cuối.

- [x] **Step 1: Viết test fail**

```rust
// drive.rs mod tests
#[test]
fn classifies_403_reasons() {
    assert_eq!(classify_403(r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#), Some("userRateLimitExceeded"));
    assert_eq!(classify_403("...cannotDownloadFile..."), Some("cannotDownloadFile"));
    assert_eq!(classify_403("other body"), None);
}
```

```rust
// download.rs mod tests (tạo mod mới)
use std::time::Duration;
#[test]
fn retry_delay_rules() {
    assert_eq!(retry_delay(1, None, 0), Duration::from_secs(1));
    assert_eq!(retry_delay(1, None, 500), Duration::from_millis(4500)); // 2^2 + 0.5s
    assert_eq!(retry_delay(10, None, 0), Duration::from_secs(32));     // 1 << 5 — trần base
    assert_eq!(retry_delay(1, Some(30), 0), Duration::from_secs(30));
    assert_eq!(retry_delay(1, Some(3600), 0), Duration::from_secs(64)); // clamp
}
```

```rust
// error.rs mod tests
#[test]
fn retryable_by_reason() {
    let d = |reason: Option<&str>| AppError::Drive { status: 403, message: "x".into(), reason: reason.map(str::to_string), retry_after: None };
    assert!(d(Some("userRateLimitExceeded")).is_retryable());
    assert!(!d(Some("cannotDownloadFile")).is_retryable());
    assert!(!d(None).is_retryable());
}
```

- [x] **Step 2: Chạy test thấy fail**

Run: `cargo test classifies retry_delay retryable` → FAIL (biên dịch lỗi: thiếu hàm/field).

- [x] **Step 3: Implement**

- `drive.rs`: `classify_403` (2 contains, ưu tiên userRateLimitExceeded trước); `check()`: với status 403 → đọc `retry-after` header (parse u64 giây, bỏ giá trị rác/HTTP-date → None) TRƯỚC khi đọc body; reason = `classify_403(&body).map(str::to_string)`; message giữ logic cũ (403 cannotDownloadFile → chuỗi tiếng Việt hiện tại; còn lại parse `ApiErrorBody`). **Grep mọi chỗ construct `AppError::Drive`** (`rg "AppError::Drive \{" src-tauri/src`) — thêm `reason: None, retry_after: None` vào chỗ ngoài `check`.
- `error.rs`: field mới + `is_retryable` thêm nhánh 403-quota.
- `download.rs::fetch_chunk_with_retry`: trong nhánh `Err(e)` → `let ra = match &e { AppError::Drive { retry_after, .. } => *retry_after, _ => None };` rồi `let jitter = rand::thread_rng().gen_range(0..1000); let wait = retry_delay(attempt, ra, jitter);` thay dòng 284. `use rand::Rng;`.

- [x] **Step 4: Chạy test thấy pass + clippy sạch**

Run: `cargo test` → PASS全部; `cargo clippy -- -D warnings` (nếu repo đang sạch clippy — kiểm tra trước khi thêm).

- [x] **Step 5: Commit**

```bash
git add src-tauri/src/drive.rs src-tauri/src/error.rs src-tauri/src/download.rs
git commit -m "feat: backoff jitter + respect Retry-After + chờ lại khi 403 userRateLimitExceeded"
```

### Task 5: S-A1 — MD5 trượt tự tải lại (cap 2 lần)

**Files:**
- Modify: `src-tauri/src/download.rs:150-258` (`download`) — bọc đoạn [compute done/pending → chunk stream → MD5 check] trong vòng lặp attempt
- Test: `src-tauri/src/download.rs` mod tests (từ T4)

**Interfaces:**
- Consumes: không có.
- Produces: `download::checksum_retry_allowed(attempt: u32, max: u32) -> bool` (= `attempt + 1 < max`); `const MAX_MD5_ATTEMPTS: u32 = 2`. Hành vi mới: mismatch lần 1 → `clear_chunks` + xoá `.part` + counter về 0 + chạy lại toàn bộ vòng khúc; mismatch lần 2 → `Err(ChecksumMismatch)` như cũ.

- [x] **Step 1: Viết test fail**

```rust
#[test]
fn checksum_retry_cap() {
    assert!(checksum_retry_allowed(0, 2));
    assert!(checksum_retry_allowed(1, 2) == false); // attempt 1 là lần 2 → hết lượt
    assert_eq!(MAX_MD5_ATTEMPTS, 2);
}
```

- [x] **Step 2: Chạy test thấy fail** → `cargo test checksum_retry` FAIL.

- [x] **Step 3: Implement**

Cấu trúc `download()` mới (giữ nguyên phần skip-đã-có + create_dir + open/set_len `.part` ở NGOÀI vòng lặp — file đã pre-allocate đủ size):

```rust
for attempt in 0..MAX_MD5_ATTEMPTS {
    let done = self.db.done_chunks(&job.id)?;
    // counter reset = already từ done; pending tính lại; reporter span bên ngoài hoặc dentro? 
    // CHỐT: reporter task spawn/trước vòng lặp (nó đọc counter chung), cancel sau vòng lặp như cũ.
    // => counter + pending + done PHẢI nằm trong vòng lặp; reporter đọc counter qua Arc nên không cần đổi.
    let result = stream::iter(pending)...try_collect().await;   // y hệt dòng 217-230
    if result.is_err() { reporter.0.cancel(); let _ = reporter.1.await; result?; }
    // token cancelled giữa chừng → return Err(Cancelled) như dòng 237-239
    // MD5 check (khối 241-254): mismatch →
    //   if checksum_retry_allowed(attempt, MAX_MD5_ATTEMPTS) {
    //       tracing::warn!(job, attempt, "MD5 lệch — tải lại từ đầu");
    //       self.db.clear_chunks(&job.id)?;
    //       tokio::fs::remove_file(&part).await.ok();
    //       continue; // .part tạo lại? KHÔNG — set_len đã đủ, OpenOptions truncate(false) giữ nguyên; các khúc ghi đè tại chỗ
    //   } else { return Err(AppError::ChecksumMismatch); }
}
```

Bẫy cần để ý: `part_exists` check (dòng 169–172) chỉ chạy 1 lần đầu; lần retry không xoá `.part` vật lý mà chỉ xoá bảng `chunks` + `counter` về 0 — khúc ghi đè `seek`+`write_all` tại offset, `.part` đã đủ kích thước. Reporter: giữ một reporter cho cả vòng (span từ trước `for` đến sau) — sửa nhẹ khối 183–215 + 232–234 cho đúng scope.

- [x] **Step 4: Chạy test thấy pass**

Run: `cargo test` → PASS全部.

- [x] **Step 5: Checklist thủ công + commit**

Checklist (`pnpm tauri dev`, tải 1 video nhỏ có md5Checksum rồi đổi 1 byte trong `.part` giữa chừng khi chưa resume — hoặc accept: verify bằng code review vì không fabricate được MD5 lệch dễ dàng; ghi vào PR notes).

```bash
git add src-tauri/src/download.rs
git commit -m "feat: MD5 lệch tự tải lại từ đầu (tối đa 2 lần) thay vì bắt user bấm Tiếp tục"
```

### Task 6: S1 — System tray + OS notification + close-to-tray + pause/resume tất cả

**Files:**
- Modify: `src-tauri/Cargo.toml` (tauri features, dep notification)
- Modify: `src-tauri/src/lib.rs` (plugin init, tray build trong setup, `on_window_event`)
- Modify: `src-tauri/src/download.rs` (`finish` → notification; thêm `pause_all`, `resume_all`, `update_tray`)
- Modify: `src-tauri/src/commands.rs` (gọi `update_tray` sau pause/resume/remove/clearFinished)
- Modify: `src-tauri/capabilities/default.json` (permission notification)
- Test: thủ công (GUI) — Rust chỉ cần `cargo build` xanh

**Interfaces:**
- Consumes: `Downloader` hiện có (app, db, drive, running map).
- Produces:
  - `Downloader::pause_all(&self) -> AppResult<usize>` — mọi job `Downloading|Queued` → `Paused` (+ cancel token); `resume_all(&self) -> AppResult<usize>` — `Paused|Error` → `Queued` + `pump()`. Trả số job đã đổi.
  - `Downloader::update_tray(&self)` — tooltip từ db: `"{n} đang tải"` khi có downloading/queued, thêm `" · {m} lỗi"` khi có error, không có gì khi rỗng; set qua `self.app.tray_handle("main").set_tooltip(...)`.
  - Tray id `"main"`, menu (muda): **Hiện app** · **Tạm dừng tất cả** · **Tiếp tục tất cả** · Separator · **Thoát** (`app.exit(0)`).
  - Notification: trong `finish` — `Done` → body `"Tải xong: {name}"`; `Error` → `"Lỗi: {name} — {error}"`; `Skipped` → im lặng.

- [x] **Step 1: Dependencies**

`Cargo.toml`: `tauri = { version = "2", features = ["tray-icon"] }` + `tauri-plugin-notification = "2"`.
Run: `cargo build` (src-tauri) → phải resolve được; nếu feature `tray-icon` sai tên, tra https://v2.tauri.app/learn/system-tray/ (feature flag của crate tauri v2) và sửa.

- [x] **Step 2: lib.rs — plugin + tray + close-to-tray**

- `.plugin(tauri_plugin_notification::init())` cạnh 2 plugin hiện có.
- Trong `setup` sau `app.manage(AppState{..})`: build tray — `TrayIconBuilder::with_id("main").icon(app.default_window_icon().expect("icon")).tooltip("Drive Downloader").menu(...)` với 4 mục + Thoát như trên; menu callbacks truy cập `app.state::<AppState>()` để gọi `downloader.pause_all()/resume_all()` rồi `update_tray()`.
- `app.on_window_event(|window, event|)` — `WindowEvent::CloseRequested { api, .. }` → `api.prevent_close(); let _ = window.hide();` (mọi nền tảng; thoát hẳn bằng tray "Thoát").
- `capabilities/default.json`: permissions += `"notification-default"` (xác nhận id permission trong docs plugin v2 lúc làm — có thể là `notification-allow`).

- [x] **Step 3: download.rs — pause_all/resume_all/update_tray/notification**

- `use tauri_plugin_notification::NotificationExt;`
- `pause_all`: query `db.jobs()` lọc status → `set_status(Paused)` + cancel token trong `running` map + `emit_status`; đếm. Tương tự `resume_all` → `set_status(Queued)` + `pump()`.
- `update_tray`: `let jobs = self.db.jobs().ok()?;` đếm → `set_tooltip` (bỏ lỗi tray nếu chưa build — `.ok()`).
- `finish`: sau `emit_status` → notification theo bảng trên + `self.update_tray()`. `emit_status`/`pause`/`resume`/`remove` cũng gọi `update_tray()` cuối hàm.

- [x] **Step 4: commands.rs — update_tray sau thao tác user**

`pause_job`, `resume_job`, `remove_job`, `clear_finished`: cuối thành công → `state.downloader.update_tray()`. (Cần `app: tauri::AppHandle` trong chữ ký? Không — `update_tray` nằm trên Downloader vốn giữ `app` sẵn.)

- [x] **Step 5: Build + checklist thủ công**

Run: `cargo build` + `pnpm build` → xanh.
Checklist (`pnpm tauri dev`, macOS):
1. Chạy app → tray icon hiện, tooltip đúng số.
2. Đóng cửa sổ → app không thoát, còn ở tray; "Hiện app" → cửa sổ hiện lại.
3. Tải 1 video nhỏ xong → notification OS "Tải xong: …" (macOS dev build chưa ký có thể không hiện — ghi nhận, không blocker).
4. Tray "Tạm dừng tất cả" → mọi job đang tải → Tạm dừng; "Tiếp tục tất cả" → chạy lại.
5. Tray "Thoát" → app tắt hẳn; mở lại → `pump()`resume các job dở.

- [x] **Step 6: Commit**

```bash
git add src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/lib.rs src-tauri/src/download.rs src-tauri/src/commands.rs src-tauri/capabilities/default.json
git commit -m "feat: system tray + notification OS + close-to-tray + pause/resume tất cả"
```

### Task 7: S5 — Tổng tốc độ/ETA toàn app + window-state

**Files:**
- Modify: `src/App.tsx` (header card "Tiến độ tải" dòng 338–344)
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs`, `src-tauri/capabilities/default.json` (window-state)
- Test: thủ công + `pnpm build`

**Interfaces:**
- Consumes: `speeds` map + `jobs` state có sẵn trong App.tsx.
- Produces: dòng tổng trong header card: `"⬇ {fmtBytes(activeSpeed)}/s · còn ~{fmtEta(remaining, activeSpeed)} · {n} video"` — chỉ hiện khi có job `downloading`. `activeSpeed` = Σ `speeds[id]` của job đang `downloading`; `remaining` = Σ (`size - downloaded`) của các job đó. `fmtEta`/`fmtBytes` tái sử dụng. Stage hiển thị: **không thêm gì** — `STATUS_LABEL` + tag status hiện có đã là stage (queued→downloading→verifying→done); ghi nhận quyết định này.
- Window-state: `tauri-plugin-window-state = "2"`, `.plugin(tauri-plugin-window-state::init())` trong lib.rs, permission `"window-state-default"` trong capabilities. **Giữ `visible` mặc định** (không đặt `visible:false` trong tauri.conf.json — tránh bẫy cửa sổ vô hình khi plugin lỗi lần chạy đầu).

- [x] **Step 1: App.tsx — aggregate useMemo**

```tsx
const active = useMemo(() => {
  const running = jobs.filter((j) => j.status === "downloading");
  const speed = running.reduce((s, j) => s + (speeds[j.id] ?? 0), 0);
  const remaining = running.reduce((s, j) => s + Math.max(0, j.size - j.downloaded), 0);
  return { n: running.length, speed, remaining };
}, [jobs, speeds]);
```

Render trong `<div className="row">` của card Tiến độ tải (cạnh nút "Xoá mục đã xong"), chỉ khi `active.n > 0`:

```tsx
{active.n > 0 && (
  <span className="muted">
    ⬇ {fmtBytes(active.speed)}/s · còn ~{fmtEta(active.remaining, active.speed)} · {active.n} video
  </span>
)}
```

- [x] **Step 2: window-state (Rust)**

Cargo.toml += `tauri-plugin-window-state = "2"`; lib.rs += `.plugin(tauri-plugin-window-state::init())`; capabilities permissions += `"window-state-default"` (xác nhận id trong docs plugin v2).

- [x] **Step 3: Build + checklist thủ công**

Run: `pnpm build` + `cargo build` → xanh.
Checklist (`pnpm tauri dev`): 2 video tải song song → header hiện tổng tốc độ ≈ tổng 2 dòng; 1 video xong → tổng giảm đúng; đổi size cửa sổ → restart app → giữ nguyên size/position.

- [x] **Step 4: Commit**

```bash
git add src/App.tsx src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/lib.rs src-tauri/capabilities/default.json
git commit -m "feat: tổng tốc độ/ETA toàn hàng đợi + nhớ size/position cửa sổ"
```

### Task 8: S2 — Auto-resolve-on-paste

**Files:**
- Modify: `src/App.tsx` (thêm debounce effect gần dòng 79; `resolve` giữ nguyên)
- Test: thủ công + `pnpm build` (không có JS test framework)

**Interfaces:**
- Consumes: `resolve()` + state `links`, `account`, `preview`, `busy` có sẵn.
- Produces: paste/sửa links → ~600ms sau lần sửa cuối → auto-resolve (nếu `account` và `links` khác rỗng và text khác lần resolve gần nhất). Ô textarea xoá sạch → `preview` + `resolveErrors` cleared. Nút "Kiểm tra link" giữ nguyên (resolve tay). Không auto-enqueue — quyết định chốt: auto-enqueue đi cùng staging S-A4 ở đợt 2 (report ghi "S2 đã mang 80% giá trị").

- [x] **Step 1: Implement debounce**

```tsx
const lastResolved = useRef<string>("");

useEffect(() => {
  const text = links.trim();
  if (!account || !text || text === lastResolved.current) return;
  const t = setTimeout(() => {
    lastResolved.current = text;
    void run("resolve", async () => {
      const r = await api.resolve(account, text);
      setPreview(r.files);
      setResolveErrors(r.errors);
    });
  }, 600);
  return () => clearTimeout(t);
}, [links, account]);

// xoá sạch textarea → xoá preview
useEffect(() => {
  if (!links.trim()) { setPreview([]); setResolveErrors([]); lastResolved.current = ""; }
}, [links]);
```

`import { useRef }` thêm vào dòng 1. `run("resolve", …)` tái dùng busy/notice hiện có. Lưu ý warning notices từ T2: gom vào đúng chỗ set (giữ nguyên logic `resolve` cũ → tách thành hàm `doResolve(text)` dùng chung cho cả nút tay lẫn debounce — tránh dup 6 dòng).

- [x] **Step 2: Build + checklist thủ công**

Run: `pnpm build` → xanh.
Checklist (`pnpm tauri dev`):
1. Dán 1 link → ~1s sau preview tự hiện, không bấm gì.
2. Dán 3 link nhanh liên tiếp → chỉ 1 lần resolve (không spam), preview khớp link cuối.
3. Xoá sạch textarea → preview var mất.
4. Nút "Kiểm tra link" vẫn chạy tay được.
5. Dán ID trần → preview hiện (kết hợp T2 lineCount).
6. Đổi tài khoản giữa chừng → không auto-resolve nhầm account cũ (effect phụ thuộc `account` — resolve lại theo account mới, chấp nhận).

- [x] **Step 3: Commit**

```bash
git add src/App.tsx
git commit -m "feat: auto-resolve khi dán link (debounce 600ms)"
```

### Task 9: M4a — `playback.rs`: gọi trực tiếp JSON endpoint `/playback` (tier 1 + tier 2)

Nguồn thiết kế: `research_notes/Cải tiến trải nghiệm Drive Downloader/lach-tai-view-only.md` (mục endpoint + ranking #1, #2, #4, #5). Đọc notes TRƯỚC khi code T9/T10 — plan chốt signature, notes chốt giá trị API.

**Files:**
- Create: `src-tauri/src/playback.rs`
- Create: `src-tauri/fixtures/playback_public.json` (fixture response thật)
- Modify: `src-tauri/src/lib.rs` (`mod playback;`)

**Interfaces:**
- Produces:
  - `playback::PlaybackStream { pub height: u32, pub url: String, pub content_length: Option<u64>, pub expires_at: Option<u64> }` (Serialize camelCase — dùng lại được cho UI sau).
  - `playback::fetch_playback(http: &reqwest::Client, file_id: &str, cookie: Option<&str>) -> AppResult<Vec<PlaybackStream>>` — tier 1: `https://content-workspacevideo-pa.googleapis.com/v1/drive/media/{file_id}/playback?key={PLAYBACK_KEY}` + header `Referer: https://drive.google.com/`, `Origin: https://drive.google.com/`, UA = `STREAM_USER_AGENT` (reuse từ drive.rs — export nó ra `pub(crate)` hoặc move sang playback và drive import lại); `cookie: Some` → thêm header `Cookie` + `X-Goog-AuthUser: 0` (tier 2, host clients6 theo notes nếu cần — thử googleapis trước, 401/403 → clients6).
  - `playback::parse_expire(stream_url: &str) -> Option<u64>` — lấy param `expire` (unix giây) từ URL.
  - `playback::parse_streams(body: &str) -> AppResult<Vec<PlaybackStream>>` — parse thuần, không cần mạng (test dùng fixture).
  - `const PLAYBACK_KEY: &str = "AIzaSyDVQw45DwoYh632gvsP5vPDqEKvb-Ywnb8";` — comment: public client key của yt-dlp googledrive extractor.
  - Parse: duyệt `progressiveTranscodes` + `adaptiveTranscodes` trong response; mỗi format lấy `transcodeMetadata.height` (label bằng height thật, KHÔNG tin itag — theo notes) + `contentLength` + URL stream; `expires_at` = `parse_expire(url)`; sort giảm theo height; lọc chỉ giữ URL host `*.google.com` (chống response độc).
- `fetch_playback` trả `Err` khi: HTTP lỗi (kèm reason từ `AppError::Drive`), hoặc parse được 0 stream.

- [x] **Step 1: Chụp fixture thật**

Lấy 1 file video **public** (anyone-with-link) bất kỳ, chạy:

```bash
curl -sS 'https://content-workspacevideo-pa.googleapis.com/v1/drive/media/<FILE_ID>/playback?key=AIzaSyDVQw45DwoYh632gvsP5vPDqEKvb-Ywnb8' \
  -H 'Referer: https://drive.google.com/' -o src-tauri/fixtures/playback_public.json
```

Expected: JSON có `progressiveTranscodes`/`adaptiveTranscodes`. Nếu 403/401 → thử host `workspacevideo-pa.clients6.google.com` (ghi lại phát hiện vào notes); nếu vẫn chặn → dùng response mẫu từ yt-dlp source + ghi chú fixture là hand-crafted. Commit fixture.

- [x] **Step 2: Viết test fail** (mod tests trong playback.rs)

```rust
#[test]
fn parses_public_fixture() {
    let body = include_str!("../fixtures/playback_public.json");
    let streams = parse_streams(body).unwrap();
    assert!(!streams.is_empty());
    assert!(streams.windows(2).all(|w| w[0].height >= w[1].height)); // sorted giảm
    assert!(streams.iter().all(|s| s.url.contains("google")));
}

#[test]
fn parses_expire_param() {
    assert_eq!(parse_expire("https://x.googlevideo.com/videoplayback?expire=1798761234&x=1"), Some(1798761234));
    assert_eq!(parse_expire("https://x/videoplayback?other=1"), None);
}
```

(`parse_streams(body: &str) -> AppResult<Vec<PlaybackStream>>` — hàm parse thuần tách ra từ `fetch_playback` để test không cần mạng.)

- [x] **Step 3: Implement `playback.rs`**

Theo Interfaces ở trên. `fetch_playback` = build request (http client inject từ lib.rs — truyền qua `DriveClient.http` hiện có hoặc `reqwest::Client` mới trong setup; CHỐT: hàm nhận `&reqwest::Client` để command层 dùng client sẵn có của AppState... AppState không giữ http — CHỐT tiếp: `DriveClient` expose `pub fn http(&self) -> reqwest::Client` (clone rẻ) và `fetch_playback` nhận `&DriveClient` thay `&reqwest::Client` để khỏi sửa AppState). Map lỗi 401/403 tier1→thử clients6+cookie do command层 (T10) điều phối, `fetch_playback` chỉ 1 host/lượt với tham số `host: Option<&str>`.

- [x] **Step 4: Test pass + commit**

Run: `cargo test parses` → PASS; `cargo test` toàn bộ → xanh.

```bash
git add src-tauri/src/playback.rs src-tauri/src/lib.rs src-tauri/src/drive.rs src-tauri/fixtures/
git commit -m "feat: playback.rs — gọi trực tiếp JSON endpoint /playback, parse quality map + expire"
```

### Task 10: M4b — Batch "tải hết video chỉ-xem": chiến lược 3 tầng + CDP không cần bấm Play

**Files:**
- Create/Modify: `src-tauri/src/playback.rs` (thêm `export_cookies`)
- Modify: `src-tauri/src/viewer.rs` (autoplay flag dòng 207–215, regex capture, đóng tab)
- Modify: `src-tauri/src/commands.rs` (`download_file_smart` mới; `download_via_viewer` giữ làm tier 3 thuần)
- Modify: `src-tauri/src/lib.rs` (đăng ký command)
- Modify: `src/api.ts`, `src/App.tsx`, `src/styles.css` (nút batch + loop)

**Interfaces:**
- Consumes: `playback::fetch_playback`, `PlaybackStream` (T9); `viewer::capture_stream` (hiện có); `rel_base` (T1); `probe_stream` (drive.rs).
- Produces:
  - `playback::export_cookies(profile_dir: &Path) -> AppResult<String>` — launch Chrome `--headless=new --user-data-dir=<profile> --remote-debugging-port=<random>` → CDP `Network.getCookies` (filter domain `.google.com`) → ghép `Cookie: k=v; k2=v2` → đóng Chrome ngay. Lỗi (profile đang bị khóa bởi instance khác) → `AppError::Other` để T10 skip tier 2. `shortcut: export đồng bộ per-batch, nâng nếu cần cache cookie theo phiên`.
  - `commands::download_file_smart(app, account, file_id: String, name: String, dest_dir: String, rel_dir: String, state) -> AppResult<ViewerDownload>` — điều phối 3 tầng theo thứ tự, tầng nào được thì tạo job y như `download_via_viewer` (dùng `rel_base`, `viewer_filename`, `pick_dest`, `probe_stream` khi `content_length` None):
    1. **Tier 1** `fetch_playback(None)` anonymous → streams → chọn height cao nhất → job (`stream_url`, `md5: None`).
    2. Tier 1 lỗi → **Tier 2** `export_cookies` → `fetch_playback(Some(cookie))` → như trên. Export lỗi → nhảy thẳng tier 3.
    3. Tier 2 lỗi → **Tier 3** `capture_stream` hiện có (giờ có autoplay + đóng tab) → như `download_via_viewer` cũ.
  - `viewer.rs`: `launch_chrome` += arg `--autoplay-policy=no-user-gesture-required`; regex bắt response nới từ `/playback?auditContext` → `/playback` (giữ check host googleapis/clients6/c.drive.google.com); sau khi bắt được → `Target.closeTarget` cho tab đã mở.
  - Frontend: `api.downloadFileSmart(...)`; nút **"Tải hết video chỉ-xem (N)"** trong card Link (hiện khi preview có ≥1 video `!canDownload`) → loop tuần tự từng file, cách nhau 4s, busy riêng `batch`, notify tổng kết `"Đã thêm x/N video chỉ-xem vào hàng đợi"`; nút per-row "Tải qua trình xem" đổi sang `downloadFileSmart`.

- [x] **Step 1: `export_cookies` + test compile**

Implement theo Interfaces. Test: unit `fn cookie_header(cookies: &[serde_json::Value]) -> String` (pure, test 2 cookie + filter domain).

- [x] **Step 2: viewer.rs — autoplay flag + regex + closeTarget**

3 sửa nhỏ trong viewer.rs; giữ hành vi capture hiện tại. (Không đổi chữ ký `capture_stream`.)

- [x] **Step 3: `download_file_smart`**

Implement tier điều phối như Interfaces. Tách helper `fn job_from_stream(state, account, file_id, name, dest_dir, rel_dir, stream: PlaybackStream) -> AppResult<ViewerDownload>` dùng chung tier 1/2 (tier 3 dựng từ `(quality, url)`). Log tầng nào thắng: `tracing::info!(tier = 1|2|3, file_id, "viewer tier")`.

- [x] **Step 4: lib.rs đăng ký + frontend**

`generate_handler!` += `commands::download_file_smart`. `api.ts` += `downloadFileSmart`. `App.tsx`: nút batch + loop:

```tsx
const downloadAllViewOnly = () =>
  run("batch", async () => {
    const dir = await ensureDestDir();
    if (!dir) { notify("Bạn chưa chọn thư mục lưu…", "warn"); return; }
    const targets = preview.filter((f) => !f.canDownload && isVideoFile(f));
    let ok = 0;
    for (const [i, f] of targets.entries()) {
      if (i > 0) await new Promise((r) => setTimeout(r, 4000)); // pacing chống rate-limit
      setBatchProgress(`${i + 1}/${targets.length}`);
      try { await api.downloadFileSmart(account, f.id, f.name, dir, f.relDir); ok++; }
      catch (e) { notify(`“${f.name}”: ${e}`, "warn"); }
    }
    notify(`Đã thêm ${ok}/${targets.length} video chỉ-xem vào hàng đợi.`);
    await refreshJobs();
  });
```

State `batchProgress: string | null`; nút hiện `{batchProgress ?? ""} Tải hết video chỉ-xem ({targets.length})`, disabled khi `busy === "batch"`.

- [x] **Step 5: Build + checklist thủ công**

Run: `cargo build` + `pnpm build` → xanh.
Checklist (`pnpm tauri dev`):
1. Video chỉ-xem **public** → tier 1 thắng: không mở Chrome gì, job vào hàng đợi ngay, log `tier = 1`.
2. Video chỉ-xem **account-share** (profile Chrome đã đăng nhập) → tier 2 (cookie) hoặc tier 3 — kiểm log tier; nếu tier 3: Chrome mở, video **tự phát không cần bấm Play**, tab đóng sau khi bắt.
3. Batch 3 video public → tuần tự, không sập, notify tổng kết.
4. Tải dở → tắt app → mở lại → resume (bất biến cũ còn nguyên).
5. Stream hết hạn giữa chừng → job Error với message "xoá mục rồi bấm lại" (hành vi cũ giữ nguyên; auto re-capture là đợt 2 — ghi nhận).

- [x] **Step 6: Commit**

```bash
git add src-tauri/src/playback.rs src-tauri/src/viewer.rs src-tauri/src/commands.rs src-tauri/src/lib.rs src/api.ts src/App.tsx src/styles.css
git commit -m "feat: batch tải video chỉ-xem — 3 tầng direct playback → cookie → CDP autoplay"
```

---

## Sau đợt 1 (đợt 2–3, chờ làm sau — không thuộc plan này)

M2 parent-chain cho file lẻ (gom batchGet) · M3 settings mirror + template escape hatch · S3 resolve/BFS song song + fast-list · S6 storage check · M5-(2)(3) quality select per job + auto re-capture stream (dùng `expires_at` đã parse ở T9) + `pause_reason` enum · S-A5 viewer hygiene còn lại + auto-cleanup jobs · S-A4 staging preview + conflict · S7 clipboard toast + drag-drop · updater.

## Ghi chú thực thi

- Task chạy TUẦN tự T1→T10 (T2–T6 chạm chung `commands.rs`/`download.rs`/`drive.rs`/`error.rs`).
- Rust tests: `cargo test` trong `src-tauri/`; frontend: `pnpm build`; GUI: checklist trong từng task.
- Nếu `tray-icon` / permission id (`notification-default`, `window-state-default`) khác thực tế theo docs: sửa theo docs, ghi chú vào commit.
