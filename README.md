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
  <a href="#cài-đặt--cập-nhật">Cài đặt &amp; Cập nhật</a> ·
  <a href="#cấu-trúc-mã-nguồn">Cấu trúc mã nguồn</a> ·
  <a href="#quyền-riêng-tư">Quyền riêng tư</a>
</p>

---

## Tổng quan

**NotchNeik** biến cạnh trên màn hình Windows thành một **thanh Notch thông minh** luôn sẵn sàng trong tầm tay. Được viết thuần bằng **Rust** trên nền đồ họa gốc của Windows, ứng dụng hoạt động mượt mà, ít tốn tài nguyên và hỗ trợ song ngữ (**Tiếng Việt**, **English**).

Khi thu gọn, Notch hiển thị gọn gàng đồng hồ, ngày dương/âm, mức pin, sóng nhạc, tên bài hát hoặc câu hát hiện tại. Khi rê chuột hoặc nhấp vào, thanh điều khiển mở ra với đầy đủ tiện ích hằng ngày và tự ẩn hoàn toàn khi bạn chơi game hay xem video toàn màn hình.

---

## Tính năng nổi bật

### 🎵 Nhạc, Video & Lời bài hát
- Điều khiển nhanh Spotify, YouTube, trình duyệt và mọi trình phát hỗ trợ Windows Media.
- Tự động tìm và đồng bộ **lời bài hát** (ưu tiên khớp từng từ kiểu karaoke), hỗ trợ bản dịch song ngữ và tự căn chỉnh intro MV YouTube qua SponsorBlock.
- Hiển thị **câu hát trực tiếp ngay trên Notch đóng**, kèm nút bật/tắt micro karaoke và thanh chỉnh **bù độ trễ ±5 giây** để khớp hoàn hảo với nhạc.
- **Nhận diện bài hát đang phát** chỉ bằng một nút bấm qua **Shazam** (miễn phí, không cần khóa API), hỗ trợ dự phòng bằng AudD.

### 🎬 Quay màn hình MP4, Chụp màn hình & OCR
- **Quay video màn hình MP4** không giới hạn thời lượng ở chất lượng **30 / 60 FPS**, hỗ trợ ghi âm thanh hệ thống và micro.
- Có khung đỏ chỉ báo vùng quay (tự ẩn khỏi video), tùy chọn quay con trỏ chuột, ẩn/hiện Notch khi quay và tự đưa video lên Kệ tệp.
- **Chụp màn hình & chú thích** với đầy đủ công cụ vẽ, chèn chữ tiếng Việt, làm mờ vùng nhạy cảm, kính lúp phóng đại, Hoàn tác/Làm lại và kéo chuột ngoài vùng chọn để chọn lại ngay lập tức.
- **Nhận dạng văn bản (OCR)** chạy hoàn toàn ngoại tuyến trên máy, cho phép chỉnh sửa và sao chép chữ ngay sau khi chụp.

### 🧩 Tổng quan (Dashboard), Lịch Âm & Hệ thống
- Lưới 2 cột **Tổng quan** xoay vòng 6 widget: *Thời tiết*, *Hệ thống*, *Pomodoro*, *Uống nước*, *Lịch* và *Thiết bị*.
- **Lịch Âm Việt Nam** với 3 công tắc bật/tắt riêng cho *Lịch biểu*, *Tổng quan* và *cạnh ngày ở Notch đóng*.
- Xem nhanh **thời tiết** theo vị trí tự động hoặc thành phố tùy chọn, cùng thông số **CPU / RAM / GPU / Mạng** theo thời gian thực.

### 📋 Bộ nhớ tạm, Ghi chú nhanh & Kệ tệp
- Lưu lịch sử sao chép cả **văn bản lẫn hình ảnh** (kèm ảnh xem trước nhỏ gọn), hỗ trợ kéo thả thẳng sang ứng dụng khác hoặc kéo ảnh thả vào **Kệ tệp**.
- Tích hợp tab **Ghi chú nhanh & đường dẫn**, cho phép ghim, sao chép hoặc mở nhanh liên kết.
- **Kệ tệp (Shelf)** giữ tạm tệp và thư mục tiện lợi (gỡ khỏi kệ không xóa tệp gốc) kèm tính năng **LAN Drop** chia sẻ qua Wi-Fi bằng mã QR với điện thoại.

### ⏱️ Năng suất, Thiết bị, Thông báo & Linh vật
- **Pomodoro** tập trung theo chu kỳ, **nhắc uống nước** kèm biểu đồ theo giờ và **Công việc & Lịch biểu** (xem theo tháng hoặc 7 ngày tới, hỗ trợ lặp lại và kéo đổi ngày).
- Theo dõi pin **tai nghe, chuột Bluetooth, tay cầm Xbox** và cảnh báo khi pin yếu.
- Hiển thị gọn **HUD & thông báo hệ thống Windows** (sạc, tai nghe, mạng, âm lượng, độ sáng, Caps Lock, bộ gõ, thông báo ứng dụng).
- **5 linh vật tương tác** (*Bolitas*, *Neko*, *Pixel*, *Kitsune*, *Mochi*) có thể vuốt ve, xem trước và tùy chọn luôn hiển thị khi rảnh.

### ✨ Giao diện & Tùy biến
- Chọn kiểu **Notch cổ điển** gắn mép màn hình hoặc **Viên thuốc nổi (Floating Pill)**.
- Nhiều phong cách nền: *Cổ điển*, *Khói*, *Kính mờ*, *Kính lỏng* và *Sáng*.
- Neo ở cạnh trên (**Trái / Giữa / Phải**) hoặc giữ **`Alt` + kéo chuột trái** để đặt tự do ở bất kỳ đâu trên màn hình.
- Hỗ trợ tìm kiếm nhanh **`Ctrl + F`** trong Cài đặt và tự động ẩn khi toàn màn hình.

---

## Thao tác nhanh & Phím tắt

| Thao tác | Kết quả |
| :--- | :--- |
| **Rê chuột / Nhấp vào Notch đóng** | Mở thanh điều khiển. |
| **Rê chuột cạnh dưới Notch mở** | Hiện thanh chuyển tab, nút Cài đặt và nút Ghim. |
| **Nhấp đơn / Nhấp đúp khoảng trống** | Đóng Notch / Ghim hoặc bỏ ghim giữ Notch luôn mở. |
| **Nút tròn nhấp nháy đỏ (khi đang quay)** | Điều khiển dừng/lưu video MP4 trong khi vẫn dùng được các tab khác. |
| **Nhấp chuột phải lên Notch** | Bật/tắt chế độ tối giản hoặc chuyển sang tab tiếp theo (tùy chọn). |
| **`Alt` + kéo chuột trái trên Notch** | Di chuyển tự do vị trí Notch. |
| **`PrintScreen`** *(mặc định)* | Chụp màn hình (ẩn Notch). |
| **`Ctrl+Shift+S`** *(mặc định)* | Chụp màn hình (kèm Notch). |
| **`Ctrl+F`** *(trong Cài đặt)* | Tìm kiếm nhanh tùy chọn cài đặt. |

---

## Cài đặt & Cập nhật

### 1. Tải bản dựng sẵn (GitHub Releases)
1. Tải phiên bản mới nhất tại **[Releases](https://github.com/toolbykien/NotchNeik/releases)**:
   - `notchneik-<ver>-x64.zip` cho Windows 64-bit (Intel/AMD).
   - `notchneik-<ver>-arm64.zip` cho Windows ARM64.
2. Giải nén và chạy `NotchNeik-<ver>.exe`.
3. Kiểm tra và tải bản cập nhật mới trực tiếp trong **Cài đặt → Giới thiệu**.

### 2. Biên dịch từ mã nguồn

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
│       └── settings_window/ # Cửa sổ Cài đặt Dark Mode & tìm kiếm Ctrl+F
├── assets/brand/            # Bộ nhận diện thương hiệu (wordmark, icon, preview)
└── tools/                   # Script đóng gói release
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
