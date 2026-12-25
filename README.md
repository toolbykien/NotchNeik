<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/notchneik-wordmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/notchneik-wordmark-light.svg">
    <img src="app/res/notchneik.svg" width="360" alt="NotchNeik">
  </picture>
</p>

<p align="center">
  <strong>Thanh Notch sống động, siêu nhẹ và đa năng cho Windows 10/11</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20(x64%20%C2%B7%20ARM64)-0078D4?style=flat-square&logo=windows">
  <img alt="Language" src="https://img.shields.io/badge/built%20with-Rust-CE422B?style=flat-square&logo=rust">
  <img alt="Version" src="https://img.shields.io/badge/version-v2.2.1-22D3EE?style=flat-square">
  <img alt="i18n" src="https://img.shields.io/badge/i18n-Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%C2%B7%20English-818CF8?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-30D158?style=flat-square">
</p>

<p align="center">
  <a href="#tổng-quan">Tổng quan</a> ·
  <a href="#tính-năng-nổi-bật">Tính năng</a> ·
  <a href="#thao-tác-nhanh--phím-tắt">Thao tác &amp; Phím tắt</a> ·
  <a href="#cửa-sổ-cài-đặt">Cài đặt</a> ·
  <a href="#cài-đặt--cập-nhật">Tải về &amp; Biên dịch</a> ·
  <a href="#cấu-trúc-mã-nguồn">Kiến trúc</a> ·
  <a href="#quyền-riêng-tư">Quyền riêng tư</a>
</p>

---

## Tổng quan

**NotchNeik** biến cạnh trên màn hình Windows thành một **thanh Notch thông minh** luôn sẵn sàng trong tầm tay. Được viết thuần bằng **Rust** trên nền tảng **Direct2D / DirectComposition**, ứng dụng giữ độ mượt cao, tự động giải phóng GPU khi rảnh và hỗ trợ song ngữ (**Tiếng Việt**, **English**).

- **Bố cục cân đối trên 8 trang chức năng:** kích thước mở **`460 × 156 dp`** (`560 × 156 dp` khi mở Lời bài hát) được căn chỉnh đồng bộ trên cả Nhạc, Pomodoro, Uống nước, Kệ tệp, Công việc, Thiết bị, Bộ nhớ tạm và Tổng quan (Dashboard).
- **Hình dáng & vị trí linh hoạt:** chọn giữa **Notch cổ điển** hoặc **Viên thuốc nổi (Floating Pill)**; neo cạnh trên tại **Giữa**, **Trái**, **Phải**, hoặc giữ **`Alt` + kéo chuột trái** để đặt tự do trên màn hình.
- **Đa dạng chất liệu hiển thị:** **Cổ điển**, **Khói**, **Kính mờ** (hỗ trợ backend **DWM HostBackdrop / Acrylic** zero-copy gốc), **Kính lỏng**, **Sáng** cùng chế độ đồng bộ giao diện **Rusty Files**.
- **Thích ứng theo ngữ cảnh:** khi thu gọn hiển thị đồng hồ, ngày dương/âm, vòng pin, sóng nhạc, ảnh thu nhỏ video, tên bài hoặc **dòng lời bài hát trực tiếp**; khi có sự kiện hệ thống hiện HUD/thông báo gọn rồi tự ẩn; tự ẩn khi chơi game hoặc trình chiếu toàn màn hình.

---

## Tính năng nổi bật

### 🎵 Nhạc, Video, Lời bài hát đồng bộ & Nhận diện bài hát
- **Tương thích rộng rãi:** hoạt động với Spotify, Media Player, YouTube/trình duyệt và mọi trình phát hỗ trợ Windows SMTC.
- **Hiệu ứng ảnh bìa trượt mượt:** ảnh bìa (từ đĩa xoay tròn hoặc hình thu nhỏ video ở Notch đóng) trượt và biến hình liền mạch vào khung ảnh bìa khi mở trang **Nhạc / Lời bài hát**, và thu mượt ngược lại khi đóng Notch.
- **Lời bài hát đồng bộ (ưu tiên khớp từng từ / Karaoke):**
  - Đồng hồ đơn điệu theo nhịp (`LyricClock`) kèm bộ hẹn giờ hạt nhân (`~0%` CPU khi chờ giữa câu hát).
  - Ưu tiên bản **Word-Synced (karaoke)** khi truy vấn **LRCLIB**, kết hợp nguồn dự phòng tùy chọn **NetEase Cloud Music** (mặc định tắt, hỗ trợ bản dịch song ngữ `tlyric` và **YRC** từng từ).
  - Tự căn chỉnh đoạn intro/hội thoại MV YouTube qua **SponsorBlock** (`music_offtopic`, SHA-256 4-hex k-anonymity), tự co giãn tốc độ cho track `Slowed` / `Sped Up` / `Nightcore` / `Daycore`, kèm bộ nhớ đệm đĩa bền vững 5 MB LRU (TTL 14 ngày / âm 3 ngày).
  - Nút bật/tắt lời bài hát dạng **micro karaoke** (mặc định bật); tự **chuyển màu xanh** báo hiệu đã tìm thấy lời ngay cả khi khung lời đang đóng.
- **Lời bài hát trực tiếp trên Notch đóng:** hiển thị câu hát theo thời gian thực và tự co giãn bề rộng pill; loại trừ lẫn nhau với tùy chọn *Hiển thị tên bài hát* khi đóng.
- **Bù độ trễ lời bài hát rõ ràng:** thanh trượt và ô nhập số trực tiếp theo giây trong phạm vi **`−5.0 s` đến `+5.0 s`** (bước `0.1 s`, kèm 3 nút **`−0.1` / `0` / `+0.1`**), tự mô tả hướng sớm/muộn và áp dụng đồng thời cho cả trang Lời bài hát lẫn Notch đóng.
- **Nhận diện bài hát (Song Recognition):** thu 6 giây âm thanh hệ thống qua WASAPI Loopback ngay từ trang Nhạc, tạo chữ ký âm thanh thuần Rust và nhận diện qua **Shazam** làm nguồn mặc định (miễn phí, không cần khóa API), tự dự phòng sang **AudD** khi cần. Khi bấm tìm kiếm, notch tự mở rộng nhẹ cạnh dưới để hiển thị kết quả mà không chiếm khoảng trống thừa lúc bình thường.

### 🎬 Quay video màn hình MP4, Chụp màn hình & OCR ngoại tuyến
- **Quay video màn hình MP4 chuyên nghiệp:**
  - Mã hóa **H.264 + AAC (48 kHz stereo, 192 kbps)** bằng **Windows Media Foundation**, **không giới hạn thời lượng** (tự chuyển định dạng `MM:SS` / `H:MM:SS`).
  - Hỗ trợ tùy chọn chất lượng **30 / 60 FPS**, ghi **âm thanh hệ thống** (WASAPI Loopback, mặc định bật) và ghi **micro** (mặc định tắt).
  - **Khung đỏ viền vùng quay** chỉ hiển thị trên màn hình để căn chỉnh, hoàn toàn không xuất hiện trong video nhờ `WDA_EXCLUDEFROMCAPTURE`.
  - Hỗ trợ bật/tắt **quay con trỏ chuột** (hiển thị đúng lớp phía trên Notch), bật/tắt **ẩn/hiện Notch trong video** (mặc định hiện), chọn thư mục lưu tùy ý và tự động thêm video lên **Kệ tệp**.
  - **Nút điều khiển quay hình tròn nhấp nháy đỏ** đặt riêng bên trái thanh dock — vẫn sử dụng bình thường các tab khác trong khi quay; menu chuột phải ở khay hệ thống tự chuyển thành ***"Dừng & lưu quay màn hình"*** khi đang quay.
- **Chụp màn hình & Chú thích:**
  - Phím tắt toàn cục tách riêng *chụp ẩn Notch* và *chụp kèm Notch*.
  - Kéo chuột **bên ngoài vùng chọn hiện tại** ở bất kỳ công cụ nào để hủy vùng cũ và vẽ ngay vùng chọn mới.
  - Kính lúp pixel luôn hiển thị, thanh công cụ di chuyển tự do, hỗ trợ **Hoàn tác / Làm lại (Undo/Redo)**, khung chữ nhật, ellipse, mũi tên, đường thẳng, vẽ tự do, đánh số bước, bong bóng thoại, chèn chữ tiếng Việt sắc nét (**BeVietnamPro**), làm mờ (pixelate), sao chép ảnh, lưu PNG và gửi thẳng lên Kệ tệp.
- **OCR cục bộ (ONNX):** nhận dạng văn bản hoàn toàn ngoại tuyến, đa luồng (hỗ trợ Tiếng Việt, CJK, Hàn, Cyrillic, Thái...), nạp sẵn mô hình khi mở chụp; cửa sổ kết quả tự đặt ngoài vùng chọn và cho phép chỉnh sửa, bôi đen, sao chép trực tiếp.

### 🧩 Tổng quan (Dashboard), Lịch Âm Việt Nam & Giám sát hệ thống
- **Trang Tổng quan dạng lưới Carousel:** 2 cột xoay vòng độc lập **6 mini-widget** (*Thời tiết*, *Hệ thống CPU/RAM/GPU/Mạng*, *Pomodoro*, *Nước*, *Lịch & Âm lịch Việt Nam*, *Thiết bị*).
- **Lịch Âm Việt Nam linh hoạt:** tách thành **3 công tắc độc lập** (đều mặc định tắt) để tùy chỉnh riêng cho **Lịch biểu**, **Tổng quan**, và **cạnh ngày ở Notch đóng**.
- **Thời tiết & Giám sát hệ thống:** dự báo thời tiết qua Open-Meteo (tự định vị IP hoặc chọn thành phố riêng), cập nhật **CPU / RAM / GPU VRAM / tốc độ mạng** mỗi 2 giây khi trang Tổng quan đang bật.

### 📋 Bộ nhớ tạm, Ghi chú nhanh, Kệ tệp & LAN Drop QR
- **Lịch sử bộ nhớ tạm (Văn bản & Hình ảnh):** lưu văn bản và ảnh (`CF_DIB` / `CF_DIBV5`) kèm thumbnail bo góc và kích thước `W×H`, nhấp để sao chép lại.
- **Kéo-thả OLE hai chiều:** nắm kéo thẳng văn bản, ghi chú hoặc ảnh từ Notch ra ứng dụng khác — hoặc kéo ảnh từ tab Bộ nhớ tạm thả ngược vào Notch để chuyển sang **Kệ tệp**.
- **Ghi chú nhanh & Bookmarks:** chuyển đổi nhanh giữa *Nhớ tạm* và *Ghi chú*, hỗ trợ ghim, sao chép nhanh hoặc nhấn mở thẳng URL.
- **Kệ tệp (Shelf) & LAN Drop QR:** dải 7 thẻ rộng rãi (`58 dp/thẻ`, thumbnail `44 × 44 dp`), chọn nhiều / *Chọn tất cả*, kéo ra ngoài không xóa tệp gốc. Tích hợp **LAN Drop** chia sẻ nội bộ qua Wi-Fi bằng **mã QR** (`72 × 72 dp`), hỗ trợ cả thư mục và tải hàng loạt từ trình duyệt điện thoại.

### ⏱️ Năng suất, Thiết bị, Thông báo Windows & 5 Linh vật
- **Pomodoro:** vòng tiến độ trực quan, đồng hồ lớn, nút **`−` / `+`** chỉnh nhanh thời gian (±1 phút), cấu hình mẫu, đặt tên từng pha và tự chuyển pha.
- **Uống nước:** bố cục 2 cột với biểu đồ cột theo giờ nằm trong thẻ nền nhẹ, nút **`−`** hoàn tác, mục tiêu ngày và nhắc nhở định kỳ.
- **Công việc & Lịch biểu:** thêm việc nhanh một dòng; mở **Lịch** ở chế độ **Tháng** và **7 ngày tới** với kéo-thả đổi ngày, nhãn màu, lặp lại, ghi chú và nhắc *"Đến giờ"* kèm **Báo lại / Xong**.
- **Thiết bị không dây:** thẻ thiết bị cân đối theo 1 hoặc 2 cột; theo dõi pin tai nghe/chuột Bluetooth, tay cầm Xbox và thiết bị HID tương thích kèm cảnh báo pin yếu.
- **HUD & Thông báo ứng dụng Windows:** sạc, tai nghe, mạng, âm lượng, độ sáng, Caps Lock, ngôn ngữ bàn phím và phản chiếu **toast thông báo ứng dụng Windows** qua UI Automation.
- **5 Linh vật tương tác:** **Bolitas**, **Neko**, **Pixel**, **Kitsune** và **Mochi** với hành động ngẫu nhiên, hỗ trợ vuốt ve, xem trước trực tiếp trong Cài đặt và chế độ *Luôn hiển thị linh vật*.

### ✨ Giao diện, Kính mờ & Vị trí linh hoạt
- **2 hình dáng:** *Notch cổ điển* (gắn mép màn hình) và *Viên thuốc nổi (Floating Pill)*.
- **5 kiểu chất liệu:** *Cổ điển*, *Khói*, *Kính mờ* (tùy chọn backend **DWM HostBackdrop / Acrylic** zero-copy không cần ẩn Notch khỏi ảnh chụp), *Kính lỏng*, *Sáng* — cộng thêm đồng bộ skin **Rusty Files**.
- **Vị trí neo & kéo thả tự do:** chọn **Giữa**, **Trái**, **Phải** (hoặc nút **Đặt lại**) luôn đưa Notch về đúng vị trí mặc định và xóa độ lệch kéo tay; giữ **`Alt` + kéo chuột trái** để di chuyển tự do.
- **Ẩn thông minh:** mặc định **tắt** tùy chọn *Ẩn khi chụp và chia sẻ màn hình* (không còn tự bật khi đổi kiểu kính hay theo skin Rusty Files), chỉ bật khi bạn chủ động chọn; tự động ẩn khi có ứng dụng toàn màn hình.

---

## Thao tác nhanh & Phím tắt

| Thao tác | Kết quả |
| :--- | :--- |
| **Rê chuột / Nhấp vào Notch đóng** | Mở bảng điều khiển (tốc độ mở tùy chỉnh trong Cài đặt). |
| **Rê chuột cạnh dưới Notch mở** | Hiện thanh dock chọn tab nổi kèm nút Quay (khi đang quay), Cài đặt và Ghim. |
| **Nhấp đơn vào khoảng trống** | Đóng Notch (khi không ghim). |
| **Nhấp đúp vào khoảng trống** | Ghim Notch luôn mở; nhấp đúp lần nữa để bỏ ghim và đóng. |
| **Nút Ghim tròn cạnh thanh tab** | Bật/tắt chế độ ghim giữ Notch luôn mở. |
| **Nút tròn nhấp nháy đỏ (trái thanh tab)** | Mở điều khiển trình quay MP4 khi đang quay video. |
| **Nhấp chuột phải lên Notch** | Bật/tắt chế độ tối giản *hoặc* chuyển sang **tab tiếp theo** (tùy chọn). |
| **`Alt` + kéo chuột trái trên Notch** | Di chuyển tự do vị trí Notch trên màn hình. |
| **`PrintScreen`** *(mặc định)* | Chụp màn hình (ẩn Notch). |
| **`Ctrl+Shift+S`** *(mặc định)* | Chụp màn hình (kèm Notch). |
| **`Ctrl+F`** *(trong Cài đặt)* | Tìm kiếm nhanh song ngữ mọi mục cài đặt. |

---

## Cửa sổ Cài đặt

Giao diện **Dark Mode** gồm **4 nhóm / 12 mục** gọn gàng, hỗ trợ tìm kiếm nhanh **`Ctrl + F`**, áp dụng tức thì và **nhấp vào số cạnh thanh trượt để nhập trực tiếp**:

- **Hệ thống:**
  - **Chung:**
    - *Khởi động & ngôn ngữ:* khởi động cùng Windows, ngôn ngữ (`Tiếng Việt` / `English` / theo hệ thống).
    - *Tương tác:* tốc độ mở notch, hiệu ứng nổi lên khi di chuột, hành động nhấp chuột phải (*Tối giản* / *Tab tiếp theo*).
    - *Trang trên Notch:* trang mặc định khi mở, bật/tắt và sắp xếp thứ tự 8 trang bằng nút `↑`/`↓` (luôn giữ tối thiểu 1 trang).
    - *Bộ nhớ tạm:* tùy chọn lưu lịch sử ra đĩa kèm bảo vệ nội dung riêng tư.
  - **Giao diện** *(đã gộp toàn bộ mục Màn hình)*:
    - Chọn màn hình hiển thị trực quan, tỷ lệ kích thước (`80%` – `160%`), vị trí neo (**Giữa / Trái / Phải**) & đặt lại độ lệch kéo thả.
    - Hình dáng (*Notch cổ điển* / *Viên thuốc nổi*), kiểu dáng (*Rusty Files*, *Cổ điển*, *Khói*, *Kính mờ*, *Kính lỏng*, *Sáng*) và tinh chỉnh thông số kính (gồm tùy chọn **DWM HostBackdrop / Acrylic** cho Kính mờ).
    - Chế độ tối giản, định dạng ngày/giờ, ẩn khi chụp và chia sẻ màn hình (mặc định tắt) và ẩn khi toàn màn hình.
- **Notch:**
  - **Tiện ích & Lịch Âm:** 3 công tắc độc lập cho **Lịch Âm Việt Nam** (*Trên Lịch biểu*, *Trên Tổng quan*, *Cạnh ngày ở Notch đóng*), Widget Thời tiết (thành phố / tự định vị IP) và Giám sát hệ thống (CPU/RAM/GPU/Mạng).
  - **Thông báo và HUD:** sạc, tai nghe, Internet, thông báo ứng dụng Windows và HUD âm lượng, độ sáng, Caps Lock, ngôn ngữ bàn phím.
  - **Thiết bị:** theo dõi pin không dây, ngưỡng cảnh báo pin yếu và ẩn/hiện từng thiết bị.
  - **Linh vật:** chọn 1 trong 5 linh vật (có xem trước trực tiếp), bật *Luôn hiển thị linh vật* và chỉnh thời gian chờ.
- **Tiện ích:**
  - **Nhạc & video:** lời bài hát đồng bộ (mặc định bật), SponsorBlock, nguồn dự phòng NetEase (mặc định tắt), dịch song ngữ, equalizer, ảnh thu nhỏ video khi đóng, tên bài / lời trực tiếp trên Notch đóng, độ dày viền nhạc, **bù độ trễ `−5.0 s` đến `+5.0 s`**, và cấu hình Nhận diện bài hát (Shazam mặc định / khóa API AudD dự phòng).
  - **Pomodoro:** mẫu thời gian, thời lượng, tên pha, chu kỳ nghỉ dài, tự chuyển pha và âm báo.
  - **Uống nước:** mục tiêu ngày, dung tích mỗi lần uống, khung giờ và tần suất nhắc nhở.
  - **Công việc:** bật thông báo *"Đến giờ"* và chỉnh thời gian báo lại.
  - **Quay/Chụp màn hình** *(tách 2 nhóm rõ ràng)*:
    - *Chụp màn hình:* phím tắt toàn cục (ẩn/kèm Notch), tự thêm ảnh lưu vào Kệ tệp, ngôn ngữ OCR mặc định và quản lý gói mô hình OCR.
    - *Quay màn hình:* quay con trỏ chuột, khung đỏ báo vùng quay, ẩn/hiện Notch trong video, ghi âm thanh hệ thống, ghi âm micro, chất lượng **30 / 60 FPS**, thư mục lưu video và tự thêm video vào Kệ tệp.
- **Giới thiệu:** tự kiểm tra bản cập nhật mới từ GitHub (mỗi ngày 1 lần, kèm dấu chấm xanh báo trên nút Cài đặt), tiến trình tải về, mở nhanh thư mục dữ liệu, nhật ký và giấy phép.

---

## Cài đặt & Cập nhật

### 1. Tải bản dựng sẵn (GitHub Releases)
1. Tải phiên bản mới nhất tại **[Releases](https://github.com/toolbykien/NotchNeik/releases)**:
   - `notchneik-<ver>-x64.zip` cho Windows 64-bit (Intel/AMD).
   - `notchneik-<ver>-arm64.zip` cho Windows ARM64.
2. Giải nén và chạy `NotchNeik-<ver>.exe`.
3. Kiểm tra và tải bản cập nhật mới trực tiếp trong **Cài đặt → Giới thiệu**.

### 2. Qua Rusty Files *(nếu sử dụng)*
1. Mở **Rusty Files → Tiện ích mở rộng (Add-ons) → NotchNeik → Cài đặt (Install)**.
2. Nhấn **Mở (Open)** để khởi chạy.

### 3. Biên dịch từ mã nguồn

**Yêu cầu:**
- Windows 10/11 (x64 hoặc ARM64).
- Toolchain [Rust](https://rustup.rs) (edition `2021`).

```powershell
# Kiểm tra định dạng & lint
cargo fmt --check
cargo clippy --workspace -- -D warnings

# Chạy toàn bộ unit test
cargo test --workspace --locked

# Biên dịch bản phát hành (release)
cargo build -p notchneik --release --locked
```

Tệp thực thi sau khi biên dịch nằm tại: `target\release\notchneik.exe`.

**Mở cửa sổ Cài đặt bằng cách:**
- Rê chuột vào cạnh dưới Notch đang mở và nhấn biểu tượng **bánh răng**.
- Nhấp chuột phải vào biểu tượng **NotchNeik** ở khay hệ thống (system tray).

---

## Cấu trúc mã nguồn

```text
NotchNeik/
├── core/                    # Thư viện lõi độc lập OS (notchneik-core)
│   ├── assets/fonts/        # Font BeVietnamPro cho chữ chú thích/OCR tiếng Việt
│   └── src/
│       ├── capture/         # State trình chỉnh sửa ảnh, rasterizer & phím tắt
│       ├── devices/         # Mô hình thiết bị & cảnh báo pin
│       ├── media/           # SMTC timeline, LRC/YRC parser, LRCLIB, NetEase, SponsorBlock, Shazam, cache
│       ├── productivity/    # Pomodoro, Nước, Công việc, Lịch Âm, Kệ tệp, Clipboard, Ghi chú
│       ├── system/          # Cài đặt, lưu trữ JSON, telemetry, thời tiết, updater & i18n (en/vi)
│       └── ui/              # Hình học, spring, kính, theme, linh vật, bố cục các trang & QR
├── app/                     # Ứng dụng Windows native (notchneik)
│   ├── res/                 # Biểu tượng (.svg, .ico), manifest & shader glass.hlsl
│   └── src/
│       ├── app/             # Vòng đời ứng dụng, thông điệp Win32, frame & lệnh
│       ├── capture_window/  # Overlay chụp màn hình, kính lúp & thanh công cụ chú thích
│       ├── gfx/             # Renderer Direct2D / DirectComposition, glass & DWM HostBackdrop
│       ├── pages/           # 8 trang Notch, Lịch biểu & điều khiển trình quay MP4
│       ├── platform/        # Win32: cửa sổ, affinity, kéo-thả OLE, khay hệ thống, đường dẫn
│       ├── services/        # Media/SMTC, lyrics, recognize, recorder (MP4+WASAPI), OCR ONNX,
│       │                    # notifications (UIA), weather, telemetry, LAN Drop, clipboard, updater
│       └── settings_window/ # Cửa sổ Cài đặt Dark Mode (4 nhóm / 12 mục) & tìm kiếm Ctrl+F
├── assets/brand/            # Bộ nhận diện thương hiệu (wordmark, icon, preview)
└── tools/                   # Script đóng gói release / add-on
```

---

## Quyền riêng tư

- **Hoạt động cục bộ mặc định:** công việc, nhật ký uống nước, kệ tệp, ghi chú nhanh và cài đặt chỉ lưu trên máy của bạn (`%APPDATA%\NotchNeik`, bộ nhớ đệm và nhật ký tại `%LOCALAPPDATA%\NotchNeik`).
- **Kết nối mạng tùy chọn & minh bạch:**
  - **Lời bài hát:** khi bật *Lời bài hát* hoặc *Lời bài hát trực tiếp trên notch đóng*, gửi siêu dữ liệu bài hát tới [LRCLIB](https://lrclib.net), nguồn dự phòng tùy chọn **NetEase Cloud Music** (mặc định tắt), và tiền tố SHA-256 4 ký tự hex tới **SponsorBlock** cho MV YouTube.
  - **Nhận diện bài hát:** chỉ thu 6 giây âm thanh loopback khi bạn bấm *Nhận diện*; mặc định gửi chữ ký âm thanh (fingerprint, không gửi file âm thanh gốc) tới **Shazam** (`amp.shazam.com`), và chỉ dự phòng sang `api.audd.io` khi có cấu hình / Shazam không tìm thấy.
  - **Thời tiết:** chỉ gọi `ipwho.is` (khi để trống tên thành phố) và `api.open-meteo.com` mỗi 30 phút khi bật cả Widget Thời tiết và trang Tổng quan.
  - **Cập nhật phiên bản:** kiểm tra bản phát hành mới từ GitHub Releases (1 lần/ngày hoặc khi kiểm tra thủ công).
  - **Gói ngôn ngữ OCR:** chỉ tải về khi bạn chủ động chọn tải gói mở rộng; nhận dạng văn bản chạy hoàn toàn ngoại tuyến.
  - **LAN Drop:** chỉ mở máy chủ tạm thời trong mạng Wi-Fi nội bộ khi bạn bật và tự dừng ngay khi tắt.
- **Không yêu cầu quyền quản trị (Administrator)** và **không ghi lại nội dung bạn gõ**.
- **Bảo vệ mật khẩu:** các mục được trình quản lý mật khẩu đánh dấu riêng tư (`ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`, `CanIncludeInClipboardHistory = 0`) không bao giờ được lưu vào lịch sử bộ nhớ tạm.

---

## Giấy phép

Phát hành theo giấy phép [MIT License](LICENSE).
