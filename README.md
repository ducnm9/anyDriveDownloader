# Drive Downloader

App desktop (Tauri 2 + Rust + React) để tải video Google Drive.

Có hai cơ chế tải:

- **Drive API v3 chính thức (OAuth 2.0)** — dành cho file/video mà tài khoản của bạn được phép tải
  (`capabilities.canDownload = true`): tải bản gốc, kiểm tra MD5, dùng đúng quyền Drive API. Không dùng cookie
  trình duyệt.
- **Qua trình xem Drive (Chrome/CDP)** — tích hợp ý tưởng của extension
  [DriveSnap](https://github.com/ducnm9/DriveSnap) (MIT): dành cho video chỉ-xem
  (`canDownload = false`) bằng cách bắt luồng phát mà trình xem Drive dùng rồi tải về. App mở Chrome với profile
  riêng tại thư mục dữ liệu app và không đọc cookie/lịch sử của Chrome bạn đang dùng.

> Chỉ tải nội dung bạn sở hữu hoặc được phép tải. Một số chủ sở hữu cố ý tắt quyền tải; hãy tôn trọng quyền tác
> giả, điều khoản của Google Drive và pháp luật. “Tải qua trình xem” chỉ lấy luồng transcode mà trình xem vẫn
> hiển thị cho tài khoản đang đăng nhập, không vượt quá quyền xem của tài khoản đó.

> **Người dùng lần đầu:** xem hướng dẫn từng bước tại [HUONG_DAN_SU_DUNG.md](HUONG_DAN_SU_DUNG.md). Phần dưới
> dành cho việc cài đặt, phát triển và cấu hình dự án.

## 1. Tính năng

- Đăng nhập nhiều tài khoản Google qua OAuth 2.0 (loopback + PKCE); refresh token lưu trong Keychain (macOS) /
  Credential Manager (Windows) / Secret Service (Linux).
- Dán nhiều link file hoặc thư mục Google Drive để kiểm tra; thư mục được duyệt đệ quy và chỉ lấy các file video.
- Xem trước tên, dung lượng và trạng thái cho phép tải của từng file.
- Hàng đợi tải: nhiều video cùng lúc, nhiều kết nối cho mỗi video, chia khúc HTTP Range, tạm dừng / tiếp tục / xoá,
  tải tiếp sau khi tắt app, thử lại khi lỗi mạng, kiểm MD5 với file tải qua Drive API.
- **Tải qua trình xem**: tải video chỉ-xem bằng luồng phát bắt được qua Chrome DevTools Protocol.
- Ghi nhớ thư mục lưu gần nhất và cài đặt tải.

## 2. Tạo OAuth client (một lần)

1. Vào https://console.cloud.google.com → tạo project.
2. **APIs & Services → Library**: bật **Google Drive API**.
3. **OAuth consent screen** (Google Auth Platform):
   - Loại người dùng: *Internal* nếu dùng trong Google Workspace của công ty, ngược lại *External*.
   - Scopes: `openid`, `email`, `.../auth/drive.readonly`.
   - Ở *External* + *Testing*: thêm email của bạn vào **Test users**. **Lưu ý: refresh token chỉ sống 7 ngày** ở
     chế độ này. Muốn đăng nhập lâu dài thì chuyển sang *In production*: dùng riêng thì chấp nhận màn hình cảnh
     báo "unverified app"; phát hành công khai thì phải qua kiểm duyệt vì `drive.readonly` là scope restricted.
4. **Credentials → Create credentials → OAuth client ID → Desktop app**. Lấy *Client ID* và *Client secret*.

## 3. Chạy

Tạo file `.env` ở gốc dự án (đã nằm trong `.gitignore`), xem mẫu ở `.env.example`:

```
GOOGLE_CLIENT_ID=xxx.apps.googleusercontent.com
GOOGLE_CLIENT_SECRET=xxx
```

```bash
pnpm install
pnpm tauri dev
# build bản production: pnpm tauri build
```

`build.rs` đọc `.env` và nhúng hai giá trị vào app lúc build, nên cả `tauri dev` lẫn `tauri build` đều nhận. Sửa
`.env` thì cargo tự build lại. Biến môi trường được `export` sẵn sẽ được ưu tiên hơn `.env`.

> Client secret của app desktop không thực sự bí mật (Google ghi rõ điều này). Bảo mật dựa vào PKCE và cổng loopback.

Biến môi trường khác (tuỳ chọn):

- `DRIVE_CHROME_PATH`: đường dẫn tới Chrome/Chromium/Edge/Brave nếu app không tự tìm thấy.
- `DRIVE_CDP_PORT`: cổng debug CDP cho Chrome (mặc định `9222`).

## 4. Sử dụng

1. Bấm **Đăng nhập Google** và cấp quyền `drive.readonly`.
2. Dán các link Google Drive (file hoặc thư mục, mỗi dòng một link) rồi bấm **Kiểm tra link**.
3. Bấm **Chọn thư mục** để chọn nơi lưu (hoặc bỏ qua — khi bấm tải mà chưa chọn, app sẽ tự mở hộp thoại chọn thư mục).
4. Với video trạng thái **Tải được**: bấm **Bắt đầu tải** — tải bản gốc qua Drive API.
5. Với video trạng thái **Chủ sở hữu không cho tải**: bấm **Tải qua trình xem** — xem mục 5.
6. Theo dõi bảng **Tiến độ tải**: Dừng / Tiếp tục / Mở / Xoá từng mục; **Xoá mục đã xong** để dọn danh sách.

Trong **Cài đặt tải**:

| Cài đặt | Phạm vi | Mặc định |
|---|---|---|
| Số video tải cùng lúc | 1–8 | 2 |
| Số luồng mỗi video | 1–16 | 4 |
| Kích thước khúc (MB) | 1–256 | 16 |

## 5. Tải video chỉ xem qua trình xem (tích hợp DriveSnap)

Video có `capabilities.canDownload = false` bị Drive API từ chối tải. App tích hợp cách của extension
[DriveSnap](https://github.com/ducnm9/DriveSnap): lấy URL luồng phát từ chính trang xem trước của Drive.

1. Sau khi **Kiểm tra link**, bấm **Tải qua trình xem** ở video cần tải. Nếu chưa chọn thư mục lưu, app sẽ hỏi
   chọn ngay.
2. App mở Chrome (hoặc Chromium/Edge/Brave) với profile riêng tại thư mục dữ liệu app, ví dụ trên macOS:
   `~/Library/Application Support/io.downloaddrive.app/chrome-profile`. Lần đầu hãy đăng nhập Google trong cửa sổ
   này; các lần sau profile được giữ nguyên nên không phải đăng nhập lại.
3. Trong tab Drive vừa mở, bấm **Play** nếu video chưa tự phát (có thể cần đăng nhập trước đó).
4. App theo dõi phản hồi `/playback?auditContext=…` qua Chrome DevTools Protocol (CDP), tìm
   `progressiveTranscodes` (hỗ trợ cả response mới của Drive lẫn dạng cũ), chọn chất lượng cao nhất
   (1080p → 720p → 360p), probe dung lượng thật rồi thêm vào hàng đợi tải như bình thường (song song theo Range,
   tạm dừng / tiếp tục, resume).

Yêu cầu & lưu ý:

- Cần cài Google Chrome/Chromium/Edge/Brave, hoặc đặt `DRIVE_CHROME_PATH`. Cổng CDP mặc định `9222`, đổi bằng
  `DRIVE_CDP_PORT`. App chỉ kết nối `127.0.0.1`. Nếu cổng CDP đã có Chrome bật debug (với một user-data-dir khác
  profile mặc định), app sẽ dùng luôn Chrome đó thay vì mở Chrome mới.
- Thời gian chờ tối đa để bắt playback là 180 giây. Nếu quá thời gian, hãy chắc chắn đã đăng nhập Google trong cửa
  sổ Chrome, bấm Play rồi thử lại.
- URL stream của Google có chữ ký và sẽ hết hạn. Nếu job báo “URL stream đã hết hạn”, hãy xoá mục đó rồi bấm
  **Tải qua trình xem** để bắt lại luồng. Job tải dở mà tắt app quá lâu cũng có thể cần làm vậy.
- App không đọc cookie hay lịch sử Chrome của bạn; việc đăng nhập diễn ra trong cửa sổ Chrome do app mở, mạng của
  cửa sổ đó đi trực tiếp tới Google.
- Chất lượng tối đa là luồng transcode cao nhất mà trình xem Drive cung cấp. Với các video đã kiểm tra: **1080p,
  H.264 + AAC** (luồng progressive). Luồng adaptive 1080p của Drive có metadata bitrate cao nhưng file thực tế
  (đã tải thử + ghép bằng ffmpeg) có bitrate thấp hơn bản progressive, nên app dùng bản progressive. Bản gốc chất
  lượng cao hơn không lấy được khi chủ sở hữu tắt quyền tải — Drive trả về thông báo “chủ sở hữu đã không cấp cho
  bạn quyền tải tệp này xuống”. Nếu file có `canDownload = true`, hãy dùng **Bắt đầu tải** (Drive API) để lấy bản gốc.

## 6. Kiến trúc

```
src/                     React UI (App.tsx, api.ts, styles.css)
src-tauri/src/
  auth.rs                OAuth loopback + PKCE, refresh_token trong keychain, tự làm mới access_token
  drive.rs               files.get / files.list (đệ quy thư mục), tải theo Range, probe/tải luồng stream
  download.rs            hàng đợi, N video song song × M luồng mỗi video, resume theo khúc, retry backoff, kiểm MD5
  viewer.rs              tìm/mở Chrome, CDP, bắt & phân tích phản hồi playback (cách của DriveSnap)
  db.rs                  SQLite: accounts, jobs (kèm stream_url ẩn), chunks (khúc đã xong), settings
  commands.rs            lệnh Tauri cho frontend
  error.rs               kiểu lỗi + phân loại lỗi có thể thử lại
src-tauri/capabilities/  quyền cửa sổ (mở hộp thoại chọn thư mục)
```

Các lệnh Tauri chính: `auth_login`, `auth_list`, `auth_logout`, `resolve_links`, `enqueue`, `download_via_viewer`,
`list_jobs`, `pause_job`, `resume_job`, `remove_job`, `clear_finished`, `reveal_path`, `get_settings`,
`set_settings`.

### Giữ phiên đăng nhập

- `refresh_token` → Keychain (macOS) / Credential Manager (Windows) / Secret Service (Linux), qua crate `keyring`,
  với service `io.downloaddrive.app` và tên tài khoản là email Google.
- `access_token` chỉ nằm trong RAM, làm mới trước hạn 2 phút. Mỗi tài khoản có một khoá riêng để các luồng tải
  không làm mới cùng lúc.
- API trả 401 → bỏ cache, làm mới token, thử lại một lần.
- Google trả `invalid_grant` (token bị thu hồi, đổi mật khẩu, hoặc hết hạn 7 ngày khi app ở chế độ Testing) → xoá
  token, báo người dùng đăng nhập lại.

### Cơ chế tải

- File có `capabilities.canDownload = false` (chủ sở hữu tắt tải) được báo rõ và **không đưa vào hàng đợi Drive
  API**; với video có thể dùng **Tải qua trình xem** (mục 5).
- Mỗi job chia thành khúc (mặc định 16 MB, cấu hình được), tải song song bằng HTTP Range vào `<tên>.part`. Khúc
  nào xong thì ghi vào bảng `chunks`, nên tắt app rồi mở lại vẫn tải tiếp.
- Job tải qua trình xem lưu `stream_url` (URL có chữ ký) trong CSDL nhưng trường này không được gửi ra frontend và
  không ghi log. Dung lượng job là dung lượng luồng thật (probe bằng `Range: bytes=0-0`); luồng này không có MD5
  nên bỏ qua bước kiểm MD5.
- Request tới URL stream gửi kèm User-Agent Chrome: máy chủ video của Google trả `403` nếu User-Agent không phải
  trình duyệt. Khi URL stream hết hạn/bị từ chối, app báo rõ để xoá job và bắt lại luồng.
- Lỗi mạng tạm thời được thử lại tối đa 5 lần với backoff luỹ thừa: timeout, lỗi kết nối, lỗi request/body, kết nối
  bị reset giữa chừng (`Decode`) và HTTP 429/5xx.
- Tải xong thì kiểm tra MD5 với `md5Checksum` của Drive (với job Drive API), rồi đổi tên `.part` thành tên thật. Với
  job qua trình xem, tên tệp có đuôi `.mp4`.
- File đích đã có đúng dung lượng → trạng thái “Đã có sẵn”. Nếu tên đã tồn tại với dung lượng khác, app tự thêm
  ` (1)`, ` (2)`… để không ghi đè.

### Dữ liệu app

Thư mục app (`app_data_dir` của Tauri):

- macOS: `~/Library/Application Support/io.downloaddrive.app/`
- Windows: `%APPDATA%\io.downloaddrive.app\`
- Linux: `~/.local/share/io.downloaddrive.app/`

Trong đó có `app.db` (SQLite) và `chrome-profile/` (profile Chrome riêng cho tính năng tải qua trình xem).

## 7. Xử lý sự cố

- **Nút “Bắt đầu tải” bị xám**: file không có `canDownload = true`. Với video hãy dùng **Tải qua trình xem**.
- **Bấm “Tải qua trình xem” mở ra Chrome mới thay vì Chrome đang dùng**: Chrome thường không mở cổng debug; từ
  Chrome 136, Google chặn remote debugging với profile mặc định. Vì vậy app mở Chrome với profile riêng + cổng
  debug. Chỉ cần đăng nhập Google **một lần** trong cửa sổ đó; profile được lưu lại cho các lần sau. Nếu bạn tự mở
  Chrome với `--remote-debugging-port=9222 --user-data-dir=<profile>`, app sẽ dùng Chrome đó.
- **macOS hỏi mật khẩu Keychain** (“download-drive-io wants to use your confidential information stored in
  io.downloaddrive.app”): app đang đọc `refresh_token` OAuth đã lưu. Nhập mật khẩu đăng nhập macOS rồi chọn
  **Allow** / **Always Allow**. Mỗi lần build lại binary dev, chữ ký thay đổi nên macOS có thể hỏi lại một lần;
  bản release được ký cố định sẽ không bị hỏi nhiều lần.
- **Chrome mở trang Drive nhưng app không bắt được luồng**: đăng nhập Google trong cửa sổ Chrome nếu được yêu cầu,
  bấm **Play** nếu video chưa tự phát và đợi tối đa 180 giây. Kiểm tra cổng `9222` (hoặc `DRIVE_CDP_PORT`) không bị
  chương trình khác chiếm.
- **Job báo “URL stream đã hết hạn”**: xoá job rồi bấm **Tải qua trình xem** lại để bắt URL stream mới.
- **Không tìm thấy Chrome**: cài Google Chrome/Chromium/Edge/Brave hoặc đặt `DRIVE_CHROME_PATH` trỏ tới tệp thực
  thi.
- **Tải xong nhưng thấy mờ hơn bản gốc**: app đã lấy luồng progressive 1080p (~1.9 Mbps với video đã kiểm tra) —
  mức cao nhất trình xem cung cấp. Muốn bản gốc chất lượng cao hơn, chủ sở hữu cần bật quyền tải (rồi dùng **Bắt
  đầu tải**) hoặc gửi file gốc.

## 8. Kiểm tra

```bash
pnpm build
cd src-tauri && cargo test && cargo clippy --all-targets -- -D warnings
```

`cargo test` kiểm tra: đọc ID link Google Drive, làm sạch tên tệp, tạo URL preview an toàn, phân tích phản hồi
`playback` (progressive + định dạng mới của Drive), probe/tải Range của URL stream, và migration CSDL (thêm cột
`stream_url` cho CSDL cũ). `pnpm build` kiểm tra TypeScript và build giao diện Vite.
