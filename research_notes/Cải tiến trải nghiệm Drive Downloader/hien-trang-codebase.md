# Hiện trạng codebase — Drive Downloader (Tauri 2 + Rust + React)

> Quy ước dẫn chứng: `file.rs:dòng` là đường dẫn tương đối từ gốc repo
> (`src-tauri/src/…`, `src/…`). Toàn bộ bằng chứng lấy từ đọc code trực tiếp +
> README.md + HUONG_DAN_SU_DUNG.md, không cần web.

## 1. Luồng end-to-end và ánh xạ sang Tauri command

### Takeaway
Toàn bộ app là 14 Tauri command đăng ký tại `lib.rs:53-68`; luồng người dùng là
**dán link → "Kiểm tra link" (`resolve_links`) → "Chọn thư mục" (chỉ frontend, plugin dialog) →
"Bắt đầu tải" (`enqueue`)** hoặc **"Tải qua trình xem" (`download_via_viewer`)** — mỗi bước bắt người dùng
bấm một nút riêng, không có bước nào tự chạy thay người dùng.

### Cited Findings
- 14 command: `auth_login`, `auth_list`, `auth_logout`, `resolve_links`, `enqueue`, `list_jobs`,
  `pause_job`, `resume_job`, `remove_job`, `clear_finished`, `reveal_path`, `download_via_viewer`,
  `get_settings`, `set_settings` — `lib.rs:53-68`.
- **Đăng nhập**: `auth_login` (`commands.rs:44-56`) gọi `auth.login()` với callback mở trình duyệt mặc
  thống qua `opener`; OAuth loopback (port ngẫu nhiên `127.0.0.1:0`) + PKCE S256, `access_type=offline`,
  `prompt=consent`, timeout 300s — `auth.rs:101-166`; email lấy từ userinfo, refresh token vào keyring —
  `auth.rs:148-165`.
- **Dán link + kiểm tra**: `resolve_links(account, text)` — `commands.rs:69-99`. Tách theo whitespace, khử
  trùng link và trùng file id, giới hạn `MAX_LINKS = 200` bằng `.take(200)` (im lặng cắt, không báo) —
  `commands.rs:42,75-81`. Lặp **tuần tự** `for link in links { … resolve().await }` — `commands.rs:86-97`.
  Lỗi `NotLoggedIn`/`MissingClient` dừng cả lượt và return lỗi; lỗi khác gom vào `errors` theo từng link —
  `commands.rs:93-96`.
- **Chọn thư mục lưu**: hoàn toàn phía frontend — `open({directory:true})` từ `@tauri-apps/plugin-dialog`
  (`App.tsx:115-127`), không có command backend; ghi nhớ vào `settings.lastDestDir` qua `set_settings` —
  `App.tsx:118-123`, `db.rs:76`. Nếu chưa chọn, `ensureDestDir()` tự mở hộp thoại khi bấm tải — `App.tsx:130`.
- **Hàng đợi (Drive API)**: `enqueue(account, files, dest_dir)` — `commands.rs:101-139`: lọc `can_download`,
  bỏ file không có `size`, lọc trùng qua `db.has_active_job`, dựng dest theo cây `rel_dir`, `pick_dest` chống
  trùng tên, `insert_job` (status Queued) rồi `downloader.pump()`.
- **Tải qua trình xem (CDP)**: `download_via_viewer` — `commands.rs:232-286`: validate ID → yêu cầu `dest_dir`
  (báo lỗi nếu rỗng) → chặn job trùng → `viewer::capture_stream(profile_dir, url, 180s)` →
  `drive.probe_stream` lấy dung lượng → `pick_dest` → `insert_job` kèm `stream_url` → `pump()`.
- **Engine tải**: `Downloader.pump()` (`download.rs:53-75`) đọc `max_concurrent_files` + `queued_jobs`, spawn
  task `run` cho từng job tới giới hạn; mỗi job chạy `download()` (`download.rs:150-258`).
- **Progress**: event Tauri `"job-progress"` payload `{id, downloaded, total, speed, status, error}` —
  `download.rs:24-33`; frontend nghe qua `api.onProgress` — `api.ts:86-87`, cập nhật jobs + speeds — `App.tsx:68-75`.
- **Điều khiển**: `pause_job`/`resume_job`/`remove_job`/`clear_finished`/`reveal_path` — `commands.rs:168-193`;
  `pause` cancel token, `remove` xoá luôn file `.part` nếu job chưa Done/Skipped — `download.rs:77-103`.
- **Cài đặt**: `get_settings`/`set_settings` clamp (1–8 video, 1–16 luồng, 1–256 MB) — `db.rs:90-97`;
  `set_settings` gọi `pump()` lại vì có thể tăng số video song song — `commands.rs:294-299`.

### Inferences
- UI bắt buộc thứ tự 4 thao tác thủ công (paste → resolve → chọn thư mục → start); "Kiểm tra link" và
  "Bắt đầu tải" là 2 lần bấm cho 1 ý định ("tải mấy link này"). Đây là điểm chèn "chủ động" tự nhiên nhất.
- Chọn thư mục nằm ngoài Rust (plugin dialog chỉ từ frontend) nên mọi logic "đề xuất/tạo thư mục" phía
  backend hiện không có chỗ hooks vào — chỉ có `dest_dir` là string truyền vào command.

### Gaps
- Không đo được tốc độ resolve thực tế 200 link tuần tự (chưa chạy thử); chưa có benchmark engine tải.

## 2. Thư mục lưu: chọn, nhớ, subfolder, tên file

### Takeaway
App **có nhớ** thư mục gần nhất (`settings.lastDestDir`, frontend tự ghi khi chọn); cây thư mục Drive được
mirror xuống máy **chỉ ở nhánh Drive API** (`enqueue` dựng path theo `rel_dir`), còn **nhánh viewer thì phẳng**
(`download_via_viewer` luôn bỏ file vào thẳng `dest_dir`). Trùng tên xử lý bằng hậu tố `" (1)"`, `" (2)"…`.

### Cited Findings
- Nhớ thư mục: `Settings.last_dest_dir: Option<String>` — `db.rs:76`; load lúc mở app — `App.tsx:63-66`;
  ghi mỗi lần `chooseDir` — `App.tsx:115-127`.
- Mirror cây Drive (Drive API path): `enqueue` fold `rel_dir.split('/')` vào `dest_dir` — `commands.rs:118`:
  ```rust
  let dir = f.rel_dir.split('/').filter(...).fold(base.clone(), |p, s| p.join(s));
  ```
  `rel_dir` sinh ra trong `walk_folder` khi duyệt đệ quy: folder con = `"{dir}/{sanitize_name(tên)}"` —
  `drive.rs:196-203`; link thư mục gốc dùng tên folder làm `rel_dir` gốc — `drive.rs:156-159`.
- Thư mục thực tế chỉ được tạo lúc tải (`tokio::fs::create_dir_all(parent)` — `download.rs:160-162`),
  không phải lúc enqueue (trừ viewer path: `create_dir_all(&base)` — `commands.rs:265`).
- Viewer path không có cây: `download_via_viewer` nhận `dest_dir` + `name` (không nhận `relDir` dù
  frontend có `DriveFile.relDir` trong preview — `api.ts:16`) → `pick_dest(&state.db, &base, file_name, size)` —
  `commands.rs:264-267`. Video chỉ-xem tải qua viewer luôn nằm phẳng trong `dest_dir`.
- Trùng tên: `pick_dest` — `commands.rs:141-161`: vòng `n = 0..` thử `name` rồi `"{stem} ({n}){ext}"`;
  bỏ qua candidate nếu (a) `db.dest_in_use` (có job chưa xong cùng dest) hoặc (b) file trên đĩa có
  **cùng dung lượng** → trả về để downloader đánh dấu "Đã có sẵn" (Skipped); dung lượng khác → nhảy "(1)".
- Tên file: `sanitize_name` thay `/ \ : * ? " < > |` và control-char bằng `_`, trim khoảng trắng + dấu `.`
  cuối, rỗng → "untitled" — `drive.rs:334-350`. Viewer ép đuôi `.mp4` vì stream luôn là MP4 — `commands.rs:215-224`.
- File đích đã có sẵn đúng dung lượng khi chạy → `Outcome::Skipped`, set `downloaded = size`, xoá chunks —
  `download.rs:154-158, 128-133`.

### Inferences
- **Ma sát mirror**: người dùng dán 1 link *file* (không phải link thư mục) → `resolve` trả `rel_dir = ""` —
  `drive.rs:167` → mọi thứ nằm chung 1 thư mục, kể cả khi file thuộc cây Drive; app không truy ngược parent
  folder của file để dựng cây.
- **Ma sát viewer**: cùng 1 video nếu tải được cả 2 đường (Drive API + viewer) sẽ nằm 2 chỗ khác cấu trúc
  (có subfolder vs phẳng).
- `pick_dest` dựa vào "cùng dung lượng = cùng file" là heuristic — file lạ cùng size sẽ bị coi là "Đã có sẵn".
- Trên Windows: `sanitize_name` không xử lý reserved device names (CON, NUL…), độ dài path 255/260-byte,
  hay va chạm phân biệt hoa/thường ("a.mp4" vs "A.MP4" — `dest_in_use` so string nên 2 job trong cùng batch
  không thấy nhau).

### Gaps
- Chưa xác nhận hành vi Windows thực tế với tên phân biệt hoa thường (không chạy trên Windows).
- Không có test cho `pick_dest` (mod tests của commands.rs chỉ test `drive_preview_url` + `viewer_filename`).

## 3. Engine tải (download.rs)

### Takeaway
Engine chia file thành khúc cố định (mặc định 16 MB), tải song song `connections_per_file` luồng (mặc định 4)
bằng HTTP Range vào file `.part` pre-allocated, resume nhờ bảng `chunks` trong SQLite, retry tối đa 5 lần
backoff luỹ thừa không jitter, kiểm MD5 (chỉ job Drive API) rồi **rename nguyên tử** `.part` → tên thật.
Tốc độ là EMA theo từng job, emit lên frontend mỗi 500ms; không có tốc độ/ETA tổng toàn app.

### Cited Findings
- Tham số: `chunk_size_mb` mặc định 16 (clamp 1–256), `connections_per_file` mặc định 4 (clamp 1–16),
  `max_concurrent_files` mặc định 2 (clamp 1–8) — `db.rs:79-97`. Chunk size snapshot vào job lúc enqueue —
  `commands.rs:108-109, 277`, đổi settings không ảnh hưởng job đang chờ.
- Song song: `stream::iter(pending).map(...).buffer_unordered(connections_per_file).try_collect()` —
  `download.rs:217-230`. Mỗi chunk mở `.part` riêng, `seek` tới offset tuyệt đối rồi ghi — `download.rs:310-311`.
- Pre-allocate: `file.set_len(job.size)` ngay khi bắt đầu — `download.rs:173-175`; nếu `.part` mất
  (người dùng xoá) → `clear_chunks`, tải lại từ đầu — `download.rs:168-172`.
- Resume: `done_chunks` đọc bảng `chunks` — `download.rs:177`; mỗi chunk xong `mark_chunk` — `download.rs:225`;
  counter tiến độ khởi đầu từ tổng số byte các khúc đã xong — `download.rs:178-181`.
- Retry: `MAX_RETRIES = 5`, backoff `1 << (attempt-1).min(5)` giây (1,2,4,8,16, không jitter) —
  `download.rs:21, 260-293`; phân loại retryable: reqwest timeout/connect/request/body/decode, Drive 429/5xx —
  `error.rs:31-47`. Khi retry trả lại phần byte đã cộng lỗi vào counter — `download.rs:276`.
- HTTP client: `connect_timeout 15s`, `read_timeout 60s`, không timeout tổng (chủ đích cho khúc lớn) —
  `lib.rs:37-42`. Kiểm `206 Partial Content` khi `start != 0` — `drive.rs:229-231, 288-290`.
- MD5: chỉ khi `job.md5` có (Drive API trả `md5Checksum`); `spawn_blocking` đọc `.part`; lệch → `clear_chunks`
  + xoá `.part` + lỗi `ChecksumMismatch` — `download.rs:241-254`. Job viewer không có MD5 (stream transcode).
- Ghi đĩa: `tokio::fs::rename(part, dest)` — `download.rs:256` — nguyên tử trong cùng thư mục.
- Progress: reporter task riêng, chu kỳ `PROGRESS_EVERY = 500ms`, speed EMA `0.7*cũ + 0.3*mới`, ghi
  `set_downloaded` mỗi nhịp — `download.rs:22, 184-215`; `finish`/`emit_status` emit `speed: 0` —
  `download.rs:128-148`. ETA tính phía frontend: `(size-downloaded)/speed` — `App.tsx:27-32, 377`.
- Hủy: `CancellationToken` theo job; `pause` set status Paused + cancel; reporter select cả 2 nhánh cancel —
  `download.rs:77-84, 197-200, 237-239`.

### Inferences / edge cases
- **File rất lớn**: `set_len` pre-allocate toàn bộ dung lượng ngay lập tức — không kiểm tra dung lượng đĩa
  trống trước; hết đĩa chỉ biểu hiện thành lỗi `Io` khi ghi.
- **Checksum fail** không tự tải lại: job chuyển Error, `.part` đã xoá — người dùng phải bấm "Tiếp tục"
  (lúc đó tải lại từ đầu vì `.part` không còn). Một lần bấm tay có thể tự động hoá.
- **Không aggregate speed/ETA** toàn hàng đợi — chỉ từng dòng; `finish` phát speed 0 làm cột tốc độ nhảy về "—".
- **Backoff không jitter** + không respect `Retry-After` header của 429.
- Pause giữa chừng lưu `downloaded` mỗi 500ms nên mất tối đa ~0.5s tiến độ — chấp nhận được.
- Job không có `size` bị `enqueue` bỏ qua im lặng (`commands.rs:114`) — không có thông báo.

### Gaps
- Chưa có test tích hợp cho vòng retry/backoff và đường MD5-mismatch (tests hiện tại chỉ: extract_id,
  sanitize, playback parse, probe/range stream, migration DB — `README.md:198-207`).

## 4. drive.rs — Drive API v3

### Takeaway
Đúng 2 nhóm hàm: metadata (get files.get, duyệt thư mục bằng/files.list đệ quy theo stack, pageSize 1000,
đủ pageToken, `orderBy name_natural`, fields tối thiểu) và tải (Range qua `alt=media` hoặc qua URL stream
có chữ ký + UA Chrome). Duyệt thư mục là **tuần tự từng folder một call API** — ổn cho vài chục folder,
chậm cho cây lớn.

### Cited Findings
- Fields lấy: `id,name,mimeType,size,md5Checksum,capabilities/canDownload,shortcutDetails/targetId` —
  `drive.rs:14-15`.
- `resolve` (`drive.rs:145-168`): giải shortcut 1 bước (không theo chain); folder → `walk_folder`;
  file Google Docs/Sheets → báo lỗi "không phải video"; file thường → trả 1 mục `rel_dir = ""`
  (**không truy parent folder**).
- `walk_folder` (`drive.rs:170-211`): stack DFS, mỗi folder query `'{id}' in parents and trashed = false`,
  `pageSize=1000`, `orderBy=name_natural`, `supportsAllDrives` + `includeItemsFromAllDrives`, vòng
  `nextPageToken` đầy đủ — phân trang tối ưu. Chỉ giữ item `video/*`; folder đẩy stack với `rel_dir` mới;
  **file không-phải-video trong folder bị bỏ qua im lặng**.
- `send`: 401 → `auth.invalidate` + thử lại đúng 1 lần — `drive.rs:103-125`.
- `check`: 404 → "Không tìm thấy file…", 403 + body chứa `cannotDownloadFile` → "Chủ sở hữu không cho phép
  tải", còn lại parse `error.message` — `drive.rs:295-311`.
- Stream: `probe_stream` dùng `Range: bytes=0-0` đọc `Content-Range`/`Content-Length` — `drive.rs:235-265`;
  `open_stream_range` trả thông báo tiếng Việt thân thiện khi 403 (URL hết hạn, hướng dẫn xoá job + bắt lại) —
  `drive.rs:267-292`; UA Chrome hardcode (Chrome/159) — `drive.rs:16-19`.
- `extract_id`: nhận ID trần ≥20 ký tự, query `?id=`, path segment `/d/` hoặc `/folders/`; host kiểm bằng
  `ends_with("google.com")` — `drive.rs:313-332`.

### Inferences / edge cases
- `ends_with("google.com")` cho phép `evilgoogle.com` lọt qua (không kiểm exact/subdomain) — lỗi validate
  nhỏ, chỉ relevance bảo mật vì ID đã được check lại bằng regex ký tự.
- Folder rỗng hoặc folder chỉ chứa non-video → `preview` trống, không có thông báo "0 video".
- Duyệt cây sâu/nhiều folder = N+1 calls tuần tự; mỗi link folder lớn là một chuỗi await.
- Resolve 200 link tuần tự (`commands.rs:86-97`) — không `join_all`/semaphore.

### Gaps
- Không biết giới hạn tốc độ Drive API thực tế khi resolve cây lớn (chưa có số liệu runtime).

## 5. viewer.rs — Chrome/CDP (633 dòng)

### Takeaway
Mở Chrome với `--remote-debugging-port=9222` + `--user-data-dir=<app_data>/chrome-profile`, tạo tab mới,
`Network.enable` + disable cache, chờ request `*/playback?auditContext=…`, đọc body qua `Network.getResponseBody`,
parse `progressiveTranscodes` (depth 8), lấy URL theo `qualityLabel` 360/720/1080, ưu tiên 1080p. Timeout
180s do caller đặt (`commands.rs:256-261`).

### Cited Findings
- Tìm Chrome: env `DRIVE_CHROME_PATH` → danh sách Chrome/Chromium/Edge/Brave theo OS — `viewer.rs:151-205`;
  launch với `--new-window about:blank`, Windows `CREATE_NO_WINDOW` — `viewer.rs:207-227`.
- Tái sử dụng Chrome có sẵn: nếu `http://127.0.0.1:9222/json/version` ready thì dùng luôn, không mở Chrome
  mới (`DRIVE_CDP_PORT` đổi port) — `viewer.rs:421-465`; README xác nhận hành vi này — `README.md:105-107`.
- CDP session: `Network.enable`, `Network.setCacheDisabled`, `Page.navigate`; bắt `Network.requestWillBeSent`
  khớp `is_playback_url` (https, kết thúc `/playback`, query bắt đầu `auditContext`, không `#`/space) —
  `viewer.rs:30-41`; `loadingFinished`/`requestServedFromCache` → `getResponseBody`; hỗ trợ body base64 —
  `viewer.rs:277-401`.
- Parse: `find_progressive_transcodes` quét đệ quy depth 8; map `qualityLabel` chứa 1080/720/360, fallback
  itag 18/22/37; **bỏ 480p, 144p và mọi adaptive formats**; URL phải thuộc host `google.com|googleusercontent.com|googlevideo.com` —
  `viewer.rs:44-149`.
- `best_quality`: 1080p → 720p → 360p — `viewer.rs:141-149`.
- Quality chỉ có 3 nhãn; `api.ts:62-66` tài liệu `"360p" | "720p" | "1080p"`.
- Timeout: 180s truyền từ `download_via_viewer` (`commands.rs:256-261`); message hướng dẫn đăng nhập + bấm Play —
  `viewer.rs:270-275`.
- Nhiều video cùng lúc: mỗi lần bấm "Tải qua trình xem" là 1 invoke riêng; `busy` chỉ khoá nút của chính file
  đó (`App.tsx:292-293`) nên 2 file có thể capture song song trên cùng 1 Chrome/port (2 tab khác nhau) —
  không có lock, chưa được test.

### Inferences / edge cases
- Sau khi bắt được luồng, **tab không đóng, Chrome không tắt** — người dùng tự đóng (HUONG_DAN:55-56);
  không có `Page.close`/`Target.closeTarget` trong code.
- `getResponseBody` có thể fail (body bị evict) — response lỗi chỉ bị bỏ qua âm thầm, chờ tiếp tới 180s.
- Matching URL playback khá chặt theo pattern Drive hiện tại; Drive đổi endpoint là mất khả năng bắt.
- Profile Chrome đăng nhập **tách biệt** với OAuth của app → người dùng đăng nhập Google 2 lần
  (HUONG_DAN:50-52 xác nhận đây là trải nghiệm thật).
- Stream URL có chữ ký, hết hạn theo thời gian; job viewer resume sau vài ngày → 403 → hướng dẫn xoá job
  bắt lại thủ công (`drive.rs:281-285`, README:110-111, 191).

### Gaps
- Không chạy thực nghiệm nhiều video viewer song song; không biết Chromium/Edge/Brave bắt playback đều hoạt động.

## 6. db.rs — SQLite

### Takeaway
Một connection `Mutex<Connection>`, WAL, 4 bảng: `accounts`, `jobs` (kèm `stream_url` ẩn, `chunk_size`
snapshot), `chunks` (khúc đã xong — nguồn resume), `kv` (settings JSON). Mở app chạy `UPDATE jobs SET
status='queued' WHERE status IN ('downloading','verifying')` để phục hồi việc dở, rồi `pump()` —
**khôi phục sau khi tắt app hoạt động** (trừ job viewer có thể mất stream URL vì hết hạn).

### Cited Findings
- Schema + recovery SQL — `db.rs:124-155`; migration thêm cột `stream_url` cho DB cũ — `db.rs:156-164`
  (có test — `db.rs:340-384`).
- `Job` serialize: `chunk_size` và `stream_url` là `#[serde(skip)]` — không rò rỉ URL chữ ký ra frontend —
  `db.rs:59-67`.
- `has_active_job`: `dest_path LIKE prefix || '%'` + status not done/skipped — `db.rs:239-248`
  (chống thêm trùng cùng file + cùng cây thư mục).
- `dest_in_use`: job chưa xong cùng `dest_path` — `db.rs:250-257`.
- Settings lưu JSON trong `kv`, đọc về luôn `.clamped()`, default nếu corrupt — `db.rs:314-323`.
- `clear_finished` xoá jobs done/skipped (chunks đã được xoá lúc `finish`) — `db.rs:282-286`, `download.rs:130-133`.
- Hàng đợi sắp xếp `ORDER BY created_at, rowid` — FIFO — `db.rs:230-237`.

### Inferences / edge cases
- LIKE pattern: đường dẫn chứa `%` hoặc `_` sẽ khớp sai (kỹ thuật, hiếm gặp).
- Job `Error` do stream hết hạn persist `stream_url` đã chết — không có migration/dọn nào phát hiện.
- Bảng `jobs` không giới hạn — done jobs tích luỹ vô hạn tới khi bấm "Xoá mục đã xong" (frontend không có
  auto-cleanup).
- `chunk_size` per-job snapshot: đổi cài đặt giữa chừng không re-chunk job cũ (đúng, nhưng cần hiểu).

### Gaps
- Chưa kiểm thực tế file DB khi crash giữa lúc `mark_chunk` (WAL nên an toàn, chưa test).

## 7. auth.rs — OAuth + keyring

### Takeaway
Chuẩn desktop OAuth: loopback port ngẫu nhiên + PKCE S256 + state, scope `openid email drive.readonly`,
refresh token trong keyring (service `io.downloaddrive.app`, key = email), access token cache trong RAM với
skew 120s, lock refresh per-account, 401 → invalidate + retry 1 lần, `invalid_grant` → NotLoggedIn
(kèm ghi chú refresh token Testing chết sau 7 ngày). **Nhiều tài khoản** hỗ trợ ở tầng data + UI dropdown.

### Cited Findings
- Login đầy đủ: bind `127.0.0.1:0`, verifier 64 byte, challenge S256, state 24 byte — `auth.rs:101-127`;
  kiểm scope trả về, thiếu refresh token → báo lỗi rõ — `auth.rs:144-151`; userinfo lấy email — `auth.rs:153-161`.
- Trang kết quả tiếng Việt phục vụ trên chính listener — `auth.rs:267-320`; bỏ qua request phụ (/favicon) —
  `auth.rs:288-292`.
- `access_token`: cache theo hạn + skew; per-account refresh lock tránh stampede; keyring `NoEntry` →
  `NotLoggedIn(email)`; `invalid_grant` → xoá credential + `NotLoggedIn` — `auth.rs:168-216`.
- Logout: revoke phía Google (lỗi mạng không chặn) + xoá keyring + row trong accounts — `auth.rs:223-234`,
  `commands.rs:63-67`.
- Client ID/secret từ env runtime, fallback `option_env!` lúc build (build.rs đọc `.env`) — `auth.rs:72-93`;
  thiếu → `MissingClient` với message hướng dẫn — `error.rs:5-6`.
- Chế độ Testing: refresh token 7 ngày — ghi ở `auth.rs:204` và HUONG_DAN_SU_DUNG.md:20-23, 131-134.
- Nhiều tài khoản: `accounts` table PK email — `db.rs:128-131, 174-190`; UI select + "Thêm tài khoản" +
  "Đăng xuất" (đăng xuất tài khoản đang chọn) — `App.tsx:180-198`.

### Inferences / edge cases
- `prompt=consent` mỗi lần login → luôn xin lại toàn bộ scope (hơi thừa nhưng an toàn).
- Job của tài khoản bị logout/xoá token vẫn nằm trong hàng đợi → fail `NotLoggedIn` khi tải (không có kiểm
  tra lúc enqueue/pump).
- Không có UI hiện trạng thái "đăng nhập còn hạn không" cho từng tài khoản — chỉ biết khi API chết.

### Gaps
- Không xác nhận hành vi nhiều tài khoản chia sẻ cùng `chrome-profile` của viewer (viewer chỉ đăng nhập 1
  tài khoản Google trong Chrome — job viewer của account thứ 2 có thể capture bằng tài khoản khác trong Chrome).

## 8. Frontend (App.tsx 451 dòng, api.ts 88 dòng, styles.css 77 dòng)

### Takeaway
UI một trang, 4 khối: topbar tài khoản, card "Link Google Drive" (textarea + preview table + nút tải),
card "Tiến độ tải" (bảng + pause/resume/mở/xoá), card cài đặt collapsible. Trạng thái là ~12 useState rời;
thông báo lỗi là **1 `.alert` đỏ duy nhất ở top** (String(e)), notice vàng 1 chỗ, lỗi từng job chỉ hiện
dưới dạng tooltip trên tag trạng thái.

### Cited Findings
- State list: `accounts, account, links, destDir, preview, resolveErrors, jobs, speeds, settings, busy,
  message, notice` — `App.tsx:43-54`. `busy` là 1 string label — các thao tác song song khác label không chặn nhau.
- `run(label, fn)` bọc try/catch → `setMessage(String(e))` — `App.tsx:81-92`; lỗi Tauri trả về là string
  serialize từ `AppError` (`error.rs:50-55`) nên alert hiện text Rust gốc ("Lỗi mạng: …", "Drive trả lỗi 404: …").
- Lỗi job: `<span className="tag" title={j.error}>` — chỉ tooltip — `App.tsx:379`.
- Lỗi từng link: bảng preview, dòng lỗi `tag err` — `App.tsx:305-314`.
- Cảnh báo chưa chọn thư mục: text vàng cạnh "Lưu vào" — `App.tsx:254-259`; `ensureDestDir` hỏi lại lúc
  tải, huỷ hộp thoại → notice vàng — `App.tsx:129-145`.
- Hướng dẫn dùng ngay trong app (details mở đầu) 5 bước — `App.tsx:206-237`; viewer-hint dưới preview —
  `App.tsx:319-325`.
- `lineCount` đếm dòng **bắt đầu bằng "http"** — `App.tsx:170-173` — trong khi backend `extract_id` chấp nhận
  ID trần (`drive.rs:317-319`): người dùng dán ID trần sẽ không được bật nút "Kiểm tra link" (bất nhất).
- `start()` gửi `preview.filter(canDownload)` — `App.tsx:146-147` (backend lọc lại lần nữa — trùng lặp vô hại).
- Settings form: 3 input number min/max, nút "Lưu" — `App.tsx:411-448`; không validate phía frontend
  (chỉ backend clamp).
- Progress bar 100px, % + tốc độ + ETA theo từng dòng — `App.tsx:361-404`; tốc độ chỉ hiện khi status
  `downloading` — `App.tsx:363`.
- `isVideoFile`: MIME `video/*` hoặc đuôi tệp — dự phòng octet-stream — `App.tsx:35-40`; chỉ dùng để hiện
  nút viewer + hint.
- Không có: pause-all/resume-all, tổng tốc độ, hệ thống notification khi xong, kéo-thả link, phím tắt,
  phân loại/sắp xếp jobs, phân trang jobs.

### Inferences
- 1 alert global + busy label đơn giản = thao tác thứ 2 trong khi thao tác 1 đang chạy chỉ chặn được
  những nút check đúng label đó; trải nghiệm "1 người 1 thao tác tại một lúc" là mặc định thiết kế.
- Mọi thứ state đều React-local; jobs sync qua event + `refreshJobs` gọi tay sau mỗi mutation.

### Gaps
- Không có E2E test frontend; chưa đánh giá a11y (bảng, contrast) ngoài CSS.

## 9. Danh sách ma sát / khoảng trống cụ thể

### Takeaway
~25 điểm ma sát chia 4 nhóm: (A) thủ công hoá — bước nào app có thể tự làm; (B) tự phục hồi — case đang
handle bằng "bảo người dùng bấm tay"; (C) đúng/sai edge cases; (D) hiệu năng.

### A. Thủ công có thể tự động hoá (trục "chủ động")
1. **4 bước bấm tay**: paste → Kiểm tra link → Chọn thư mục → Bắt đầu tải (App.tsx:132-151) — resolve có thể
   auto-chạy (debounce) và auto-enqueue file `canDownload=true`.
2. **Tải qua trình xem là per-file**: không có nút "tải hết video chỉ-xem trong preview"; mỗi file 1 lần
   bấm + 180s chờ (`commands.rs:232-286`) — thiếu hàng đợi viewer batch.
3. **canDownload=false không tự route sang viewer**: preview hiện tag "Chủ sở hữu không cho tải" nhưng
   người dùng phải tự đọc và bấm viewer — app biết sẵn `canDownload` (`drive.rs:79-82`).
4. **Stream URL hết hạn không tự bắt lại**: lỗi 403 chỉ gợi ý text xoá + bấm lại (`drive.rs:281-285`);
   app giữ đủ `file_id` + `name` trong Job để tự re-capture.
5. **Checksum fail không tự tải lại** (`download.rs:249-253`) — cần 1 lần bấm "Tiếp tục".
6. **Login kép**: OAuth app + đăng nhập Google trong Chrome profile viewer (`auth.rs` vs `viewer.rs`) —
   không cách nào đồng bộ (profile Chrome chỉ có cookie, không cách nào inject token một cách sạch).

### B. Tự phục hồi / resilience
7. **App tắt giữa chừng**: Drive API job resume tốt (chunks + `.part`, `db.rs:154`); job viewer resume có thể
   chết vì URL hết hạn mà không biết trước (`stream_url` lưu bất động — `db.rs:144`).
8. **Thư mục lưu bị xoá/đổi giữa chừng**: `create_dir_all` tạo lại parent (`download.rs:160-162`) nhưng
   path cũ trong Job không cập nhật nếu người dùng đổi dest; `dest_in_use`/`has_active_job` dựa string path.
9. **Tài khoản bị logout/đổi token trong lúc có job pending** → lỗi `NotLoggedIn` khi tải, không cảnh báo sớm.
10. **Resolve lỗi NotLoggedIn dừng cả batch** (`commands.rs:93-95`) — link hợp lệ phía sau không được thử.

### C. Edge cases đúng/sai
11. **File không có `size`** bị `enqueue` bỏ qua im lặng — `commands.rs:114`; không file nào được tạo,
    không lỗi nào.
12. **Folder chỉ chứa non-video / folder rỗng** → preview rỗng, không lý do (`drive.rs:196-203, 200`).
13. **ID trần dán vào textarea**: backend chấp nhận (`drive.rs:317`) nhưng `lineCount` không đếm → nút disabled
    (`App.tsx:170-173`).
14. **MAX_LINKS=200 cắt im lặng** (`commands.rs:80`).
15. **Tên file**: không giới hạn độ dài (255 byte ext4 / 260 Windows), Windows reserved names (CON…),
    collision hoa/thường trên Windows; `sanitize_name` chỉ thay 9 ký tự + control (`drive.rs:334-350`).
16. **pick_dest "cùng dung lượng = file cũ"** (`commands.rs:155-156`) — file khác chủ cùng size bị nhận
    "Đã có sẵn".
17. **`extract_id` host check `ends_with("google.com")`** — `evilgoogle.com` lọt (`drive.rs:321`).
18. **Nhiều file cùng lúc + 2 đường tải**: video cùng file qua API và viewer → 2 cấu trúc dest khác nhau
    (subfolder vs phẳng) — không nhất quán.
19. **`.part` pre-allocate toàn bộ size** (`download.rs:174`) — đĩa đầy mới biết; file 100GB chiếm 100GB ngay.
20. **Hai lần tải cùng link**: chặn khi còn job active (`has_active_job`); job Done rồi dán lại → pick_dest
    thấy cùng size → Skipped ("Đã có sẵn") — hành vi đúng nhưng người dùng thấy lạ.

### D. Hiệu năng / quan sát
21. **Resolve tuần tự** theo link (`commands.rs:86-97`) và **duyệt folder tuần tự** (`drive.rs:179`) —
    cây lớn/chùm link chậm.
22. **Không tổng tốc độ/ETA** toàn app; speed=0 lúc finish (`download.rs:135-138`).
23. **Jobs done không tự dọn** — bảng phình (`db.rs:282-286`, chỉ xoá tay).
24. **Viewer không đóng tab/Chrome sau khi bắt được** (`viewer.rs` không có close call).
25. **Backoff không jitter, không đọc `Retry-After`** (`download.rs:284`).

### Inferences
- Trục (c) "thư mục chủ động" hội tụ về 3 việc: (i) tự resolve-on-paste, (ii) tự suy ra thư mục gốc theo
  cây Drive (kể cả cho link file đơn lẻ và viewer path), (iii) tự tạo thư mục + ghi nhớ theo từng link/folder.
- Lower bound sửa là nhỏ: `resolve_links` đã trả `rel_dir`; chỉ `download_via_viewer` thiếu rel info và
  `resolve` cho file đơn lẻ không có parent chain.

### Gaps
- Chưa có số liệu thực nghiệm cho #1, #21 (cần instrument).

## 10. Nếu thêm "tạo thư mục chủ động" (mirror cây Drive, tự tạo/đề xuất nơi lưu) — cần sửa gì

### Takeaway
Mirror cây đã **nửa có sẵn** cho Drive API path (`rel_dir` → `commands.rs:118`). Phần thiếu: (1) viewer path
không truyền rel info, (2) link file đơn lẻ không có parent folder, (3) không có UI/settings cho chế độ
"tự tạo subfolder theo cây", (4) auto-dest gợi ý cần tên folder gốc.

### Cited Findings (điểm chạm theo file)
- **`src-tauri/src/drive.rs`**:
  - `resolve` cho file đơn lẻ trả `rel_dir = ""` (`drive.rs:167`) — cần lấy parents folder
    (`parents` field trong `FILE_FIELDS` `drive.rs:14-15` hoặc thêm call `files.get` fields=parents) và dựng
    rel_dir từ danh sách tên (mỗi tên đi qua `sanitize_name` — `drive.rs:335`).
  - `walk_folder` đã sinh `rel_dir` chuẩn — không cần sửa nếu giữ nguyên ngữ nghĩa.
  - Nếu muốn mirror cả non-video hoặc tạo folder rỗng: sửa filter `video/` tại `drive.rs:200`.
- **`src-tauri/src/commands.rs`**:
  - `enqueue` (`commands.rs:101-139`) — đã fold rel_dir; thêm option "flatten vs mirror" nếu cần settings;
    `pick_dest` (`commands.rs:141-161`) là chỗ hiện tại quyết định tên file — logic "đề xuất tên thư mục"
    (vd theo ngày/tên folder) đặt ở đây hoặc trước đó.
  - `download_via_viewer` (`commands.rs:232-286`) — thêm tham số `relDir` (frontend có sẵn trong
    `DriveFile` — `api.ts:16`) rồi fold giống `commands.rs:118` thay vì bỏ vào thẳng `base` (`commands.rs:264-267`).
  - `resolve_links` (`commands.rs:69-99`) — điểm hook cho auto-resolve: nếu muốn backend tự trả kèm
    "gợi ý thư mục" (tên folder gốc + số video) thì thêm vào `ResolveResult` (`commands.rs:36-40`).
- **`src-tauri/src/db.rs`**:
  - `Settings` (`db.rs:70-77`) — thêm khoá mới (vd `mirror_structure: bool`) nếu muốn bật/tắt; clamp ở
    `db.rs:90-97`.
  - `has_active_job`/`dest_in_use` (`db.rs:239-257`) — prefix LIKE đã hoạt động theo cây, kiểm tra lại nếu
    đổi cấu trúc dest.
- **`src/api.ts`**: thêm field `relDir?`/tuỳ chọn enqueue (`api.ts:74-75`), `Settings` type (`api.ts:55-60`),
  kết quả resolve mở rộng (`api.ts:19-22`).
- **`src/App.tsx`**:
  - `resolve` (`App.tsx:132-137`) — auto-call khi dán + debounce; hiển thị gợi ý "Lưu vào <dest>/<Folder>".
  - `start`/`downloadViaViewer` (`App.tsx:139-168`) — truyền relDir, và (chế độ chủ động) bỏ qua bước bấm
    "Bắt đầu tải" cho file canDownload.
  - `chooseDir` (`App.tsx:115-127`) — nơi đặt default đề xuất.
- **`src-tauri/src/download.rs`**: không bắt buộc sửa — `create_dir_all` theo parent đã có
  (`download.rs:160-162`); nếu muốn tạo trước toàn bộ cây lúc enqueue thì thêm vào `commands.rs` enqueue.

### Inferences
- diffs dự kiến nhỏ nhất: `download_via_viewer` + `api.ts` + `App.tsx` (truyền relDir — 3 chỗ nhỏ) là足以
  đồng nhất mirror cho cả 2 engine; phần "file đơn lẻ cũng có cây" cần 1 extra `files.get`/parents trong
  `drive.rs::resolve` (chi phí 1 API call/link).
- Rủi ro cần kiểm: `sanitize_name` áp cho tên folder Drive rồi join path (đã có sẵn) nhưng Windows path
  length cộng dồn theo độ sâu cây — nên cân nhắc giới hạn độ sâu.

### Gaps
- Chưa quyết định được ngữ nghĩa mong muốn của người dùng ("mirror tuyệt đối" vs "chỉ folder gốc") — cần
  product decision, code chỉ cho thấy 2 chế độ đang tồn tại: mirror (folder link) và flatten (file link, viewer).

## Phụ: bức tranh tổng (đọc nhanh cho report writer)

| Layer | File | Vai trò |
|---|---|---|
| Commands | `src-tauri/src/commands.rs` (335) | 14 lệnh Tauri, `pick_dest`, chống trùng |
| Engine | `src-tauri/src/download.rs` (358) | queue, chunk/Range, resume, retry, MD5, rename, progress event |
| Drive API | `src-tauri/src/drive.rs` (437) | files.get/list, walk_folder, extract_id, sanitize, stream probe/range |
| Viewer | `src-tauri/src/viewer.rs` (633) | Chrome CDP, bắt `/playback`, parse transcodes |
| DB | `src-tauri/src/db.rs` (385) | SQLite WAL: accounts/jobs/chunks/kv, recovery |
| Auth | `src-tauri/src/auth.rs` (326) | OAuth PKCE loopback, keyring, refresh |
| Error | `src-tauri/src/error.rs` (57) | enum lỗi + `is_retryable` |
| Wiring | `src-tauri/src/lib.rs` (71) | setup, http client, pump lúc khởi động |
| UI | `src/App.tsx` (451), `src/api.ts` (88), `src/styles.css` (77) | 1 trang, 4 card |

Tests hiện có: extract_id/sanitize (`drive.rs:352-370`), stream probe/range mock server (`drive.rs:372-436`),
viewer parse/allowlist (`viewer.rs:488-632`), DB migration (`db.rs:336-384`), preview URL + viewer filename
(`commands.rs:301-334`). Không có test cho `pick_dest`, retry loop, MD5 mismatch, auto-recovery.

Env vars: `GOOGLE_CLIENT_ID/SECRET` (build.rs nhúng từ `.env`), `DRIVE_CHROME_PATH`, `DRIVE_CDP_PORT`
(`README.md:60-68`).