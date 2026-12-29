# Hướng dẫn sử dụng Drive Downloader cho người dùng lần đầu

Tài liệu dành cho người sử dụng app. Nếu bạn tự build từ mã nguồn, xem thêm [README.md](README.md) để tạo OAuth
client và cấu hình `.env` trước khi chạy.

## 1. Trước khi bắt đầu

- Có tài khoản Google có quyền xem các video cần tải.
- Có sẵn Google Chrome (hoặc Chromium / Microsoft Edge / Brave) nếu muốn tải video chỉ-xem — app sẽ dùng Chrome
  để bắt luồng phát. Máy không có Chrome vẫn dùng được chế độ tải bằng Drive API.
- Biết thư mục sẽ lưu video (thường là `Downloads`).
- App đã được build kèm OAuth client. Người dùng cuối không cần tạo OAuth client; nếu bạn tự build, làm theo
  mục 2–3 trong [README.md](README.md).

## 2. Đăng nhập Google (một lần)

1. Mở app Drive Downloader.
2. Bấm **Đăng nhập Google** ở góc phải trên. Trình duyệt mở trang đăng nhập Google.
3. Chọn tài khoản và bấm **Cho phép** khi Google hỏi quyền xem Drive (`drive.readonly`).
   - Nếu app của bạn đang ở chế độ Testing / chưa xác minh, Google có thể hiện cảnh báo; với app của chính bạn,
     chọn **Nâng cao** → **Truy cập … (không an toàn)** để tiếp tục.
   - Nếu app ở chế độ **Testing**, phiên đăng nhập (refresh token) hết hạn sau **7 ngày** — khi app báo chưa đăng
     nhập, bấm Đăng nhập Google lại.
4. Sau khi trình duyệt báo thành công, quay lại app. Email tài khoản xuất hiện ở ô chọn góc phải.

Muốn dùng nhiều tài khoản: bấm **Thêm tài khoản** và đăng nhập tài khoản khác. Nút **Đăng xuất** sẽ xoá phiên
đăng nhập của tài khoản đang chọn khỏi máy.

## 3. Tải video được phép tải (có quyền tải)

1. Dán một hoặc nhiều link Google Drive vào ô **Link Google Drive** (mỗi dòng một link; có thể dán link file hoặc
   link thư mục — thư mục sẽ được duyệt để lấy các video bên trong).
2. Bấm **Kiểm tra link**. Bảng kết quả hiện tên, dung lượng và trạng thái từng video:
   - **Tải được**: chủ sở hữu cho phép tải → app tải bản gốc qua Drive API, kiểm tra MD5.
   - **Chủ sở hữu không cho tải**: video chỉ-xem → xem mục 4.
3. Bấm **Chọn thư mục** để chọn nơi lưu. Nếu chưa chọn, app hiện cảnh báo màu vàng cạnh dòng “Lưu vào” và tự mở
   hộp thoại chọn thư mục ngay khi bạn bấm tải; nếu bạn huỷ hộp thoại, app hiện cảnh báo màu vàng nhắc chọn thư
   mục và không bắt đầu tải.
4. Bấm **Bắt đầu tải**. Video được thêm vào bảng **Tiến độ tải** và tải song song theo khúc; có thể tắt app rồi mở
   lại, các khúc đã tải xong được giữ nguyên để tải tiếp (với video tải qua Drive API).
5. Theo dõi tiến độ, tốc độ, thời gian còn lại. Khi trạng thái là **Hoàn tất**, bấm **Mở** để mở tệp.

## 4. Tải video chỉ-xem (“Chủ sở hữu không cho tải”)

Video chỉ-xem không thể tải qua Drive API, nên app dùng cách của extension DriveSnap: mở trang xem trước trong
Chrome, bắt luồng phát mà trình xem dùng rồi tự tải luồng đó về.

1. Dán link video, bấm **Kiểm tra link**.
2. Ở dòng video cần tải, bấm **Tải qua trình xem**. Nếu chưa chọn thư mục lưu, app sẽ tự hỏi — hãy chọn thư mục.
3. App mở một **cửa sổ Chrome mới** với profile riêng của app. Lần đầu tiên, hãy đăng nhập Google ngay trong cửa
   sổ Chrome này (đây là lần đăng nhập riêng của Chrome, tách khỏi lần đăng nhập trong app). Các lần sau app nhớ
   profile nên không cần đăng nhập lại.
4. Trong tab Google Drive vừa mở, bấm **Play** nếu video chưa tự phát. Giữ cửa sổ mở và chờ — app cần bắt phản hồi
   phát video, tối đa 180 giây. Không cần xem hết video.
5. Khi app hiện thông báo **“Đã bắt được luồng 1080p … vào hàng đợi tải”**, video đã nằm trong bảng
   **Tiến độ tải** và app tự tải về thư mục đã chọn. Khi đó có thể đóng cửa sổ Chrome nếu không cần xem.
6. Nút **Dừng** / **Tiếp tục** hoạt động như video thường. Nếu video báo lỗi **“URL stream đã hết hạn”**, hãy xoá
   mục đó rồi bấm **Tải qua trình xem** lại để bắt luồng mới.

Lưu ý:

- Cần bấm **Play** (hoặc để video tự phát) thì Drive mới gửi phản hồi playback để app bắt luồng.
- Chất lượng tối đa là luồng transcode cao nhất trình xem Drive cung cấp — với các video đã kiểm tra là **1080p**
  (H.264 + AAC, thường ~1.9 Mbps). Bản gốc chất lượng cao hơn sẽ không lấy được nếu chủ sở hữu tắt quyền tải; muốn
  lấy bản gốc, chủ sở hữu cần bật quyền tải rồi dùng **Bắt đầu tải**.
- Vì sao phải mở Chrome mới thay vì Chrome đang dùng? Chrome bình thường không mở cổng debug; từ Chrome 136,
  Google chặn remote debugging trên profile mặc định. Vì vậy app mở Chrome với profile riêng để bắt luồng an
  toàn. Chỉ cần đăng nhập một lần trong profile đó.
- App không đọc cookie hay lịch sử Chrome của bạn; phiên đăng nhập nằm trong cửa sổ Chrome do app mở, kết nối
  trực tiếp tới Google.

## 5. Bảng tiến độ và cài đặt

Trạng thái trong bảng **Tiến độ tải**: Chờ tải, Đang tải, Kiểm tra, Tạm dừng, Hoàn tất, Đã có sẵn, Lỗi.

- **Dừng**: tạm dừng mục đang tải/chờ.
- **Tiếp tục**: chạy lại mục đang tạm dừng hoặc lỗi.
- **Mở**: mở thư mục chứa tệp đã tải xong.
- **Xoá**: bỏ mục khỏi hàng đợi (tệp `.part` đang tải dở cũng bị xoá).
- **Xoá mục đã xong**: dọn các mục Hoàn tất / Đã có sẵn khỏi danh sách (không xoá tệp đã tải).

Trong **Cài đặt tải** (cuối trang):

| Cài đặt | Ý nghĩa | Mặc định |
|---|---|---|
| Số video tải cùng lúc | Số job tải đồng thời (1–8) | 2 |
| Số luồng mỗi video | Số kết nối song song cho một video (1–16) | 4 |
| Kích thước khúc (MB) | Kích thước mỗi đoạn HTTP Range (1–256) | 16 |

Bấm **Lưu** sau khi đổi cài đặt.

## 6. Câu hỏi thường gặp

**Nút “Bắt đầu tải” bị xám?**

Video đó có `canDownload = false` (chủ sở hữu không cho tải qua Drive API). Hãy dùng **Tải qua trình xem**.

**Chưa chọn thư mục lưu thì sao?**

App hiện cảnh báo màu vàng cạnh dòng “Lưu vào” khi chưa có thư mục. Khi bạn bấm **Tải qua trình xem** hoặc
**Bắt đầu tải**, app tự mở hộp thoại chọn thư mục; nếu bạn huỷ, app hiện thông báo màu vàng “Bạn chưa chọn thư
mục lưu. Hãy bấm ‘Chọn thư mục’ rồi thử lại.” và không tải gì cả.

**macOS hỏi mật khẩu Keychain?**

Đó là hộp thoại *“download-drive-io wants to use your confidential information stored in io.downloaddrive.app”*.
App cần đọc `refresh_token` Google đã lưu để tự làm mới phiên đăng nhập. Nhập mật khẩu đăng nhập máy Mac rồi chọn
**Allow** / **Always Allow**. Mỗi lần build lại app dev, macOS có thể hỏi lại một lần.

**Tải xong nhưng thấy mờ hơn bản gốc?**

Đó là giới hạn của luồng trình xem: app đã lấy bản progressive 1080p (~1.9 Mbps với video đã kiểm tra), cao nhất
trình xem Drive cung cấp cho tài khoản chỉ-xem. Bản gốc chỉ tải được khi chủ sở hữu cho phép tải (dùng **Bắt đầu
tải**).

**Không thấy tệp đã tải?**

Bấm **Mở** ở dòng đã Hoàn tất, hoặc kiểm tra đúng thư mục đã chọn ở dòng **Lưu vào**. Nếu tên đã tồn tại với dung
lượng khác, app tự thêm ` (1)`, ` (2)`… nên hãy tìm cả các tệp có hậu tố này.

**Chrome mở trang Drive nhưng app không bắt được luồng?**

Kiểm tra bạn đã đăng nhập Google trong cửa sổ Chrome đó và đã bấm **Play** chưa; đợi video tải xong; nếu quá 180
giây hãy bấm **Tải qua trình xem** lại. Đóng bớt chương trình đang chiếm cổng 9222 nếu có.

**Không tìm thấy Chrome?**

Cài Google Chrome/Chromium/Edge/Brave, hoặc nhờ người cài đặt đặt biến môi trường `DRIVE_CHROME_PATH` trỏ tới tệp
thực thi của Chrome.

**Đăng nhập Google bị hết hạn sau vài ngày?**

OAuth client đang ở chế độ Testing (refresh token sống 7 ngày). Bấm **Đăng nhập Google** lại, hoặc chuyển OAuth
client sang *In production* nếu bạn tự quản lý client.

## 7. Tóm tắt nhanh

1. **Đăng nhập Google** (một lần).
2. Dán link → **Kiểm tra link** → chọn thư mục lưu.
3. Video **Tải được** → **Bắt đầu tải**.
4. Video **Chủ sở hữu không cho tải** → **Tải qua trình xem** → đăng nhập Google trong cửa sổ Chrome (lần đầu) →
   bấm **Play** → chờ app báo đã bắt luồng → video tự tải.
5. Xem tiến độ trong bảng **Tiến độ tải**; bấm **Mở** khi Hoàn tất.

Chỉ tải nội dung bạn sở hữu hoặc được phép tải.
