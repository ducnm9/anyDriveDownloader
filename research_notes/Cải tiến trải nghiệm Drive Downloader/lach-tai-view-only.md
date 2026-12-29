# Lách tải video Google Drive CHỈ-XEM (canDownload=false) — khảo sát hướng đi + nâng cấp CDP

Bối cảnh app hiện tại (audited): Chrome profile riêng qua CDP → tab `/file/d/<id>/preview` → **chờ user bấm
Play** (timeout 180s) → bắt response `/playback?auditContext` qua `Network.responseReceived` → **giữ duy nhất URL
chất lượng cao nhất** (viewer.rs:141-149, 1080→720→360) → tải stream chunked Range → URL chữ ký hết hạn thì user
xoá job + capture lại tay; tab không đóng sau capture.

Nhãn nguồn: **(a) VERIFIED-from-source** (đọc code/docs trực tiếp), **(b) community-report-only**, **(c) inference**.

---

## 1. yt-dlp `googledrive` extractor + gdown — phát hiện lớn nhất: endpoint `/playback` gọi TRỰC TIẾP không cần trình duyệt

### Takeaway
yt-dlp master (rework trong [PR #14746](https://github.com/yt-dlp/yt-dlp/pull/14746)) vàít nhất 2 dự ánwild khác
(**nianzhibai/91** Go backend, **tachiyomi/aniyomi GoogleDrivePlayerExtractor**) không bắt `/playback` từ trình
duyệt nữa — họ **gọi thẳng endpoint JSON của chính Google** mà trình xem Drive dùng:
`…/v1/drive/media/<fileId>/playback?key=<API key public>` + header `Referer/Origin: https://drive.google.com/`.
Response chính là response app đang bắt qua CDP (cùng schema `mediaStreamingData.formatStreamingData.
progressiveTranscodes/adaptiveTranscodes`) — nghĩa là **khoan CDP cho video public/chia-se-link có thể bỏ hẳn**,
chỉ còn 1 HTTP call. Video view-only *trong tài khoản* cần **cookie web-login** gửi kèm (+`X-Goog-AuthUser`,
`SAPISIDHASH`) — cookie đó export được từ chính Chrome profile của app qua CDP.

### Cited Findings
- **yt-dlp `GoogleDriveIE._real_extract` (master)** — (a) VERIFIED-from-source,
  [googledrive.py](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/googledrive.py):
  ```python
  video_info = self._download_json(
      f'https://content-workspacevideo-pa.googleapis.com/v1/drive/media/{video_id}/playback',
      video_id, 'Downloading video webpage',
      query={'key': 'AIzaSyDVQw45DwoYh632gvsP5vPDqEKvb-Ywnb8'},
      headers={'Referer': 'https://drive.google.com/'})
  ```
  API key là **hardcode trong extractor** (key public của Google workspace-video API). Duyệt cả
  `('adaptiveTranscodes', 'progressiveTranscodes')`, mỗi format lấy `itag`, `transcodeMetadata`
  (mimeType→ext, width, height, videoFps, **contentLength**, videoCodecString, audioCodecString),
  `mediaMetadata.title/duration/thumbnails`, `timedTextDetails` (subtitle XML).
- yt-dlp còn giữ **luồng source-file** song song: `https://drive.usercontent.google.com/download?id=<id>&export=download&confirm=t`;
  nếu response có `Content-Disposition` → đó là file gốc (dùng **redirect URL** làm download URL để tính đúng
  cookie, tránh redirect loop google.com↔googleusercontent.com, #23919); nếu không → parse trang confirm lấy
  `<form id="download-form" action=…>` → gọi lại action đó (`confirm` token flow) — (a) cùng nguồn.
- **gdown (wkentaro, bản mới)** — (a) VERIFIED-from-source, [download.py](https://github.com/wkentaro/gdown/blob/main/gdown/download.py):
  cùng flow confirm-page nhưng parse **3 dạng**: `href="/uc?export=download…"`, `#download-form` (+ mọi input
  hidden thành query params), và JSON `"downloadUrl":"…"`; lỗi hiện qua `<p class="uc-error-subcaption">`
  ("Too many users have viewed or downloaded this file recently"…). Cookie tự dùng ở `~/.cache/gdown/cookies.txt`,
  UA mặc định giả Chrome/158, chunk 512KB, có vendored `_ytdlp_shim`. **Không có nhánh riêng cho video view-only**
  → gdown chỉ đi endpoint uc/export (file gốc), không dùng playback transcode.
- **View-only với yt-dlp — kết quả cộng đồng LẪN LỘN** (đúng như nghe nói):
  - Anonymous (không cookie), video view-only chia-se-link công khai: thường **được** — claim cộng đồng:
    "yt-dlp seems to be able to download view-only videos from Drive, at least if they are publicly available
    to anyone with the link" — (b) [video-downloadhelper discussion #383](https://github.com/aclap-dev/video-downloadhelper/discussions/383).
  -[#15945](https://github.com/yt-dlp/yt-dlp/issues/15945) (2026-02): video "does not have download permissions"
    → `ERROR … Unable to download JSON metadata: HTTP Error 403` ngay ở endpoint playback JSON — (b).
  -[#14592](https://github.com/yt-dlp/yt-dlp/issues/14592) (2025-10): invite-only + download-disabled, **kể cả
    khi export cookie Firefox** → "You don't have permission to access this video"; maintainer: có thể duplicate
    #15945, "Try to re-extract cookies manually in an incognito window … you *should* get a 403" (ngụ ý: cookie
    hợp lệ thì endpoint sống, cookie rotator/anonymous thì 403) — (b).
  -[#17983](https://github.com/yt-dlp/yt-dlp/issues/17983) (2026-11): lỗi "Sign into your Google Account to
    continue to play this video. The limit has been hit for viewers who aren't signed in" → **Google rate-limit
    cả anonymous playback kể cả file public**; "we need cookies and see/use #16088" — (b).
  - [PR #16088](https://github.com/yt-dlp/yt-dlp/pull/16088) (mở): "[ie/googledrive] Fix authentication — Fixes
    #15945" → hướng vá chính thức là **cookie auth**, chưa merge tại thời điểm khảo sát — (a/b).
  - [#9301](https://github.com/yt-dlp/yt-dlp/issues/9301) (mở): "Support `WEB_EMBEDDED_PLAYER` client for
    cookieless download links" — hướng cookieless nữa đang explored — (b).
  → Kết luận thực dụng: **public/anyone-with-link → endpoint playback anonymous chạy được nhưng dễ dính
  rate-limit/403; tài khoản + link share → gần như bắt buộc cookie web-login**.
- **nianzhibai/91** (Go, web app xem video từ Drive) — (a) VERIFIED-from-source,
  [playback.go](https://github.com/nianzhibai/91/blob/main/backend/internal/drives/googledrive/playback.go)
  + [playback_test.go](https://github.com/nianzhibai/91/blob/main/backend/internal/drives/googledrive/playback_test.go):
  - Endpoint: `https://workspacevideo-pa.clients6.google.com/v1/drive/media/<id>/playback?key=<cùng API key>`
    (host khác yt-dlp: `clients6.google.com` vs `googleapis.com` — cùng service).
  - Header đầy đủ cho file cần đăng nhập: `Cookie: <web login cookie, có SAPISID/SID>`,
    `Authorization: SAPISIDHASH <computed from cookie + time>`, `Origin/Referer: https://drive.google.com/`,
    `X-Goog-AuthUser: <0|1…>` (multi-account), `User-Agent: <browser UA>`; **chặn redirect** để cookie không bị
    mang đi chỗ khác; `401` → "cookie web-login hết hạn"; `429` → đọc **`Retry-After`** header.
  - Parse stream URL: chỉ nhận host `*.c.drive.google.com` path `/videoplayback`; **đọc param `expire` (unix
    giây) trong URL để tính `Expires` (trừ 15s margin)**; label chất lượng bằng `min(width,height)` p; sort theo
    `width*height` rồi bitrate; có `ClientRedirectSafe` + relay qua `.c.drive.google.com`.
  - "Account authorization comes from the administrator's **Google login cookie**" — tức cả dự án production này
    xác nhận: **cookie web-login là chìa khoá cho video cần đăng nhập**.
- **tachiyomi/aniyomi `GoogleDrivePlayerExtractor`** — (a) VERIFIED-from-source,
  [GoogleDrivePlayerExtractor.kt](https://github.com/Kohi-den/extensions-source/blob/main/lib/googledriveplayer-extractor/src/main/java/eu/kanade/tachiyomi/lib/googledriveplayerextractor/GoogleDrivePlayerExtractor.kt):
  mở URL trong **WebView → intercept request playback API → extract cookie từ WebView CookieManager → tự gọi lại
  playback URL bằng OkHttp kèm `Cookie` + `Referer`** → parse progressiveTranscodes (+ adaptive tách audio/video).
  Đây chính là mô hình "WebView/CDP làm 1 lần để lấy cookie, còn lại gọi thẳng API" —closest với kiến trúc app.

### Inferences
- **Hướng #1 cho app (nâng cấp lớn nhất của cơ chế hiện có)**: thêm `capture_playback_direct(file_id)` — gọi
  endpoint playback bằng reqwest. Ba tier auth tăng dần: (1) anonymous + key + Referer (file public — free,
  không cần Chrome); (2) + cookie export từ chính Chrome profile app qua CDP `Network.getCookies`
  (file share-with-account); (3) + `SAPISIDHASH`/`X-Goog-AuthUser` nếu gặp 403 (copy hàm `playbackAuthorization`
  của nianzhibai/91 hoặc đọc từ chính request playback mà CDP đã bắt được — **passive capture bắt cả header**).
  Chỉ khi cả 3 tier fail (invite-only khắt khe, rate-limit) mới fall back sang flow CDP-mở-tab-hiện tại.
  → Batch 10 video view-only có thể không cần mở Chrome chút nào.
- App đã có sẵn parser response playback trong `viewer.rs` (cả định dạng mới) → phần JSON parse dùng lại nguyên
  vẹn, chỉ thêm HTTP client + nguồn cookie.
- yt-dlp không cần `auditContext` và nianzhibai cũng không → xem mục 6.

### Gaps
- Chưa chạy thực nghiệm endpoint với chính app (chỉ đọc source + issues).
- `SAPISIDHASH` compute chi tiết nằm trong hàm `playbackAuthorization()` của nianzhibai/91 chưa đọc; công thức
  chuẩn là `SHA1(sapisid_value + ' ' + origin + ' ' + timestamp)` (biết rộng rãi, cần xác minh từ code họ).
- PR #16088 chưa merge → chưa biết yt-dlp sẽ chọn cách cookie chính thức nào (có thể học luôn).

---

## 2. CDP tự bấm Play thay user + biến thể trang

### Takeaway
Có **3 cơ chế đáng gờm** để xoá bước "chờ user bấm Play": (1) thêm flag
`--autoplay-policy=no-user-gesture-required` khi app tự spawn Chrome (app đã kiểm soát args — dễ nhất, được xác
nhận bởi chính Chromium team); (2) `Runtime.evaluate` với `userGesture: true` (tham số chính thức của CDP:
"execution should be treated as initiated by user in the UI"); (3) `Input.dispatchMouseEvent` gửi click thật vào
toạ độ nút Play. Đồng thời README DriveSnap + consent spec cho thấy viewer **có thể fire `/playback` ngay khi
tab mở mà không cần bấm Play** (overlay hiện "automatically") — cần đo lại trên viewer hiện tại. Trang
`/preview` là bản iframe-friendly nhẹ nhất; `/view` gửi `X-Frame-Options: SAMEORIGIN`.

### Cited Findings
- CDP `Runtime.evaluate` có tham số **`userGesture: boolean` — "Whether execution should be treated as initiated
  by user in the UI"** — (a) [CDP Runtime domain docs](https://chromedevtools.github.io/devtools-protocol/tot/Runtime).
- Chromium autoplay: "if the element is a **muted** video element, the gesture lock check will be bypassed";
  unlock gesture lock bằng `play()`/`load()` trong response của user gesture — (a)
  [chromium docs/media/autoplay.md](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/docs/media/autoplay.md);
  muted-autoplay-eligible trong [autoplay_policy.cc](https://github.com/chromium/chromium/blob/main/third_party/blink/renderer/core/html/media/autoplay_policy.cc).
- Cờ chính thức: **`--autoplay-policy=no-user-gesture-required`** — do chính Chromium media team (Charley
  Robinson) khuyến nghị cho automation/headless — (b) [headless-dev google group](https://groups.google.com/a/chromium.org/g/headless-dev/c/zxPyN5f8MAQ).
- DriveSnap overlay hiện **tự động** khi mở trang file: "Open a video on Google Drive … **The overlay appears
  automatically** — pick a quality and Snap or Queue" (không nói "bấm Play trước"); consent spec: "Content script
  loads on `drive.google.com/file/*` and presents consent dialog… Service worker parses only matching Drive
  playback responses" — (a) [README](https://github.com/ducnm9/DriveSnap) +
  [debugger-consent-design.md](https://github.com/ducnm9/DriveSnap/blob/main/docs/superpowers/specs/2026-08-14-debugger-consent-design.md).
  DriveSnap repo có **0 issue/PR** (API trả rỗng) → không có thêm bằng chứng từ issues.
- DriveSnap overlay UI: `ORDER = ["1080p","720p","360p"]`, `RES_LABEL` Full HD/HD/SD, filename
  `snap-<randomId>-<quality>-<date>.mp4`, có batch bar "queue all"/"download all" — (a)
  [overlay.js](https://github.com/ducnm9/DriveSnap/blob/main/overlay.js).
- Biến thể trang: `/file/d/ID/preview` load được trong **iframe**; `/view` gửi `X-Frame-Options: SAMEORIGIN`;
  `/embed` là biến thể iframe chính thức — (b) [u2l.ai spec table](https://u2l.ai/tools/google-drive-direct-link-generator)
  (bảng technical specs, test thực tế).
- yt-dlp `_VALID_URL` chấp nhận cả `drive.google.com|docs.google.com` + `uc|open|download|file/d/` — (a) source mục 1.

### Inferences
- **Chiến lược autoplay 3 lớp cho flow CDP** (mỗi lớp fail thì lớp sau): (1) spawn Chrome thêm
  `--autoplay-policy=no-user-gesture-required` (đã control args → ~1 dòng); (2) sau `Page.loadEventFired`,
  `Runtime.evaluate({expression: "document.querySelector('video')?.play()", userGesture: true})` — nếu không có
  `<video>` (viewer chưa mount player) thì `Page.addScriptToEvaluateOnNewDocument` inject MutationObserver tự
  play khi `<video>` xuất hiện (kèm `muted=true` để chắc chắn pass gesture lock, muted chỉ ảnh hưởng autoplay
  chứ không ảnh hưởng request `/playback`); (3) `Input.dispatchMouseEvent` click toạ độ nút Play (chính giữa
  viewer) như fallback cuối. Xác suất `/playback` fire không cần gesture thật: cao — bằng chứng DriveSnap
  overlay-tự-hiện + fact user-gesture chỉ chặn *âm thanh khởi động*, còn **request metadata playback của viewer
  thường được fetch khi player mount** (c) — cần verify thực nghiệm 1 lần trên `/preview` và `/embed`.
- `/embed` nhẹ hơn `/preview`/`/view` (không chrome UI của Drive) → hợp mở hàng loạt; tuy nhiên cần test vì một
  số viewer behaviour có thể khác nhau giữa các trang (c).
- Với hướng **direct-endpoint (mục 1)** thì bài toán autoplay chỉ còn là fallback path — giá trị của mục này
  giảm xuống còn "làm flow CDP hiện tại hết đau" cho invite-only files.

### Gaps
- Không tìm được bằng chứng trực tiếp (issue/forum) rằng Drive viewer fire `/playback` **chắc chắn** không cần
  click — chỉ suy ra từ hành vi tài liệu hoá của DriveSnap. Cần 1 phép thử: mở `/embed` với flag autoplay, đo
  có bắt được response không.
- Chưa so sánh thời gian fire của `/preview` vs `/embed` vs `/view`.

---

## 3. Endpoint uc/export cho video view-only + vòng đời stream URL

### Takeaway
Endpoint `drive.usercontent.google.com/download?id=…&export=download&confirm=t` phục vụ **file gốc** — với video
`canDownload=false` về lý lẽ bị chặn đúng chỗ đó (quyền download nằm ở đây), không có báo cáo đáng tin nào nói
nó trả file/transcode cho view-only video (chỉ có "ask the owner" từ các blog SEO). Biến thể `&t=c` **chưa thấy
báo cáo nào** — chỉ đáng thử thực nghiệm. Ngược lại, **stream URL của playback thì vòng đời rõ**: param `expire`
unix giây ngay trong URL (parse ra là biết chính xác TTL), **Range hoạt động thật** (player seek + downloader
resume), và quy tắc sống còn: **đừng sửa query string đã ký** — dùng header `Range`, re-encode query là mất chữ
ký → 403.

### Cited Findings
- Flow confirm-token của uc/export: `confirm=t` skip trang virus-scan; file private cần OAuth token; "Too many
  users have viewed or downloaded this file recently" = quota tạm thời, **thường reset trong 24h** — (b)
  [mergedocs.pro](https://www.mergedocs.pro/download-large-file-google-drive-curl-wget),
  [googledrivedownloader.com](https://googledrivedownloader.com/google-drive-direct-download-link-large-files);
  response có `Accept-Ranges: bytes` (resume được) — (b) [u2l.ai](https://u2l.ai/tools/google-drive-direct-link-generator).
- yt-dlp xử lý đúng flow này (confirm page → `download-form` action → gọi lại) — (a) mục 1. gdown cũng vậy —
  (a) mục 1. Cả hai đều nhắm **file tải được**; không có nhánh view-only riêng.
- Blog hướng dẫn view-only (sekin.in ×3, pcnmobile, rottenwifi, technologydots, live2tech — 2024–2026): tất cả
  đều kết luận "owner tắt thì **hỏi chủ bật lên hoặc gửi bản MP4**" — không có ai đề cập endpoint lách nào —
  (b) [sekin.in](https://sekin.in/how-to-download-view-only-google-drive-videos-in-2026) và các bài cùng tên.
  Đây là tín hiệu: **uc/export cho view-only video không phải hướng wild đang được chia sẻ**.
- **TTL/expire**: nianzhibai/91 đọc param `expire` (unix giây) trong stream URL, đặt `Expires = expire − 15s`
  — (a) [playback.go](https://github.com/nianzhibai/91/blob/main/backend/internal/drives/googledrive/playback.go).
  Phía YouTube (họ hàng googlevideo.com): "Direct URLs are signed by Google and **expire (about 6 hours)** and
  are bound to the IP that requested them" — (b) [yt-edge-api README](https://github.com/Braddock20/yt-edge-api)
  (số liệu YouTube, Drive transcode có thể khác — nhưng đọc được `expire` tận trong URL nên không cần phỏng đoán).
- **IP/UA binding**: nianzhibai/91 truyền **User-Agent browser** vào `PlaybackSource.StreamLink.Headers` và relay
  "ClientRedirectSafe" qua `.c.drive.google.com` — (a) source; test xác nhận UA là tham số bắt buộc
  (`PlaybackSourcesWithUserAgent` báo lỗi nếu UA rỗng). Community: URL Drive "often tied to the requesting IP
  and/or cookies" — (b) [sitepoint forum 2026-11](https://www.sitepoint.com/community/t/how-do-sites-like-driveseed-and-gdflix-generate-google-hosted-direct-video-download-urls/491004).
  App hiện tải stream bằng reqwest cùng máy chạy Chrome (cùng IP public) + UA Chrome → chưa từng 403 → **không
  bind IP chặt ở quy mô 1 người dùng** (c, nhất quán với dữ liệu app).
- **Range hoạt động thật**: invidious-companion proxy video playback **forward header `range`** vào query
  googlevideo — (a) [videoPlaybackProxy.ts](https://github.com/iv-org/invidious-companion/blob/master/src/routes/videoPlaybackProxy.ts);
  "They do support HTTP Range requests — that's how the Drive player seeks and how download managers resume"
  — (b) sitepoint forum trên.
- **Quy tắc chống 403 khi chia khúc**: kkdai/youtube: "Use the HTTP Range header **instead of rewriting the
  signed query string**. Re-encoding videoplayback URLs can invalidate signatures and trigger 403" — (a)
  [client.go](https://github.com/kkdai/youtube/blob/master/client.go).
- yt-dlp dùng `http_chunk_size: 10MB` cho format Drive (downloader_options) — chia khúc 10MB là mức đã được
  community kiểm chứng — (a) googledrive.py.

### Inferences
- **Nâng cấp tức thì cho app** (từ finding trên): (1) parse param `expire` của stream URL → hiển thị "hết hạn
  sau X phút" + **chủ động re-capture trước khi hết hạn** (thay vì chờ job fail rồi bắt user xoá + bấm lại);
  (2) giữ nguyên chiến lược Range-header (app đang đúng — chỉ cần đảm bảo không re-encode query, kkdai warning);
  (3) khi re-capture: gọi direct-endpoint (mục 1) để lấy URL mới **không cần mở lại tab**.
- `&t=c` (transcode export) là ẩn số thú vị nhưng không báo cáo nào → xếp vào "1 phép thử 15 phút": `curl`
  với cookie + `t=c` xem có trả transcode không. Nếu được → hướng mới hoàn toàn không cần CDP cho view-only.
- uc/export + cookie của chính Chrome profile (app đã có cookie sẵn trong `chrome-profile/`) là phép thử thứ 2
  đáng làm cùng ngày.

### Gaps
- TTL chính xác của Drive transcode (phụ thuộc `expire` từng URL — đọc được lúc chạy, chưa có số thống kê).
- Kết quả endpoint `…&t=c` cho view-only: chưa ai báo cáo → gap thuần.
- IP-binding của Drive transcode khi máy tải khác máy chạy Chrome: chưa test.

---

## 4. Chất lượng transcode — 3 quality trong MỘT response, trần 1080p

### Takeaway
Google Help ghi rõ: **trần playback 1920×1080** kể cả nguồn 4K → app không bỏ mất gì khi chỉ chọn 1080p. Response
playback **luôn chứa cả progressive lẫn adaptive trong MỘT lần gọi** (cả 3 extractorwild đều traverse cả hai
mảng trong cùng response), mỗi entry có `transcodeMetadata.height` + `contentLength` → first-wins per-quality
như DriveSnap là port trực tiếp, và app nên **label bằng `height` thật** thay vì chỉ itag 18/22/37.

### Cited Findings
- Google Drive Help (chính thức): "You can upload video of any resolution… **The maximum playback resolution is
  1920 x 1080**" — (a) [support.google.com/drive/answer/2423694](https://support.google.com/drive/answer/2423694);
  xác nhận thêm: DASH adaptive transcode bật cho **mọi video upload mới từ 2024** — (b)
  [9to5google/release notes 2024-03](https://9to5google.com/2024/03/01/google-drive-video).
- yt-dlp traverse `('adaptiveTranscodes','progressiveTranscodes')` **trong cùng video_info một lần gọi** — (a)
  googledrive.py. nianzhibai/91 cũng vậy (`ProgressiveTranscodes` + `AdaptiveTranscodes` cùng struct response)
  — (a) playback.go. tachiyomi extractor likewise (progressive + adaptive audio/video tách riêng) — (a) .kt.
- DriveSnap map itag 18/22/37 → 360/720/1080, fallback `qualityLabel`, first-wins per quality — (a)
  background.js (round 1). nianzhibai/91 label bằng `min(width,height)+"p"` từ metadata, không tin itag — (a).
- App hiện (README §5): adaptive 1080p có metadata bitrate cao nhưng file thực tế thấp hơn progressive → app cố
  tình chọn progressive — quyết định này vẫn đúng khi expand multi-quality (chỉ cần note adaptive chỉ để
  tham khảo/ghép ffmpeg sau).

### Inferences
- Nâng cấp app (Dễ): parser giữ **map quality→URL** (từ `transcodeMetadata.height`: 1080/720/360 + bất kỳ mức
  nào Google trả) thay vì 1 URL cao nhất; UI cho chọn per-job. Trần 1080p được Google xác nhận → không cần tìm
  "hidden 4K transcode".
- Adaptive (video-only + audio-only tách) + ffmpeg ghép là hướng "chất lượng cao hơn progressive" đã được app
  khảo sát và reject — giữ nguyên kết luận đó.

### Gaps
- Liệt kê itag đầy đủ của response hiện đại (ngoài 18/22/37) chưa có từ nguồn bắt được thực tế — chỉ có code
  xử lý generic của 3 dự án.

---

## 5. Rate limit / "unusual traffic" / `auditContext`

### Takeaway
Hai tầng rate limit khác nhau: (1) **quota theo file** ("Too many users have viewed or downloaded…", reset
~24h) cho endpoint uc/export public; (2) **rate limit anonymous playback** ("Sign into your Google Account…
limit hit for viewers who aren't signed in") — cookie giải quyết cả hai. `auditContext` chỉ là query param audit
logging mà **viewer** tự gắn vào request; các client gọi direct (yt-dlp, nianzhibai, tachiyomi) đều **không có**
vẫn hoạt động → không bắt buộc, regex của app nên nới lỏng.

### Cited Findings
- Anonymous playback bị rate-limit: "Sign into your Google Account to continue to play this video. The limit has
  been hit for viewers who aren't signed in. Google rate limited anonymous view for drive items even with public
  access we need cookies" — (b) [yt-dlp #17983](https://github.com/yt-dlp/yt-dlp/issues/17983) (2026-11, maintainer).
- 429 trên endpoint playback là bệnh cũ: [yt-dlp #1636](https://github.com/yt-dlp/yt-dlp/issues/1636),
  [#17983](https://github.com/yt-dlp/yt-dlp/issues/17983); nianzhibai/91 parse `Retry-After` header khi 429 —
  (a) playback.go.
- Quota per-file public: "Too many users have viewed or downloaded this file recently… resets within 24 hours"
  — (b) [gdown #325/#406/#111](https://github.com/wkentaro/gdown/issues/325) + Google Help 2423534; gdown có
  message riêng cho trường hợp này — (a) download.py.
- `auditContext`: DriveSnap regex `/playback?auditContext` — (a) background.js; nhưng yt-dlp/nianzhibai/tachiyomi
  gọi `/v1/drive/media/<id>/playback?key=…` **không có auditContext** và lấy được formats — (a) cả 3 sources.
  Google's audit_context.proto là hạ tầng audit logging chung của Google — (b) không tìm thấy doc riêng cho
  tham số này → nó là param audit logging gắn bởi viewer client, không phải bắt buộc.
- Pacing: không có số liệu công bố "bao nhiêu lần/giờ thì dính" — chỉ có bằng chứng 429/Retry-After tồn tại
  (b/a như trên) + quota reset 24h.

### Inferences
- Chiến lược pacing cho batch direct-endpoint: **1 request/file, tuần tự hoặc ≤2 song song, delay 2–5s giữa các
  file** cho anonymous; dùng cookie thì thoáng hơn nhiều; tôn trọng `Retry-After`; khi gặp "Sign into your Google
  Account" → tự động chuyển tier cookie (mục 1) thay vì fail.
- Nới regex capture trong viewer.rs từ `/playback?auditContext` thành `/playback` (giữ check host
  googleapis/clients6/c.drive.google.com) — bắt cả trường hợp Drive đổi param.

### Gaps
- Ngưỡng rate limit cụ thể (số request/giờ) — không công bố ở đâu.

---

## 6. Wildcards đáng giá khác (2025–2026)

### Takeaway
Bộ techniquewild đáng giá nhất đều quy về một mẫu: **"container trình duyệt (WebView/CDP) đăng nhập 1 lần →
lấy cookie → gọi playback API trực tiếp"** (tachiyomi, nianzhibai/91 đều làm đúng vậy). App đã có sẵn Chrome
profile + CDP nên chỉ thiếu 2 bước: export cookie (`Network.getCookies`) và gọi API. Ngoài ra: `Network.enable`
**passive trước khi navigate** (tránh vấn đề attach consent của DriveSnap), và `Page.addScriptToEvaluateOnNewDocument`
để inject autostart.

### Cited Findings
- tachiyomi extractor: WebView intercept → CookieManager.extract → OkHttp GET playback kèm Cookie+Referer — (a)
  mục 1/4. nianzhibai/91: cùng mẫu với "administrator's Google login cookie" — (a) mục 1.
- CDP `Network.getCookies`/`Storage.getCookies`: có trong CDP Network/Storage domain — (a)
  [CDP docs](https://chromedevtools.github.io/devtools-protocol/) (domain tồn tại; chi tiết command không đọc
  riêng từng trang).
- DriveSnap consent model (per-tab, memory-only, re-consent khi SPA navigate) — (a) consent spec mục 2: app
  dùng CDP thô (không `chrome.debugger`) nên không dính bài toán consent này, nhưng learn được: **attach listener
  TRƯỚC khi navigate** để không miss response đầu tiên.
- `--autoplay-policy=no-user-gesture-required` — (b) mục 2.
- `X-Goog-AuthUser` cho multi-account cookie — (a) nianzhibai/91.
- yt-dlp `impersonate` (TLS fingerprint impersonation) xuất hiện trong traceback #15945 (`impersonate`/
  `require_impersonation` params) — (b) issue #15945 — hướng chống 403 nâng cao nếu Google siết TLS fingerprint.

### Inferences
- Kiến trúc đích cho M4/M5: **`capture_playback(file_id)` 3-tier**: direct anonymous → direct + cookie (từ
  Chrome profile) → CDP tab flow (autoplay flag + userGesture + passive listener). Mỗi tier chỉ chạy khi tier
  trước trả 401/403/rate-limit. User chỉ còn thấy 1 nút "Tải qua trình xem" như cũ nhưng 90% case không bao giờ
  mở Chrome.
- Cookie export nên làm **1 lần/lúc app start** (hoặc khi 401): `Network.getCookies(urls=[google.com])` qua
  profile đã có → cache trong RAM/SQLite ((encryption như stream_url hiện tại — đừng ghi log).

### Gaps
- Chi tiết `Network.getCookies` args chưa đọc riêng; `SAPISIDHASH` formula chưa xác minh từ code nianzhibai.

---

## BẢNG XẾP HẠNG — hướng nào đáng làm nhất

| # | Hướng | Nguồn chứng minh | Tin cậy | Độ khó | Ghi chú | Đợt |
|---|---|---|---|---|---|---|
| 1 | **Direct playback endpoint** (`…/v1/drive/media/<id>/playback?key=…` + Referer; tier cookie nếu cần) | yt-dlp master (a), nianzhibai/91 (a), tachiyomi (a); view-only public: community (b) #383, 403 case #15945 (b) | ★★★★★ (public), ★★★★ (cookie) | **Dễ–Vừa** (1 HTTP call + parser có sẵn) | Bỏ được Chrome cho đa số case; batch không cần Play | **M4** |
| 2 | **Export cookie từ Chrome profile qua CDP `Network.getCookies`** → nuôi hướng 1 (+`X-Goog-AuthUser`, cân nhắc SAPISIDHASH) | nianzhibai/91, tachiyomi (a) | ★★★★ | **Dễ** | Làm cùng lúc #1; cache + mask như stream_url | **M4** |
| 3 | **Bỏ bước bấm Play trên flow CDP**: flag `--autoplay-policy=no-user-gesture-required` khi spawn + `Runtime.evaluate` `userGesture:true` (+ MutationObserver inject nếu cần) | CDP docs (a), Chromium autoplay docs (a), headless-dev (b), DriveSnap auto-overlay (a/c) | ★★★★ | **Dễ–Vừa** | Nâng cấp flow hiện có; cần 1 phép thử xác nhận /playback fire không cần click | **M4** |
| 4 | **Multi-quality 1 response** (map height→URL, chọn per-job; nới regex `/playback` bỏ auditContext) | googledrive.py, nianzhibai, DriveSnap overlay (a) | ★★★★★ | **Dễ** | Nâng cấp trực tiếp viewer.rs:141-149 | **M4** |
| 5 | **Parse `expire` trong stream URL** → tự re-capture trước khi hết hạn (qua direct endpoint, không mở tab) | nianzhibai/91 (a) | ★★★★★ | **Dễ** | Xoá hẳn pain "xoá job + capture lại tay" | **M4** |
| 6 | **Passive `Network.enable` trước navigate** + đóng tab sau capture + hàng hoá batch qua viewer | CDP docs (a), DriveSnap consent spec (a) | ★★★★ | **Vừa** | Chỉ cần cho tier-3 CDP | **M5** |
| 7 | **Pacing + Retry-After + tier fallback tự động** (anonymous→cookie→CDP; tôn trọng Retry-After; "Sign in…" → chuyển tier) | #17983 (b), nianzhibai (a) | ★★★★ | **Vừa** | Điều kiện để batch 10–50 video không dính rate-limit | **M5** |
| 8 | **Phép thử `uc/export&t=c`** (transcode export) và uc/export + cookie cho view-only | chưa có báo cáo — gap | ★★ (chưa rõ) | **Dễ** (curl 15 phút) | Nếu sống → hướng mới hoàn toàn, zero CDP | Thử ở **M4** |
| 9 | Trang `/embed` thay `/preview` cho batch viewer (nhẹ hơn, iframe-native) | u2l spec table (b) | ★★★ | **Dễ** (đổi URL) | Cần so实测 fire-time; giữ fallback | **M5** |
| 10 | yt-dlp `impersonate` (TLS fingerprint) nếu Google siết | #15945 traceback (b) | ★★ | **Khó** (reqwest → impersonation lib) | Chỉ khi 403 hàng loạt | Để đó |

**Đề xuất đợt 1 (M4)**: #1+#2+#4+#5 + phép thử #8 — biến "Tải qua trình xem" thành direct-endpoint-first với
CDP là fallback; thêm #3 (flag autoplay) vì rẻ. **Đợt 2 (M5)**: #6+#7+#9 khi làm batch lớn.

---

## Nguồn chính

| Nguồn | Nội dung | Link |
|---|---|---|
| yt-dlp googledrive.py | Endpoint playback direct + uc/confirm flow (a) | [github.com/yt-dlp/yt-dlp … googledrive.py](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/googledrive.py) |
| nianzhibai/91 playback.go | Endpoint clients6 + cookie/SAPISIDHASH/expire/Retry-After (a) | [github.com/nianzhibai/91](https://github.com/nianzhibai/91/blob/main/backend/internal/drives/googledrive/playback.go) |
| tachiyomi GoogleDrivePlayerExtractor.kt | WebView→cookie→gọi playback (a) | [Kohi-den/extensions-source](https://github.com/Kohi-den/extensions-source/blob/main/lib/googledriveplayer-extractor/src/main/java/eu/kanade/tachiyomi/lib/googledriveplayerextractor/GoogleDrivePlayerExtractor.kt) |
| gdown download.py | Confirm-page 3 dạng, quota message (a) | [github.com/wkentaro/gdown](https://github.com/wkentaro/gdown/blob/main/gdown/download.py) |
| yt-dlp issues | #14746 rework, #15945 view-only 403, #14592 cookies, #16088 auth fix PR, #17983 anonymous rate-limit, #9301 WEB_EMBEDDED_PLAYER |各 issue linked trong notes |
| DriveSnap | README (auto-overlay), background.js, overlay.js, consent spec (a) | [github.com/ducnm9/DriveSnap](https://github.com/ducnm9/DriveSnap) |
| CDP Runtime | `userGesture` param (a) | [chromedevtools.github.io](https://chromedevtools.github.io/devtools-protocol/tot/Runtime) |
| Chromium autoplay | gesture lock, muted bypass, `--autoplay-policy` flag (a/b) | [autoplay.md](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/docs/media/autoplay.md), [headless-dev](https://groups.google.com/a/chromium.org/g/headless-dev/c/zxPyN5f8MAQ) |
| Google Drive Help 2423694 | Trần playback 1080p (a) | [support.google.com](https://support.google.com/drive/answer/2423694) |
| kkdai/youtube client.go | Range header thay vì re-encode signed query (a) | [github.com/kkdai/youtube](https://github.com/kkdai/youtube/blob/master/client.go) |
| invidious-companion | Proxy playback forward Range (a) | [videoPlaybackProxy.ts](https://github.com/iv-org/invidious-companion/blob/master/src/routes/videoPlaybackProxy.ts) |
| video-downloadhelper #383 | Claim view-only public được bằng yt-dlp (b) | [discussion](https://github.com/aclap-dev/video-downloadhelper/discussions/383) |