# Best practices tải & UX — Tauri 2 + Drive API + download manager trưởng thành

> Bối cảnh: app đã có (đọc từ README.md): chia khúc HTTP Range + `<name>.part` + bảng `chunks` trong SQLite (resume sau restart), N video song song × M luồng/video, retry backoff (5 lần, 429/5xx/timeout), kiểm MD5 với `md5Checksum`, ghi nhớ thư mục gần nhất + settings, duyệt đệ quy folder, CDP capture cho video chỉ-xem, reveal-in-folder, tự đổi tên ` (1)` khi trùng. Research tập trung vào phần **hơn** hiện có.

---

## 1. Tauri 2 patterns cho app tải file dài hạn

### Takeaway
App tải video là ứng viên "kinh điển" cho 4 pattern có sẵn của Tauri 2: **system tray** (chạy nền khi người dùng đóng cửa sổ), **plugin notification** (báo xong/lỗi), **plugin window-state** (nhớ cửa sổ), **plugin updater** (chỉ khi phát hành release). Progress streaming nên đi qua **events global** (vì tiến độ thuộc về job, không thuộc một lệnh invoke nào) nhưng throttle ở mức ~1 lần/giây hoặc 1 lần/nguyên百分 số.

### Cited Findings

**Background/long-running tasks & progress streaming**
- Tauri 2 commands `async` chạy trên async runtime riêng qua `async_runtime::spawn`, không chặn main thread; blocking thuần (checksum lớn, I/O đồng bộ) nên vào `tokio::task::spawn_blocking` — [v2.tauri.app/develop/calling-rust](https://v2.tauri.app/develop/calling-rust/)
- Event system (`app.emit`) phù hợp khi "small amounts of data need to be streamed" hoặc multi-consumer; payload là JSON string, không có capabilities kiểm soát — **Channels** (`tauri::ipc::Channel`) là cơ chế "designed to be fast and deliver ordered data… used internally for streaming operations such as download progress" — [v2.tauri.app/develop/calling-frontend](https://v2.tauri.app/develop/calling-frontend/)
- docs.rs `Channel`: "A command can only resolve once, so a channel is how you push an arbitrary number of messages to the JavaScript side **after the command returned**: download progress…" — [docs.rs tauri::ipc::Channel](https://docs.rs/tauri/latest/tauri/ipc/struct.Channel.html)
- Pattern thực tế trong app thật (fluux-messenger): emit progress **tối đa 1 lần mỗi nguyên số phần trăm** khi biết Content-Length, cộng 1 event cuối; ghi chú "never on the main thread" — [github.com/processone/fluux-messenger download.rs](https://github.com/processone/fluux-messenger/blob/58345900/apps/fluux/src-tauri/src/download.rs)
- Pattern "work nobody waits for": command return ngay + `async_runtime::spawn` + emit event khi xong — [urhoba.net: Async Tauri Commands](https://www.urhoba.net/en/post/tauri-async-commands-channel)

**System tray**
- Tray là core của crate `tauri` (feature `tray-icon`), không cần plugin: `TrayIconBuilder`, menu context, `show_menu_on_left_click(false)`, update runtime `set_tooltip`/`setTitle` (VD "3 đang tải") qua `tray_by_id` — [v2.tauri.app/learn/system-tray](https://v2.tauri.app/learn/system-tray/)
- Linux: icon có thể không hiện nếu không set menu; `setTitle` không hỗ trợ Windows, `setTooltip` không hỗ trợ Linux (giới hạn nền tảng) — [v2.tauri.app/learn/system-tray](https://v2.tauri.app/learn/system-tray/)

**Notifications**
- `tauri-plugin-notification`: flow chuẩn là `isPermissionGranted()` → `requestPermission()` → `sendNotification({title, body})`; gọi được từ **Rust** (`app.notification().builder()…show()`) nên backend tự bắn notification khi job xong/lỗi không cần frontend — [v2.tauri.app/plugin/notification](https://v2.tauri.app/plugin/notification/)
- Windows: chỉ hoạt động cho app đã cài đặt (dev hiện tên PowerShell) — cùng nguồn

**Window state**
- `tauri-plugin-window-state`: tự nhớ size/position/maximized/fullscreen/visible, lưu khi app exit, restore khi window ready; tip chống flash: tạo window với `visible: false`, plugin tự show khi restore — [v2.tauri.app/plugin/window-state](https://v2.tauri.app/plugin/window-state/)

**Autostart & Updater**
- `tauri-plugin-autostart`: `enable()/disable()/isEnabled()` — [v2.tauri.app/plugin/autostart](https://v2.tauri.app/plugin/autostart/)
- `tauri-plugin-updater`: bắt buộc **ký artifact** (keypair `tauri signer generate`, không tắt được); dùng được **static JSON trên GitHub Releases** (`https://github.com/user/repo/releases/latest/download/latest.json`), không cần server riêng; endpoints hỗ trợ biến `{{target}}/{{arch}}/{{current_version}}`; restart sau update là **tùy chọn** (không bắt buộc relaunch ngay) — [v2.tauri.app/plugin/updater](https://v2.tauri.app/plugin/updater/)

### Inferences
- **Xếp hạng theo giá trị cho app này**: (1) **tray + close-to-tray** — download là việc chạy dài, người dùng phải mở cửa sổ suốt là pain point lớn nhất; (2) **notification** từ Rust khi job xong/lỗi (kể cả khi app ở tray); (3) **window-state** — rẻ, 1 dòng builder; (4) **updater** — đáng làm chỉ khi có phát hành release (static JSON trên GitHub là đủ); (5) **autostart** — thấp, chỉ nếu muốn "mở app là queue tự chạy" (thực ra queue đã resume được nhờ SQLite nên giá trị thật sự thấp).
- Progress nên là **event global** `job-progress` (không dùng Channel per-invoke) vì job sống song song với một lệnh invoke cụ thể; throttle ~1Hz per job theo pattern fluux (1 lần/nguyên % + event cuối) để không flood IPC.
- Tray menu có thể hiện summary ("2 đang tải · 1 lỗi") + nút Dừng tất cả; `setTitle` trên Windows để hiện badge số.

### Gaps
- Không research sâu single-instance plugin / deep-link protocol (`downloaddrive://` để paste link từ trình duyệt) — chỉ nhắc như khả năng nếu có updater/distribution.
- Không có số liệu benchmark event vs channel cho progress 1kHz-level; chỉ có mô tả định tính từ docs.

---

## 2. Download manager best practices (aria2, yt-dlp, chuẩn resume/integrity)

### Takeaway
Hai "người lớn" (aria2, yt-dlp) hội tụ về đúng mô hình app đang có — chia khúc + resume + `.part`/control file + rename — và thêm 3 thứ đáng học: **checksum end-to-end có quyền re-download từ đầu khi fail**, **min-split-size thay vì kích thước khúc cố định**, và **tách temp dir ≠ home dir** (file hoàn tất mới "đặt chân" vào thư mục cuối). Concurrency 2 tầng (file × connection) chính là mô hình aria2, với cảnh báo: nhiều connection không đảm bảo nhanh hơn và có thể kích hoạt rate limit.

### Cited Findings

**aria2 — control file & resume**
- aria2 theo dõi tiến độ bằng control file `<tên>.aria2` cạnh file; mất control file thì không resume được split download (chỉ `-c` resume được file tuần tự của trình duyệt); `--auto-save-interval` mặc định **60s** (lưu control file định kỳ) — [aria2c manual](https://aria2.github.io/manual/en/html/aria2c.html)
- `--always-resume=true` mặc định: nếu server không cho resume thì **abort** chứ không im lặng tải lại từ đầu — cùng nguồn.
- File được **reserves full size ngay từ đầu** (file 20M xuất hiện liền, có thể chứa gap) → file đúng size vẫn có thể hỏng; dấu hiệu thật là control file hoặc checksum — [brewedbits.dev/command-aria2c](https://brewedbits.dev/command-aria2c/)

**aria2 — checksum & integrity**
- `--checksum=TYPE=DIGEST` (md5/sha-1/sha-256…) áp cho HTTP(S)/FTP; `--check-integrity=true`: hash toàn file chỉ kiểm **sau khi tải xong**, fail thì **re-download from scratch**; exit code 32 — [aria2c manual](https://aria2.github.io/manual/en/html/aria2c.html)
- Metalink chunk checksum cho phép validate **từng khúc trong lúc tải** (`--realtime-chunk-checksum` mặc định true) và sửa khúc hỏng thay vì cả file — cùng nguồn.

**aria2 — concurrency & split**
- 2 tầng: `--max-concurrent-downloads` mặc định **5** (số file song song) × `--split` mặc định **5** + `--max-connection-per-server` mặc định **1** (range 1–16) + `--min-split-size` mặc định **20M** (aria2 không chia range < 2×SIZE) — [aria2c manual](https://aria2.github.io/manual/en/html/aria2c.html); [aria2.org/doc/options](https://aria2.org/doc/options/)
- Cảnh báo: "More connections do not guarantee more speed and may trigger rate limits or violate a provider's terms. Start small…" — [dixon.cx/alt-manpages/aria2c-1](https://dixon.cx/alt-manpages/aria2c-1.html)

**Retry/backoff chuẩn của Google (áp cho cả 2 chế độ)**
- Thuật toán được Google khuyến nghị: wait = `min(2^n + random_ms, maximum_backoff)`, `maximum_backoff` thường **32–64s**; sau khi chạm trần thì retry cố định ở trần đó; có giới hạn tổng số lần — [developers.google.com/workspace/drive/api/guides/quotas](https://developers.google.com/workspace/drive/api/guides/quotas)

**yt-dlp — temp → home, sanitize tên**
- `-P temp:` : "All intermediary files are first downloaded to the temp path and then the final files are moved over to the home path **after download is finished**" (finalization nguyên tử theo nghĩa file cuối chỉ xuất hiện khi xong) — [github.com/yt-dlp/yt-dlp README](https://github.com/yt-dlp/yt-dlp/blob/master/README.md)
- Sanitize tên: `--restrict-filenames` (ASCII, bỏ space/`&`), `--windows-filenames` (ép tương thích Windows: ký tự cấm, độ dài), `--trim-filenames` — cùng nguồn.

### Inferences
- **MD5 kiểm sau khi xong = mô hình aria2 whole-file hash**: đủ tốt, nhưng fail tức là tải lại cả file. Cải tiến rẻ: khi mỗi khúc hoàn tất và ghi vào `chunks`, đã biết offset — có thể (1) lưu `md5` từng khúc? (không, MD5 Drive là whole-file nên không tách được) → kết luận: giữ MD5 whole-file, nhưng khi **MD5 fail** thì app nên tự động discard + re-download thay vì chỉ báo lỗi (aria2 làm vậy; đây là hành vi "tự chữa lành" người dùng kỳ vọng).
- **`.part` đặt cùng thư mục đích** khiến user thấy file ma trong Downloads khi đang tải (aria2/yt-dlp cũng vậy nên chấp nhận được); tùy chọn tốt hơn cho Windows: `.part` trong thư mục app data, rename (cross-device move) khi xong — nhưng cross-device rename = copy, expensive với video 4GB → giữ nguyên hiện trạng (`.part` cùng thư mục) là đúng như aria2.
- **min-split-size thay chunk size cố định**: app cho cấu hình 1–256MB cố định; nên thêm quy tắc "không chia khúc < 2×chunk" như aria2 để file nhỏ không bị 16 request.
- **Giới hạn 16 luồng/video của app trùng đúng trần `-x` của aria2** — xác nhận range 1–16 là vùng an toàn phổ biến; mặc định 4 hợp lý.
- Preallocation: `set_len` trước (như aria2 reserves size) giúp tránh fragmentation/ENOSPC giữa chừng trên NTFS/APFS; hiện README không nói có hay không → đáng kiểm tra.

### Gaps
- Không tìm được bài kỹ thuật đáng tin riêng về **speed smoothing / ETA** (moving average cửa sổ trượt) trong source docs — chỉ là kiến thức chung của IDM/FDM; không có nguồn citable → để nguyên là inference.
- JDownloader 2 / FDM là closed-source; không đào sâu cơ chế auto-organize của chúng (chỉ dựa yt-dlp/aria2 làm chuẩn mở).

---

## 3. Google Drive API v3 — tải lớn, quota, folder đệ quy, "unusual traffic"

### Takeaway
`files.get?alt=media` là đường chính xác cho app (đã dùng đúng); điểm hay hơn: (1) Drive **hỗ trợ Range header trên alt=media** → segmented download là chuẩn chính thức chứ không phải mẹo; (2) quota tính theo **quota units/method** — `files.list` tốn 100 units nên đệ quy folder lớn cần `pageSize=1000` + fields mask; (3) lỗi "unusual traffic" nổi tiếng nhất là do **đưa access_token vào query param** thay vì Authorization header; (4) quota exceeded = `403 userRateLimitExceeded`/`429` → truncated exponential backoff.

### Cited Findings

**Cách tải & Range**
- 4 đường tải blob: `files.get` + `alt=media`; `revisions.get` + `alt=media`; `webContentLink` (browser/redirect); `files.download` (long-running operation, đường duy nhất cho Google Vids) — [developers.google.com/workspace/drive/api/guides/manage-downloads](https://developers.google.com/workspace/drive/api/guides/manage-downloads)
- **Partial download**: "You can specify the portion of the file by using a byte range with the `Range` header… `Range: bytes=500-999`" áp cho `files.get alt=media` (không áp khi export) — cùng nguồn.
- Scope: phải là scope cho phép đọc **content** (`drive.readonly` đủ; `drive.readonly.metadata` không tải được file) — cùng nguồn.
- `webContentLink` trả về khi user có quyền download, "redirect a user to this URL" — cùng nguồn. (Lưu ý từ SO: redirect-based flow là workaround cho trường hợp không gắn được header — app Rust gắn header được nên không cần.)

**Quota (cập nhật 2026)**
- Loại method theo quota units: read (`files.get` không alt=media) = 5; **list (`files.list`) = 100**; edit = 50; **download (`files.download`, `files.export`) = 200**; `files.get` + `alt=media` được tính Light bucket — [developers.google.com/workspace/drive/api/guides/quotas](https://developers.google.com/workspace/drive/api/guides/quotas)
- Trần: 1,000,000 units/phút/project, 325,000 units/phút/user; 1 TiB/ngày (chưa enforce). Vượt → `403: User rate limit exceeded` hoặc `429: Rate limit exceeded` → **truncated exponential backoff** — cùng nguồn.
- Thay đổi 2026: Standard/Scaled tier, billing theo bucket (Light/Medium/Plus/Premium) từ ~2027 — cùng nguồn (chưa ảnh hưởng app 1 người dùng).

**Duyệt folder đệ quy**
- "The Drive API doesn't provide a query operator or parameter to recursively search descendant subfolder trees in a single API call" — phải BFS client-side: list children → lọc folder → lặp — [developers.google.com/workspace/drive/api/guides/search-files](https://developers.google.com/workspace/drive/api/guides/search-files)
- Query chuẩn mỗi folder: `q="'FOLDER_ID' in parents and trashed = false"`, `fields='nextPageToken, files(id, name, mimeType)'`, `pageSize: 1000`; shared drive cần `supportsAllDrives=true` + `includeItemsFromAllDrives=true` — cùng nguồn.
- `pageSize`: max 1000 (vượt bị ép về 1000); **không truyền = mặc định 100 với shared drive** và cả list non-shared; `orderBy=createdTime` dễ timeout trên collection lớn (dùng `modifiedTime desc`) — [reference files.list](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list)
- `corpora`: "Prefer `user` or `drive` to `allDrives` for efficiency"; `allDrives` có thể trả `incompleteSearch:true` — cùng 2 nguồn.
- Fields parameter là FieldMask; `*` wildcard "can lead to negative performance impacts"; nên kết hợp pagination — [developers.google.com/workspace/drive/api/guides/fields-parameter](https://developers.google.com/workspace/drive/api/guides/fields-parameter)

**"Unusual traffic" & lỗi auth**
- Từ 01/01/2020, `alt=media` với **access_token trong query param** không còn được hỗ trợ → phải gửi `Authorization: Bearer` header; không thì trả "Unusual traffic from your computer network" hoặc `403 dailyLimitExceededUnreg` — [stackoverflow.com/questions/60106852](https://stackoverflow.com/questions/60106852/google-drive-api-failing-unusual-traffic-from-your-computer-network)
- Nguyên nhân khác đã ghi nhận: request cùng 1 file 100+ lần/giờ trên cùng mạng → block tạm thời, tự hết — [stackoverflow.com/questions/60284158](https://stackoverflow.com/questions/60284158/google-drive-api-were-sorry-but-your-computer-or-network-may-be-sending)
- File bị dán nhãn abusive (malware): chỉ owner tải được và cần `acknowledgeAbuse=true` — [manage-downloads guide](https://developers.google.com/workspace/drive/api/guides/manage-downloads)
- `429 rateLimitExceeded` fix = exponential backoff; `userRateLimitExceeded` = raise per-user quota / backoff — [guides/handle-errors](https://developers.google.com/workspace/drive/api/guides/handle-errors)

### Inferences
- App Rust đã gắn token bằng header (reqwest) nên không dính bẫy query-param; nhưng **nên phân loại `403` theo `error.reason`** (userRateLimitExceeded vs downloadRestriction vs fileNotDownloadable) thay vì chỉ retry 429/5xx — `403 userRateLimitExceeded` với backoff dài (32–64s, ít nhất vài phút) là ca thật sự có thể gặp khi tải nhiều file song song.
- Nếu app chưa set `pageSize=1000` + fields mask cho files.list đệ quy: đó là optimization số 1 (giảm số round-trip 10 lần + mỗi lần chỉ 100 units); folder tree lớn cũng nên **song song hóa BFS có giới hạn** (VD 4 folder cùng lúc) thay vì tuần tự — nhưng nhớ trần 325k units/user/phút (100 units/list call → ~3.250 list calls/phút, thừa sức).
- Batch get (`/files:batchGet`, tối đa 100 request/HTTP call) đáng dùng cho bước "resolve Links": N file dán cùng lúc → 1 request, giảm 100 units/mỗi 100 file.
- webContentLink + Range là fallback đáng thử khi `alt=media` bị chậm/rate-limit (link có chữ ký, tải qua `drive.google.com` thay vì `googleapis.com`) — nhưng cần xác nhận thực nghiệm; docs không nói Range hoạt động trên webContentLink → đánh dấu "chưa kiểm chứng".

### Gaps
- Không tìm thấy đặc tả chính thức về **giới hạn tốc độ byte/giây của Drive** (chỉ có quota units) — "download speed limit" chỉ là kinh nghiệm cộng đồng.
- `supportsAllDrives` + `driveId` cho folder thuộc shared drive: app hiện xử lý ra sao chưa kiểm tra trong `drive.rs`.

---

## 4. UX cho queue-based downloader "mượt"

### Takeaway
Chuẩn chung của các app trưởng thành: progress có **tốc độ tức thời + EMA làm mượt + ETA**, pause/resume per-job, auto-retry có phân loại lỗi, **notification OS khi xong** (kể cả app ở tray), reveal-in-folder, và input bằng **kéo-thả link**. Phần clipboard-monitoring/tự phát hiện link copy là tính năng của IDM/FDM — app Tauri làm được bằng `tauri-plugin-clipboard-manager` nhưng đây là phần "additive" (xem Gaps).

### Cited Findings
- Tauri docs: event system cho "small amounts of data"; **channel cho ordered, high-throughput** — [v2.tauri.app/develop/calling-frontend](https://v2.tauri.app/develop/calling-frontend/)
- Pattern fluux: progress emit **1 lần/nguyên số %** + final event (chống flood IPC khi nhiều job) — [github.com/processone/fluux-messenger](https://github.com/processone/fluux-messenger/blob/58345900/apps/fluux/src-tauri/src/download.rs)
- Tray runtime: `set_tooltip`/`set_title` ("3 unread messages") để hiện trạng thái queue không cần mở app — [v2.tauri.app/learn/system-tray](https://v2.tauri.app/learn/system-tray/)
- Notification permission flow + gửi được từ Rust — [v2.tauri.app/plugin/notification](https://v2.tauri.app/plugin/notification/)
- aria2: `--auto-file-renaming`, `--allow-overwrite`, auto-save control file 60s; `-c` chỉ resume khi server hỗ trợ, không thì abort (tránh resume hỏng) — [aria2c manual](https://aria2.github.io/manual/en/html/aria2c.html)
- yt-dlp: `--print after_move:filepath` (biết tên cuối sau rename/post-processing), temp→home — [README](https://github.com/yt-dlp/yt-dlp/blob/master/README.md)

### Inferences
- **Tốc độ/ETA**: hiển thị 2 số — instant (cửa sổ ~3–5s) và smoothed (EMA hệ số ~0.8); ETA = (bytes còn / smoothed). Không có nguồn citable riêng cho công thức này (pattern chung IDM/FDM) — coi là chuẩn cộng đồng.
- **Pause/resume per-job**: app đã có; bổ sung "Tạm dừng tất cả / Tiếp tục tất cả" trên tray menu — gần như miễn phí vì đã có lệnh per-job.
- **Notification khi xong** nên kèm hành động mở file (macOS/Windows notification action không đồng nhất giữa plugin Tauri — actions là mobile-only theo docs) → thay bằng convention: click notification = focus app; nút "Mở" trong app.
- **Kéo-thả link**: Tauri webview có file-drop; drag **text/URL** từ trình duyệt cần `onDrop` với `text/uri-list` — khả thi thuần frontend, không plugin.
- **Clipboard monitoring**: `tauri-plugin-clipboard-manager` có `readText()` (polling) — không tìm thấy API "clipboard change event" chính thức trong docs đã đọc → poll 1–2s khi app focused, phát hiện regex Drive URL → hiện toast "Thêm vào hàng đợi?". Chi phí/tránh ồn: chỉ hiện toast, không tự enqueue.
- **Dark/light**: Tauri có `window.theme()` + event theme changed; low effort, nice-to-have.

### Gaps
- Không có nguồn chính thức nào cho "clipboard change listener" trong hệ Tauri (chỉ biết clipboard-manager có readText polling) — cần kiểm tra API surface của plugin.
- Không research sâu cơ chế LinkCapture của IDM/FDM (closed-source) để so sánh.

---

## 5. Tạo thư mục chủ động: mirror cây thư mục vs output template

### Takeaway
Hai pattern đã chứng minh: (a) **yt-dlp output template** — đường dẫn suy ra từ metadata, tự tạo thư mục thiếu; (b) **temp dir → home dir** — file chỉ xuất hiện ở nơi cuối khi hoàn tất. Với app này, **mirror cây Drive là lựa chọn đúng** khi người dùng dán link thư mục (Drive API đã trả `parents` — ánh xạ parent ID → local subfolder là miễn phí), còn template kiểu `%(uploader)s` chỉ có ý nghĩa với link lẻ; cách tối ưu nhất là **mặc định mirror, cho phép override bằng template đơn giản `{folder}/{name}`**.

### Cited Findings

**yt-dlp — template & auto-create thư mục**
- Output template chứa path phân cấp: `-o "%(playlist)s/%(playlist_index)s - %(title)s.%(ext)s"` — "Any missing directory will be automatically created for you" — [README](https://github.com/yt-dlp/yt-dlp/blob/master/README.md)
- Default template: `%(title)s [%(id)s].%(ext)s`; field không tồn tại → placeholder `NA` (`--output-na-placeholder`) — cùng nguồn.
- Sanitize theo nền tảng: `--restrict-filenames` (ASCII, không space/`&`), `--windows-filenames` (ép an toàn Windows), `--trim-filenames LENGTH` — cùng nguồn.

**aria2 — control file cạnh file, auto-rename**
- Control file đặt cùng thư mục file đích, xóa khi xong; `--auto-file-renaming`, `--allow-overwrite` kiểm soát xung đột tên — [aria2c manual](https://aria2.github.io/manual/en/html/aria2c.html)

**Drive API — dữ liệu để mirror**
- `files.list` trả `parents` (mảng ID); query `'ID' in parents and trashed=false` — [search-files guide](https://developers.google.com/workspace/drive/api/guides/search-files); fields mask cho phép lấy `files(id, name, mimeType, parents, md5Checksum, size, capabilities/canDownload)` — [fields-parameter guide](https://developers.google.com/workspace/drive/api/guides/fields-parameter) (không tìm được đoạn docs citable nói tường minh parents là field mặc định của list, nhưng query operators dựa trên parents → đủ kết luận parents là field đọc được).

### Inferences
- **Khi nào mirror, khi nào template**: dán link **thư mục** → mirror (giữ nguyên cấu trúc subfolder Drive dưới thư mục lưu, dùng folder ID để giải xung đột tên trùng — folder cùng tên 2 chỗ vẫn tách được vì ID khác nhau). Dán link **file lẻ** → template `{thư mục lưu}/{tên}.ext` như hiện tại, thêm tùy chọn prefix `{yyyy}/{MM}` kiểu `%(upload_date>%Y)s` của yt-dlp nếu user muốn. Quy tắc đề xuất: mode "Mirror" tự bật khi link là folder; mode "Tất cả trong 1 thư mục" khi file lẻ.
- **Tự tạo thư mục lưu chủ động hơn**: nhớ per-source-folder (link thư mục A lần trước lưu vào đâu → lần sau gợi ý sẵn), cộng "last used" per account. App đã nhớ 1 thư mục duy nhất — nâng lên mapping `source_root_id → local_dir` trong bảng settings.
- **Tên file an toàn**: thêm bước sanitize kiểu yt-dlp (`--windows-filenames`): bỏ `<>:"/\|?*`, giới hạn 200 ký tự, tránh tênreserved Windows (CON, NUL…) — Drive cho phép tên mà NTFS không chấp nhận; đây là bug tiềm ẩn trên Windows của app.
- **Atomic finalization**: đã có `.part → rename` + đổi tên trùng ` (1)` — khớp chuẩn aria2/yt-dlp; chỉ cần thêm "di chuyển vào subfolder mirror trước, rồi mới rename" để thứ tự thao tác đúng.

### Gaps
- Không có nguồn mở cho heuristic auto-organize by-type/date của IDM/JDownloader (closed source) — chỉ lấy yt-dlp làm chuẩn mở; nếu cần chi tiết IDM phải quan sát hành vi.
- Chưa kiểm tra `drive.rs` xem folder traversal hiện có lấy `parents` và `pageSize`/fields mask chưa — cần đọc code để xác nhận improvement nào đã có sẵn.

---

## Top đề xuất (xếp theo ROI, tổng hợp từ 5 mục)

1. **System tray + close-to-tray + notification (plugin)** — download nền thật sự; notifier bắn từ Rust. *(mục 1, 4)*
2. **Mirror cây thư mục Drive mặc định khi dán link folder** + mapping `source_root_id → local_dir`. *(mục 5)*
3. **Phân loại lỗi Drive theo `error.reason` + truncated exponential backoff 32–64s** cho 403 userRateLimitExceeded/429. *(mục 3)*
4. **Tối ưu files.list đệ quy**: pageSize=1000, fields mask, supportsAllDrives, BFS song song giới hạn 4. *(mục 3)*
5. **Window-state plugin + progress event throttle 1Hz** + tốc độ EMA + ETA. *(mục 1, 4)*
6. **Tự chữa lành MD5**: fail → discard + re-download tự động (hành vi aria2). *(mục 2)*
7. **Sanitize tên file chuẩn Windows** (yt-dlp `--windows-filenames` equivalent). *(mục 5)*
8. Kéo-thả link, clipboard toast, dark mode, updater static JSON trên GitHub Releases (khi có distribution). *(mục 1, 4)*

---

*Nguồn tham khảo đã kiểm tra (trực tiếp): v2.tauri.app (system-tray, plugin notification/window-state/autostart/updater, calling-rust, calling-frontend), developers.google.com/workspace/drive/api (guides/quotas, guides/manage-downloads, guides/search-files, guides/fields-parameter, reference/files/list, guides/handle-errors), aria2.github.io manual, yt-dlp README (Output Template), stackoverflow (unusual traffic), fluux-messenger download.rs (pattern thực tế). Chưa kiểm tra: JDownloader 2, FDM, Motrix (closed-source/không đào), DriveSnap source, code drive.rs của app.*