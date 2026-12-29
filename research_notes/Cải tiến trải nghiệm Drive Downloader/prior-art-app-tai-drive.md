# Prior art — App/extension tải Google Drive & download manager nổi tiếng (khảo sát 12/2026)

Bối cảnh: app Drive Downloader (Tauri 2 + Rust + React) hiện đã có: OAuth multi-account (PKCE, keyring),
dán link file/thư mục, duyệt đệ quy chỉ lấy video, tải song song chia khúc + `.part` resume + retry backoff
5 lần + MD5, tải video chỉ-xem qua Chrome/CDP (ý tưởng DriveSnap, chỉ bắt progressiveTranscodes 1080/720/360,
timeout 180s, 1 job/lần bấm), hàng đợi SQLite persistence, nhớ thư mục lưu gần nhất, chống trùng tên `(1)(2)`.
→ Trục cần cải tiến: **(A) thư mục chủ động** (tự tạo, mirror cây thư mục, tổ chức file), **(B) trải nghiệm mượt**
(ít thao tác tay), **(C) tính năng tải hay hơn**.

Bảng phân loại độ khó ước lượng khi port vào app Tauri hiện tại: **Dễ** = vài chục dòng Rust/TS, có sẵn
platform API; **Vừa** = logic + UI mới vừa phải; **Khó** = cần kiến trúc mới hoặc dependency nặng.

---

## 1. DriveSnap — extension mà app đang tích hợp ý tưởng

### Takeaway
DriveSnap là extension MV3 dùng `chrome.debugger` (CDP) attach vào tab Drive viewer, service worker tự parse
response `/playback?auditContext=…`, có **batch queue persist qua `chrome.storage.local`** (tối đa 100 item,
concurrency 1–5 cấu hình được), chọn chất lượng per-video, và reconcile lại queue sau khi browser restart —
**nhưng KHÔNG xử lý thư mục, KHÔNG notification OS, KHÔNG notification gì cả** (chỉ `QUEUE_UPDATED` message
nội bộ cho popup). Đây là khoảng trống lớn nhất bản integrate hiện tại của app: DriveSnap bản gốc cũng chỉ
tải 1 video/tab, app đã làm tốt hơn ở phần queue+segment, nhưng app có thể học thêm: **auto-attach không cần
bấm Play thủ công từng video, và parse TẤT CẢ chất lượng cùng lúc (first-wins per quality) thay vì chỉ 1**.

### Cited Findings
- DriveSnap (v1.0.0, MIT): auto-detect video playable trên trang `drive.google.com/file/d/…`, chọn chất lượng
  360p/720p/1080p, "Download immediately or add to a batch queue", concurrency 1–5 cấu hình được, **queue persist
  qua browser restart** — [README](https://github.com/ducnm9/DriveSnap)
- Cơ chế: dùng `chrome.debugger` attach vào tab Drive viewer **tự động khi mở trang file** (không cần bấm nút);
  chỉ listen response playbackstrict; parse trong service worker, chỉ gửi stream URL đã trích sang page overlay
  (raw body không vào page context) — [README, mục "How it works"](https://github.com/ducnm9/DriveSnap)
- Source `background.js` (34 KB): regex bắt endpoint `…/playback?auditContext` host-agnostic; whitelist host
  `google.com`/`googleusercontent.com`/`googlevideo.com`; deep-walk tìm `progressiveTranscodes`; map itag
  18/22/37 → 360/720/1080p; **"first-wins per quality"** — gom nhiều bản cùng lúc, người dùng chọn trong overlay
  — [background.js](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/background.js)
- Queue DriveSnap: item shape `{id, url, filename, quality, status: pending|downloading|done|error, downloadId}`;
  `MAX_QUEUE = 100`; FIFO promise-chain lock serialize mọi mutation; persist `chrome.storage.local` với dirty-flag
  + rollback khi save fail; `chrome.downloads.onChanged` reconcile `downloadId` → status sau restart
  (`reconcileQueue`) — [background.js](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/background.js)
- `sanitizeFilename`: thay ký tự cấm/control chars, cắt 150 ký tự, default `drive-video.mp4`; `chrome.downloads.download({filename})`
  → file rơi thẳng vào Downloads mặc định, **không có concept thư mục lưu theo job** — cùng nguồn
- Permissions: `debugger, tabs, webNavigation, downloads, storage`; consent model: user grant debugger consent
  per-tab per-session, không persist — [manifest.json](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/manifest.json);
  [docs/superpowers/specs/2026-08-14-debugger-consent-design.md](https://github.com/ducnm9/DriveSnap/blob/main/docs/superpowers/specs/2026-08-14-debugger-consent-design.md)
- Privacy: không gửi dữ liệu đi đâu, chỉ browser ↔ Google — [PRIVACY.md](https://github.com/ducnm9/DriveSnap/blob/main/PRIVACY.md)
- Có test: `tests/background-helpers.test.js` — [tree](https://api.github.com/repos/ducnm9/DriveSnap/git/trees/main?recursive=1)

### Inferences
- **Folder**: DriveSnap cũng chỉ lưu flat vào Downloads → việc app tự tạo `subfolder theo tên file/thư mục Drive`
  là đi trước extension; cái thiếu ở app là *mirror cây thư mục Drive* (mục 2) và *notification* (cả hai bên đều thiếu).
- **Auto-attach**: DriveSnap attach ngay khi tab Drive viewer mở, không cần user bấm Play — app hiện yêu cầu user
  bấm Play từng video. Với job qua trình xem nhiều video, có thể tự mở lần lượt từng tab viewer `/file/d/<id>/preview`
  trong Chrome profile riêng, chờ response `/playback` → batch "Tải qua trình xem" không cần tay từng video (**Vừa**).
- **Multi-quality 1 lần bắt**: DriveSnap parse first-wins per quality từ cùng 1 response — app chỉ lấy cao nhất;
  cho phép user chọn 1080/720/360 per job (nhẹ bandwidth) là port trực tiếp (**Dễ**).
- **Reconcile pattern**: DriveSnap lưu `downloadId` rồi đối chiếu state thật sau restart; app đã có `chunks` SQLite
  nên tương đương — nhưng ý tưởng "persist intent trước khi gọi API, rollback nếu persist fail" đáng học cho job
  stream-URL (**Vừa**).
- Queue cap 100 + concurrency mặc định 2 — trùng default app, không phải phát hiện mới.

### Gaps
- DriveSnap không có popup chi tiết về folder/complete-notification (chưa đọc `popup.js`/`overlay.js` kỹ; README +
  background.js cho thấy không có `chrome.notifications` permission trong manifest → gần như chắc chắn **không có
  notification OS**).
- Chưa đọc `overlay.js` (20 KB) để xác nhận UX chọn chất lượng.

---

## 2. Google Drive downloader/khác — bài toán "tải cả thư mục có cấu trúc" & "video chỉ-xem"

### Takeaway
Chuẩn vàng cho **mirror cây thư mục** là rclone (`rclone copy remote:folder dest/` giữ nguyên cấu trúc, `--fast-list`
gom tối đa 50 filter `in parents`/request, nhanh hơn tới 20 lần khi duyệt cây lớn). Các tool Drive-clone khác
(gdown, GDrive Pull, drive-download-manager, google-drive-download, Downloaderr) đều hội tụ về: duyệt đệ quy +
giữ structure + resume + hash verify + **atomic rename + xử lý conflict (Keep both/Skip/Replace)**. Riêng **video
chỉ-xem** (`canDownload=false`): gần như *chỉ* DriveSnap/CDP giải quyết — app là số ít trong sân; phần còn lại
dùng OAuth+API và chấp nhận giới hạn.

### Cited Findings
- **rclone Drive backend** (Tier 1): paths `drive:path`; scope `drive.readonly`/`drive.file`/…; `--fast-list` gộp
  `'%s' in parents` thành 1 request (tối đa 50 parents/request, chạy song song theo `--checkers`) — "up to 20x
  faster": folder 10,600 thư mục/39,000 file: **22:05 phút → 58 giây** — [rclone.org/drive](https://rclone.org/drive/)
- rclone: `--drive-use-trash` mặc định xoá xuống trash (undo được), **shortcuts** (file/folder shortcut như symlink,
  tự phát hiện vòng lặp vô hạn folder shortcut), export Google Docs theo `--drive-export-formats` (mặc định
  `docx,xlsx,pptx,svg`), `rclone about` xem quota, `rclone backend query` tìm theo Drive query language,
  `rclone backend copyid/moveid` copy file theo ID — cùng nguồn
- rclone limitation: Drive rate-limit ~2 file nhỏ/giây → thư mục nhiều file nhỏ cần throttling thông minh — cùng nguồn
- **Downloaderr** (rachanagouthamkk-max, Tauri 2 + Rust + React + SQLite — *cùng stack với app này!*, Drive + OneDrive):
  paste link → auto detect provider (⌘V/Ctrl+V focus bar từ bất đâu); **file browser lazy-load phân trang, search,
  sort, select-all, chọn folder đệ quy, tổng size**; **storage check** (dung lượng trống, space needed gồm cả queue
  đang chờ trên cùng ổ, usage bar); **drag-and-drop priority** — kéo task lên thì task dưới tự pause theo priority,
  tự resume khi xong; **auto pause/resume** khi mất mạng/provider sập/đĩa ngoài rút ra (nhận diện volume theo
  identity, đổi letter/mount path vẫn认出); resume HTTP Range có check version remote trước; **cancel an toàn** —
  chỉ xoá `.downloaderr-part` của item đó, không碰 file khác, có deliberate "không có Cancel all"; verify size +
  MD5 (Google)/SHA-256 → **atomic rename**; **conflict: Keep both / Skip / Replace**; SQLite lưu queue order,
  selections, progress, pause reasons; notifications; Google Docs export `.docx/.xlsx/.pptx` — [README](https://github.com/rachanagouthamkk-max/downloaderr)
- **GDrive Pull** (C0sm0cats, Python/Textual): chọn file/folder từ **cây thư mục collapsible tương tác**,
  **previews mọi thay đổi local trước khi sync** (dry-run), atomic writes, **conflict protection** chống overwrite
  im lặng, recursive giữ nguyên structure — [repo](https://github.com/C0sm0cats/GDRIVE)
- **tech-vin/drive-download-manager** (Python): tải folder shared 100GB+ **giữ nguyên hierarchy**, resumable qua
  Drive API, multi-threaded, log `completed/skipped/failed`, OAuth cache — [repo](https://github.com/tech-vin/drive-download-manager)
- **costinEEST/google-drive-download** (Node, zero-dep): folder đệ quy không cần auth, **giữ file modified time**,
  resume theo file có sẵn, **QUOTA_EXCEEDED không giết cả job** (chỉ đánh dấu), bulk từ URL list — [repo](https://github.com/costinEEST/google-drive-download)
- **gdown** (wkentaro, chuẩn de-facto): `--folder` đệ quy, `--continue` resume, skip trang virus-scan cho file lớn,
  fuzzy URL, export Docs/Slides — [README](https://github.com/wkentaro/gdown)
- **Cyberduck** (Mountain Duck): truy cập Drive như ổ đĩa, **selective sync** folder, checksum verify, trash,
  file versions — [cyberduck.io/googledrive](https://cyberduck.io/googledrive)
- **Garden (caswardine/garden)**: repo trả 404 trên GitHub API lẫn search (có thể đã đổi tên/private/đổi chủ) — xem Gaps.

### Inferences
- **Mirror cây thư mục (trục A — đáng giá nhất)**: app hiện duyệt đệ quy nhưng flatten hết video vào 1 thư mục lưu.
  Port mô hình rclone/JDownloader: job giữ `remote_path` (path tương đối trong Drive), tạo `dest/<mirror>/<rel>`
  khi finalize; cần quyết định "giữ cả cây rỗng hay chỉ nhánh có video" (JDownloader: giữ path nhưng package
  name dùng full path để tránh mơ hồ — xem mục 3) (**Dễ–Vừa**: path join + `create_dir_all` là có sẵn trong `drive.rs`/`download.rs`).
- **Duyệt cây nhanh**: `--fast-list` pattern của rclone (gom N filter parents/1 request) là optimization trực tiếp
  cho `files.list` đệ quy trong `drive.rs` — folder 10k thư mục đang tốn ~22 phút so với 58s (**Vừa**: chỉ đổi cách
  build query `q`).
- **Tổ chức file theo ngày/nguồn**: `dest/<jd:simpledate>/<packagename>` của JDownloader + template yt-dlp →
  cho app: setting "cấu trúc thư mục lưu" (flat / theo thư mục Drive / `<date>/<folder>`) (**Dễ**).
- **Conflict Keep both/Skip/Replace + preview trước khi tải** (Downloaderr, GDrive Pull) đáng port — app hiện chỉ
  tự `(1)(2)`; preview dry-run "sẽ tải gì, ghi vào đâu, cần bao nhiêu dung lượng" là thứ tạo cảm giác "chủ động"
  nhất với user (**Vừa**).
- **Storage check trước khi tải** (Downloaderr): statvfs free space vs tổng size queue — tránh fail giữa chừng
  (**Dễ**).
- **Video chỉ-xem**: Downloaderr/gdown/rclone đều bó tay (quyền tải bị chủ sở hữu tắt) — lợi thế CDP của app là
  khác biệt hoá thật; cải tiến ở mục 1 (auto-attach hàng loạt) sẽ biến nó từ "tính năng" thành "chế độ tải
  chủ đạo" (**Vừa**).
- **QUOTA_EXCEEDED không kill job** (costinEEST) + phân loại pause reason (Downloaderr): retry nên phân biệt
  "lỗi mạng" vs "quota/hết ngày" vs "URL stream hết hạn" với hành vi khác nhau — app đã có `error.rs` phân loại,
  chỉ thêm schedule riêng cho quota (**Vừa**).

### Gaps
- **Garden (caswardine/garden)**: 404 ở `api.github.com/repos/caswardine/garden`, user `caswardine` cũng 404,
  search không ra → không xác minh được tính năng. Có thể repo đã xóa/đổi tên.
- **Cyberdrive**: search GitHub ra toàn dự án rác (CyberDriver xe, VHD encrypt…); PyPI `cyberdrive` 404.
  Không xác định được repo gốc → gap. (Có thể orchestrator nhớ nhầm tên; ứng viên cùng vai trò đã covered:
  gdown, GDrive Pull, Downloaderr.)
- **Google Drive for Desktop**: không fetch docs — biết từ trước: mirror/mount, streaming on-demand, selective
  sync; không giải video chỉ-xem (vẫn bị quyền tải chặn). Không có nguồn fetch được trong phiên này.

---

## 3. Download manager có "tổ chức thư mục chủ động"

### Takeaway
Ba pattern đáng port nhất: **(1) JDownloader Packagizer** — quy tắc `điều kiện → đặt tên package/thư mục đích`,
variable động `<jd:simpledate:yyyy-MM-dd>/<jd:packagename>` trong path, rule "adopt folder structure" giữ nguyên
cây cloud; **(2) yt-dlp output template** — `--paths`/`-o "%(title)s [%(id)s].%(ext)s"` tách thư mục khỏi tên file,
`--no-part`, `--embed-metadata`; **(3) SABnzbd** — "zero human interaction": download → verify → repair →
extract → **file away** tự động theo category.共同 điểm: link vào → máy tự quyết *đặt tên, đặt chỗ, dọn dẹp*.

### Cited Findings
- **JDownloader 2 — subfolder by packagename**: rule predefined tự tạo thư mục con theo tên package cho mỗi
  package, bật/tắt trong Packagizer hoặc General; mặc định BẬT (mỗi download 1 thư mục con) — [KB article](https://support.jdownloader.org/en/knowledgebase/article/enabledisable-the-jdownloader-create-a-subfolder-for-each-package-feature)
- **JDownloader — Packagizer "Adopt folder structure"**: thêm link folder cloud → mỗi folder path thành 1 package,
  download path = `<base>/<rootFolder>/<subfolder>` → **mirror đúng cây thư mục cloud xuống đĩa**; package name
  dùng *full path* (`rootFolder_subfolder2`) để tránh 2 package cùng tên `subfolder1` trỏ 2 path khác nhau;
  ký tự `/` trong tên package thay bằng `⁄` vì tên package có thể trở thành path — [KB article](https://support.jdownloader.org/en/knowledgebase/article/packagizer-adopt-folder-structure)
- **JDownloader — dynamic variables trong download path**: `<jd:simpledate:yyyy-MM-dd>`, `<jd:packagename>`, …
  → path kiểu `c:\mydownloads\<jd:simpledate:yyyy-MM-dd>\<jd:packagename>\`; context-menu gợi ý biến khi right-click
  vào ô download path — [KB article](https://support.jdownloader.org/en/knowledgebase/article/dynamic-variables-in-download-paths)
- **JDownloader — Packagizer nói chung**: rule điều kiện→action trên filename/packagename/download-dir; dùng để
  route theo hoster/định dạng, xoá tag khỏi tên, thêm metadata; áp dụng cho link mới thêm, thứ tự rule quan trọng
  — [KB "What is the Packagizer"](https://support.jdownloader.org/en/knowledgebase/article/what-is-the-packagizer);
  [hướng dẫn laptop251](https://laptop251.com/how-to-download-files-galleries-archives-and-supported-media-with-jdownloader-2)
- **JDownloader — LinkGrabber**: link dán vào → phân tích (online/offline, size) → group thành package → user
  xem trước, bỏ file không cần, chọn variant, **đổi folder trước khi tải** ("staging area" tách LinkGrabber khỏi
  Downloadlist) — [videoproc guide](https://www.videoproc.com/download-record-video/how-to-use-jdownloader-2.htm)
- **JDownloader — package 'Various'**: file lẻ tự gom vào package "Various" (tắt được) — [KB article](https://support.jdownloader.org/en/knowledgebase/article/various-package)
- **yt-dlp — output template & paths**: `-o/--output [TYPES:]TEMPLATE` (vd `%(title)s [%(id)s].%(ext)s`),
  `-P/--paths [TYPES:]PATH` tách nơi lưu khỏi tên file; `--no-part` viết thẳng không `.part`; `--embed-metadata`;
  template riêng cho từng loại file (`thumbnail:`, `infojson:`…); `--output-na-placeholder` cho field rỗng
  — [yt-dlp README](https://github.com/yt-dlp/yt-dlp/blob/master/README.md#output-template)
- **SABnzbd**: "add an .nzb → automatically downloaded, verified, repaired, extracted and **filed away with zero
  human interaction**"; setup wizard + self-analysis tools — [README](https://github.com/sabnzbd/sabnzbd)
- **Motrix** (aria2-based, Electron): HTTP/FTP/BT/magnet; **browser extension bắt link từ trình duyệt**; manual
  chính thức tại motrix.app/manual (wiki GitHub đã dời) — [README](https://github.com/agalwood/Motrix), [manual](https://motrix.app/manual/)

### Inferences
- **Port "Packagizer thu gọn" (trục A)**: app không cần hệ rule đầy đủ; chỉ cần (1) setting cấu trúc thư mục lưu:
  `flat` | `mirror thư mục Drive` | `template <date>/<tên thư mục Drive>`; (2) mỗi *link folder đã dán* = 1
  "package" có tên + thư mục đích sửa được trước khi tải — đây chính là LinkGrabber staging pattern, kết hợp với
  bảng preview file hiện có (**Dễ–Vừa**: thêm cột `remote_relpath` + `package_dir` vào jobs table, UI sửa được).
- **Template variables kiểu yt-dlp** cho tên file job: `%(name)s`, `%(date)s`, `%(folder)s` — một hàm format
  string nhỏ thay `(1)(2)` ngẫu nhiên, user tự kiểm soát (**Dễ**).
- **Auto-reconnect/pause-reason** (SABnzbd zero-touch + Downloaderr): "filed away" cuối pipeline = app đã có
  (MD5 + rename); cái thiếu là **stage visible**: Scanning → Downloading → Verifying → Organizing, hiện step
  đang làm (**Dễ**).
- **Motrix/aria2** ít học được gì cho axis folder (aria2 có `dir`/`out` nhưng Motrix chủ yếu flat per-torrent);
  giá trị của Motrix nằm ở browser-extension-capture → ý tưởng clipboard/link capture (mục 4).

### Gaps
- **IDM (Internet Download Manager)**: auto-organize by site/type, "organize downloaded files" — không fetch được
  nguồn chính thức trong phiên này (trang IDM/infomancer); kiến thức từ trước, cần report-writer tự xác minh nếu muốn trích.
- **Sabnzbd category folders + move-from-incomplete**: README chỉ nói "filed away"; chi tiết `categories.conf`,
  scan complete/move nằm ở wiki sabnzbd.org — chưa fetch.
- **JDownloader auto-reconnect/host-maintenance retry schedule**: chưa có nguồn fetch riêng (biết rộng rãi nhưng
  chưa cite) — phần retry app đã có backoff 5 lần, gap chỉ ảnh hưởng phần "schedule theo giờ rẻ".

---

## 4. UX tự động hoá hay gặp — "ít thao tác tay"

### Takeaway
Bộ tiêu chuẩn 2026 của một download manager "mượt": **clipboard/link capture tự động** (JDownloader LinkGrabber,
Motrix browser extension, Downloaderr global ⌘V), **staging/preview trước khi tải** (LinkGrabber, GDrive Pull
dry-run), **pause reason + auto-resume** (Downloaderr), **notifications + tray**, **storage check**, **drag-drop
priority**. Với app này, clipboard watching + OS notification + tray + auto-attach viewer là 4 miếng ghép
"tự động hoá" lớn nhất, đều khả thi trong Tauri 2.

### Cited Findings
- **Global paste-to-focus**: Downloaderr — "⌘V / Ctrl+V anywhere focuses it", provider auto-detect sau khi submit,
  "nothing downloads until you choose files" — [README](https://github.com/rachanagouthamkk-max/downloaderr)
- **Link capture tự động**: JDownloader phát hiện link (từ clipboard/browser integration) đưa vào LinkGrabber
  trước khi tải, user chỉ xác nhận — [videoproc guide](https://www.videoproc.com/download-record-video/how-to-use-jdownloader-2.htm);
  Motrix có browser extension riêng để bắt link từ trình duyệt — [manual](https://motrix.app/manual/)
- **Preview trước khi tải / staging**: LinkGrabber kiểm tra online/offline + size, group package, cho bỏ file &
  đổi folder trước khi vào Downloadlist — nguồn trên
- **Dry-run toàn bộ thay đổi local**: GDrive Pull "previews every local change" trước khi sync, conflict protection
  — [repo](https://github.com/C0sm0cats/GDRIVE)
- **Pause reason & auto-resume**: Downloaderr — auto pause/resume khi network loss/provider outage/low storage/
  drive disconnected; nhận diện ổ ngoài theo volume identity dù đổi letter; "nothing large ever silently restarts
  from zero" (check version remote trước khi resume) — [README](https://github.com/rachanagouthamkk-max/downloaderr)
- **Storage check**: Downloaderr — free space + space needed (tính cả queue cùng ổ) + space left + usage bar
  trước khi tải — cùng nguồn
- **Priority kéo-thả**: Downloaderr — drag task lên → task thấp hơn pause *theo priority*, tự resume khi xong;
  chế độ sequential/parallel + giới hạn files/task + speed limit — cùng nguồn
- **Notifications**: Downloaderr có notifications (bật/tắt + a11y) — cùng nguồn
- **DriveSnap không có notification OS** (manifest chỉ `debugger,tabs,webNavigation,downloads,storage`, không có
  `notifications`; queue chỉ notify nội bộ popup) — [manifest.json](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/manifest.json)
- **Concurrency cấu hình + refill slot**: DriveSnap đổi concurrency giữa chừng thì `processQueue` fill slot mới
  ngay, không cần restart — [background.js](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/background.js)

### Inferences (ý tưởng → app nào → cơ chế → độ khó → hợp video Drive không)

| # | Ý tưởng | Học từ | Cơ chế | Độ khó (Tauri) | Hợp video Drive? |
|---|---|---|---|---|---|
| 1 | **Clipboard watching**: poll clipboard (2–3s) + regex `drive.google.com`, thấy link mới → hiện dialog "Tải? / Bỏ qua" | JDownloader, Motrix, Downloaderr | `tauri-plugin-clipboard-manager` get_text + interval Rust; dedupe theo URL | **Dễ** | Rất hợp — flow "copy link Drive → dán vào app" biến thành 0 thao tác |
| 2 | **Mirror cây thư mục Drive** khi tải folder | rclone `copy`, JD "adopt folder structure", GDrive Pull, drive-download-manager | job giữ `remote_relpath`; finalize tạo `dest/<root>/<rel>/<file>` | **Dễ–Vừa** | Hợp cả 2 chế độ; viewer-mode chỉ khác đường lưu |
| 3 | **Template thư mục/tên file** `<date>/<folder>`, biến kiểu yt-dlp | yt-dlp `-P/-o`, JD dynamic variables | format string + settings; conflict Keep both/Skip/Replace | **Dễ** | Hợp |
| 4 | **OS notification** khi job xong/lỗi + tray icon (tiến độ, pause/resume-all, hiện cửa sổ) | Downloaderr, chuẩn IDM/SABnzbd | `tauri-plugin-notification` + `tauri-plugin-tray-icon-v2` | **Dễ–Vừa** | Hợp — tải video nặng, user bỏ đi việc khác |
| 5 | **Auto-attach viewer nhiều video**: lần lượt mở tab `/file/d/<id>/preview` trong Chrome profile, chờ `/playback`, tự thêm queue | DriveSnap auto-attach per-tab | vòng lặp trên CDP đang có trong `viewer.rs`; tab tiếp nối khi tab trước bắt được | **Vừa** | Rất hợp — giải đúng nút thắt "phải bấm Play từng video" |
| 6 | **Fast-list** duyệt folder | rclone `--fast-list` | gom ≤50 `'id' in parents`/request, chạy song song `--checkers` | **Vừa** | Hợp — duyệt cây nhanh 20x |
| 7 | **Preview dry-run + storage check** trước khi tải | GDrive Pull, Downloaderr | bảng tổng: N file, tổng size, free space ổ đích, tree sẽ tạo | **Vừa** | Hợp |
| 8 | **Pause reason + auto-resume** (mạng rơi, URL stream hết hạn → tự bắt lại luồng qua viewer) | Downloaderr, SABnzbd | enum reason trong jobs; watcher online; reason=expired-stream → tự chạy lại flow CDP | **Vừa** | Rất hợp — hiện user phải xoá job rồi bấm lại |
| 9 | **Kéo-thả đổi ưu tiên + pause-theory** | Downloaderr | reorder jobs; suspend job thấp khi có job cao pending | **Vừa** | Hợp |
| 10 | **Chọn chất lượng 360/720/1080 per job** (first-wins parse) | DriveSnap overlay | đã có response playback; chỉ cần giữ map quality thay vì max | **Dễ** | Hợp |
| 11 | **QUOTA_EXCEEDED = pause cả job, không fail** | costinEEST/google-drive-download, gdown | phân loại lỗi → trạng thái "chờ quota" + retry schedule (giờ khác/ngày sau) | **Vừa** | Hợp |
| 12 | **Staging "Kiểm tra link" → chọn file bỏ qua** trước khi enqueue | JD LinkGrabber | app đã có bước kiểm tra; thêm checkbox loại file + sửa folder theo "package" (nhóm link) | **Dễ–Vừa** | Hợp |
| 13 | **Hoàn tác xoá** (move-to-trash thay vì xoá cứng, undo) | rclone `--drive-use-trash`, Cyberduck trash | move file vào `.Trash`/recycle + undo list | **Dễ** | Hợp |
| 14 | Download-when-idle / schedule theo giờ rẻ | SABnzbd/JDownloader schedule (chưa cite sâu) | tray menu + network idle detection | **Khó** | Hợp nhưng low priority |

Thứ tự nên làm theo tỷ số giá trị/công sức: **#1, #4, #10, #3, #2** (Dễ) → **#5, #8, #6** (Vừa, giá trị cao
nhất cho tính năng riêng biệt của app) → còn lại.

### Gaps
- Không xác minh được API clipboard/tray/notification của Tauri 2 trong phiên này (chưa gọi Context7) — độ khó
  #1/#4/#14 là ước lượng dựa trên plugin hệ sinh thái Tauri hiện có.
- IDM, "download when idle", auto-reconnect schedule của JDownloader: không có nguồn fetch trực tiếp.
- Garden & Cyberdrive: không tìm được repo (mục 2 Gaps).
- Chưa đọc `popup.js`/`overlay.js` của DriveSnap để xác nhận UX chất lượng/overlay.

---

## Nguồn chính (tóm tắt)

| Nguồn | Loại | Link |
|---|---|---|
| DriveSnap README + source | Primary (repo) | https://github.com/ducnm9/DriveSnap · [background.js](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/background.js) · [manifest](https://raw.githubusercontent.com/ducnm9/DriveSnap/main/manifest.json) |
| rclone Drive backend | Primary (docs) | https://rclone.org/drive/ |
| Downloaderr README | Primary (repo, Tauri 2) | https://github.com/rachanagouthamkk-max/downloaderr |
| JDownloader KB: subfolder/package/variables/Packagizer/Various | Primary (support docs) | https://support.jdownloader.org/en/knowledgebase/article/packagizer-adopt-folder-structure (+4 bài khác đã link) |
| yt-dlp README (OUTPUT TEMPLATE, --paths) | Primary | https://github.com/yt-dlp/yt-dlp/blob/master/README.md |
| SABnzbd README | Primary | https://github.com/sabnzbd/sabnzbd |
| GDrive Pull, drive-download-manager, google-drive-download, gdown | Primary (repos) | đã link từng mục |
| Motrix manual | Primary | https://motrix.app/manual/ |
| Cyberduck Google Drive | Primary | https://cyberduck.io/googledrive |