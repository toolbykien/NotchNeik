<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/notchneik-wordmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/notchneik-wordmark-light.svg">
    <img src="app/res/notchneik.svg" width="360" alt="NotchNeik">
  </picture>
</p>

<p align="center">
  <strong>Notch thông minh, gọn nhẹ và hiện đại dành cho Windows 10/11</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?style=flat-square&logo=windows">
  <img alt="Language" src="https://img.shields.io/badge/built%20with-Rust-CE422B?style=flat-square&logo=rust">
  <img alt="Version" src="https://img.shields.io/badge/version-0.2.0-22D3EE?style=flat-square">
  <img alt="i18n" src="https://img.shields.io/badge/i18n-Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%C2%B7%20English%20%C2%B7%20Espa%C3%B1ol-818CF8?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-30D158?style=flat-square">
</p>

---

## Tổng quan

**NotchNeik** mang đến một **thanh Notch sống động** ngay cạnh trên màn hình Windows. Được xây dựng thuần bằng **Rust** trên nền tảng **Direct2D / DirectComposition**, ứng dụng hoạt động mượt mà, tiêu thụ cực ít tài nguyên và hỗ trợ đầy đủ 3 ngôn ngữ (**Tiếng Việt**, **English**, **Español**).

- **Khi thu gọn:** hiển thị gọn gàng giờ, vòng pin, sóng nhạc (equalizer) hoặc ảnh thu nhỏ video đang phát.
- **Khi mở rộng:** bung ra bảng điều khiển đa năng theo phong cách **Obsidian-Aurora** cùng hiệu ứng kính mờ / kính lỏng thời gian thực.
- **Khi có sự kiện hệ thống:** hiển thị nhanh thông báo sạc, tai nghe, Internet, âm lượng, độ sáng, Caps Lock và ngôn ngữ bàn phím rồi tự thu gọn.

---

## Tính năng nổi bật

| Tính năng | Mô tả ngắn |
| :--- | :--- |
| **Thanh tab nổi thông minh** | Mặc định ẩn cho gọn màn hình; rê chuột vào cạnh dưới Notch để mở thanh dock tách rời bên dưới, kèm **tooltip mô tả tên chức năng** khi rê chuột vào từng biểu tượng. |
| **Nhạc & Video** | Tương thích Spotify, Media Player, YouTube trên trình duyệt và mọi trình phát hỗ trợ Windows SMTC. Hỗ trợ ảnh bìa, thanh tua, chuyển bài, âm lượng, tua nhanh `±10s` với video, nút mở nhanh cửa sổ đang phát và **lời bài hát đồng bộ** qua LRCLIB (nhấn vào từng dòng để nhảy tới đoạn tương ứng). |
| **Pomodoro** | Quản lý chu kỳ tập trung / nghỉ ngắn / nghỉ dài với vòng tiến độ trực quan. Tích hợp nút **`−` / `+`** chỉnh nhanh thời gian (±1 phút) cả khi dừng lẫn đang chạy, hỗ trợ cấu hình mẫu, đặt tên từng phiên và tự động chuyển pha. |
| **Uống nước** | Ghi nhận nhanh lượng nước với nút **Uống** và nút **`−`** để giảm/hoàn tác nếu lỡ bấm nhầm. Hiển thị tiến độ mục tiêu ngày, biểu đồ theo giờ và nhắc nhở định kỳ. |
| **Công việc & Lịch biểu** | Thêm nhanh công việc bằng một dòng; mở giao diện **Lịch** phong cách hiện đại với chế độ **Tháng** và **7 ngày tới**, hỗ trợ kéo-thả đổi ngày, danh sách nhãn màu, lặp lại, ghi chú và thông báo *"Đến giờ"* kèm **Báo lại / Xong**. |
| **Kệ tệp (Shelf)** | Kéo thả tệp hoặc thư mục vào Notch để giữ tạm ở tầm tay. Nhấn để mở nhanh hoặc kéo ngược ra ứng dụng/thư mục khác. Gỡ khỏi kệ **không bao giờ xóa tệp gốc**. |
| **Bộ nhớ tạm (Clipboard)** | Lưu lại các đoạn văn bản vừa sao chép để dán lại chỉ bằng một cú nhấn và ghim các mục hay dùng. **Tự động bỏ qua** nội dung riêng tư từ trình quản lý mật khẩu. |
| **Thiết bị không dây** | Theo dõi mức pin tai nghe/chuột Bluetooth, tay cầm Xbox và các thiết bị HID không dây tương thích, kèm cảnh báo khi pin yếu. |
| **Linh vật & Trạng thái hệ thống** | Khi tạm rời máy, linh vật **Bolitas** xuất hiện với hoạt ảnh chớp mắt, ngủ và chào đón khi quay lại. Notch tự ẩn hoàn toàn khi chơi game, xem video hoặc trình chiếu toàn màn hình. |

---

## Cửa sổ Cài đặt

Cửa sổ Cài đặt được thiết kế gọn gàng với **thanh điều hướng trái phân nhóm rõ ràng**, áp dụng thay đổi tức thì và tự động thích ứng theo chế độ Sáng / Tối của Windows:

- **Hệ thống**
  - **Chung:** khởi động cùng Windows, ngôn ngữ (Tiếng Việt / English / Español / theo hệ thống), tốc độ mở khi rê chuột, hiệu ứng nổi lên và hành động nhấp chuột phải.
  - **Màn hình:** chọn màn hình hiển thị trực quan (hoặc tự theo màn hình chính) và tỷ lệ kích thước Notch từ `80%` đến `160%`.
  - **Giao diện:** 6 phong cách (**Rusty Files**, **Cổ điển**, **Khói**, **Kính mờ**, **Kính lỏng**, **Sáng**). Với *Kính mờ* / *Kính lỏng* có thể tinh chỉnh trực tiếp độ mờ, độ trong suốt, khúc xạ/tán sắc/ánh sáng viền, màu sắc, đổ bóng và hiệu năng. Hỗ trợ chế độ tối giản, định dạng ngày/giờ, ẩn khi chụp/chia sẻ màn hình và khi toàn màn hình.
- **Notch**
  - **Trang:** bật/tắt và sắp xếp lại thứ tự 7 trang chức năng (luôn giữ lại tối thiểu 1 trang), cùng tùy chọn lưu hoặc xóa lịch sử bộ nhớ tạm khi đóng ứng dụng.
  - **Thông báo và HUD:** tùy chỉnh thông báo bộ sạc, tai nghe, Internet; HUD âm lượng, độ sáng, Caps Lock và ngôn ngữ bàn phím *(tắt 2 mục bàn phím để NotchNeik ngừng theo dõi bàn phím)*.
  - **Thiết bị:** bật đọc pin không dây, hiển thị trên thanh trạng thái, ngưỡng cảnh báo pin yếu và ẩn/hiện từng thiết bị đã phát hiện.
  - **Linh vật:** bật/tắt linh vật Bolitas và thời gian chờ trước khi xuất hiện.
- **Tiện ích**
  - **Nhạc & video:** bật lời bài hát trực tuyến, equalizer và ảnh thu nhỏ video khi thu gọn.
  - **Pomodoro:** chọn cấu hình mẫu hoặc tùy chỉnh thời lượng, tên từng pha, chu kỳ nghỉ dài, tự động chạy và âm báo.
  - **Uống nước:** đặt mục tiêu hằng ngày, dung tích mỗi lần uống và khung giờ/tần suất nhắc nhở.
  - **Công việc:** bật thông báo *"Đến giờ"* và chỉnh thời gian báo lại.
- **Giới thiệu:** xem phiên bản, mở nhanh thư mục dữ liệu, thư mục nhật ký và giấy phép sử dụng.

---

## Cài đặt & Sử dụng

### Qua Rusty Files *(khuyến nghị)*
1. Mở **Rusty Files → Tiện ích mở rộng (Add-ons) → NotchNeik → Cài đặt (Install)**.
2. Nhấn **Mở (Open)**. Rusty Files sẽ tự quản lý cập nhật; NotchNeik không tự cập nhật ngầm.
3. Trong lần mở đầu tiên, chọn có khởi động cùng Windows hay không *(có thể thay đổi bất cứ lúc nào trong Cài đặt)*.

**Mở cửa sổ Cài đặt bằng một trong các cách sau:**
- Rê chuột vào cạnh dưới Notch đang mở và nhấn biểu tượng **bánh răng**.
- Nhấp chuột phải vào biểu tượng **NotchNeik** ở khay hệ thống (system tray).
- Mở lại **NotchNeik** từ Rusty Files.

### Biên dịch từ mã nguồn

**Yêu cầu:**
- Hệ điều hành Windows 10/11 (x64).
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

Tệp thực thi sau khi build nằm tại: `target\release\notchneik.exe`.

---

## Cấu trúc mã nguồn

```text
NotchNeik/
├── core/                  # Thư viện lõi độc lập OS (notchneik-core)
│   └── src/
│       ├── devices/       # Mô hình thiết bị & pin
│       ├── media/         # Trạng thái phát nhạc, timeline, lời bài hát
│       ├── productivity/  # Pomodoro, Uống nước, Công việc, Kệ tệp, Bộ nhớ tạm
│       ├── system/        # Cài đặt, lưu trữ JSON, i18n (vi/en/es)
│       └── ui/            # Hình học, spring, màu sắc, theme & layout thuần
├── app/                   # Ứng dụng Windows native (notchneik)
│   ├── res/               # Biểu tượng (.svg, .ico) và manifest
│   └── src/
│       ├── app/           # Điều phối vòng đời, thông điệp Win32, frame & lệnh
│       ├── gfx/           # Renderer Direct2D / DirectComposition & shader kính
│       ├── pages/         # Các trang trên Notch & trình Lịch biểu
│       ├── platform/      # Tích hợp hệ thống Windows (đường dẫn, log, lưu tệp)
│       ├── services/      # SMTC, LRCLIB, pin thiết bị, clipboard, fullscreen
│       └── settings_window/ # Cửa sổ Cài đặt & các phân mục
└── assets/brand/          # Bộ nhận diện thương hiệu (wordmark, icon, preview)
```

---

## Quyền riêng tư

- **Hoạt động cục bộ mặc định:** toàn bộ dữ liệu công việc, nước uống, kệ tệp và cài đặt chỉ lưu trên máy tính cá nhân của bạn (`%APPDATA%\NotchNeik`).
- **Kết nối mạng duy nhất:** khi bạn bật và mở **Lời bài hát**, NotchNeik gửi tên bài hát, nghệ sĩ, album và thời lượng tới [LRCLIB](https://lrclib.net) để tải lời đồng bộ.
- **Không yêu cầu quyền quản trị (Administrator)** và **không ghi lại nội dung bạn gõ**.
- **Bảo vệ mật khẩu:** các mục được trình quản lý mật khẩu đánh dấu riêng tư sẽ không bao giờ lưu vào lịch sử bộ nhớ tạm.

---

## Giấy phép

Phát hành theo giấy phép [MIT License](LICENSE).
