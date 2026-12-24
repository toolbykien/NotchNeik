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
  <img alt="Version" src="https://img.shields.io/badge/version-v2.0.1-22D3EE?style=flat-square">
  <img alt="i18n" src="https://img.shields.io/badge/i18n-Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%C2%B7%20English%20%C2%B7%20Espa%C3%B1ol-818CF8?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-30D158?style=flat-square">
</p>

<p align="center">
  <a href="#tính-năng-nổi-bật">Tính năng</a> ·
  <a href="#thao-tác-nhanh--phím-tắt">Thao tác &amp; Phím tắt</a> ·
  <a href="#cửa-sổ-cài-đặt">Cài đặt</a> ·
  <a href="#cài-đặt--cập-nhật">Tải về &amp; Biên dịch</a> ·
  <a href="#cấu-trúc-mã-nguồn">Kiến trúc</a> ·
  <a href="#quyền-riêng-tư">Quyền riêng tư</a>
</p>

---

## Tổng quan

**NotchNeik** biến cạnh trên màn hình Windows thành một **thanh Notch thông minh** luôn sẵn sàng trong tầm tay. Được viết thuần bằng **Rust** trên nền tảng **Direct2D / DirectComposition**, ứng dụng giữ độ mượt cao, tự động giải phóng GPU khi rảnh và hỗ trợ đầy đủ 3 ngôn ngữ (**Tiếng Việt**, **English**, **Español**).

- **Hai hình dáng linh hoạt:** chọn giữa **Notch cổ điển** (dính cạnh trên có tai lõm) hoặc **Viên thuốc nổi (Floating Pill)** tách khỏi mép trên màn hình và bo tròn 4 góc theo phong cách Dynamic Island.
- **Đa dạng chất liệu hiển thị:** **Cổ điển**, **Khói**, **Kính mờ**, **Kính lỏng**, **Sáng** cùng chế độ đồng bộ giao diện **Rusty Files**. Hiệu ứng kính sao chép và khúc xạ nền phía sau theo thời gian thực trên Windows 10/11.
- **Thích ứng thông minh:** khi thu gọn hiển thị đồng hồ, vòng pin, sóng nhạc, đĩa xoay, tên bài hoặc **dòng lời bài hát trực tiếp**; khi có sự kiện hệ thống hiện HUD/thông báo gọn rồi tự ẩn; tự ẩn hoàn toàn khi chơi game hoặc trình chiếu toàn màn hình.

---

## Tính năng nổi bật

### 🎵 Nhạc, Video & Lời bài hát đồng bộ
- **Tương thích rộng rãi:** hoạt động với Spotify, Media Player, YouTube/trình duyệt và mọi trình phát hỗ trợ Windows SMTC.
- **Lời bài hát trực tiếp trên Notch đóng (Closed Lyric Pill):** hiển thị câu hát đang hát theo thời gian thực, tự động co giãn chiều ngang pill theo độ dài câu kèm hiệu ứng trượt/mờ mượt mà khi đổi câu. Có thể chọn **Hiển thị tên bài hát** *hoặc* **Lời bài hát trực tiếp** trên Notch đóng (đối lập nhau, chỉ bật tối đa 1 trong 2 hoặc cùng tắt).
- **Hiệu ứng ảnh bìa trượt mượt:** ảnh bìa (từ đĩa xoay tròn hoặc hình thu nhỏ video ở Notch đóng) trượt và biến hình liền mạch vào khung ảnh bìa khi mở trang **Nhạc / Lời bài hát**, và thu mượt ngược lại khi đóng Notch.
- **Bù độ trễ lời bài hát:** thanh kéo cân giữa từ `-20` đến `+20` (mặc định `0`, mỗi nấc tương ứng `0.1 s` cộng vào `SYNC_LAG_S`), áp dụng đồng thời cho cả trang Lời bài hát và Notch đóng.
- **Điều khiển đầy đủ:** thanh tua, chuyển bài, âm lượng, tua nhanh `±10s` với video, ảnh thu nhỏ video khi đóng, viền phát sáng theo màu ảnh bìa (tùy chỉnh độ dày), đĩa than xoay khi trình duyệt không trả về siêu dữ liệu/ảnh bìa, và nút nhảy thẳng tới **cửa sổ / tab trình duyệt đang phát**.
- **Lời bài hát đồng bộ qua LRCLIB:** cuộn mượt theo nhịp bài hát, nhấn vào từng dòng để tua tới đúng đoạn đó.

### 📸 Chụp màn hình, Chú thích & OCR ngoại tuyến
- **Phím tắt toàn cục tùy chỉnh:** chụp ẩn Notch (mặc định `PrintScreen`) và chụp kèm Notch (mặc định `Ctrl+Shift+S`).
- **Bộ công cụ chú thích đầy đủ:** khung chữ nhật, hình tròn/ellipse, mũi tên, đường thẳng, bút vẽ tự do, đánh số bước, bong bóng thoại, chèn văn bản tiếng Việt sắc nét (tích hợp font **BeVietnamPro**) và **làm mờ (pixelate)** vùng nhạy cảm.
- **Kính lúp pixel luôn hiển thị:** phóng đại điểm ảnh ngay cạnh con trỏ ở tất cả các công cụ để căn chọn chuẩn xác.
- **Thanh công cụ gọn gàng & di chuyển tự do:** có thể kéo thả thanh công cụ tới vị trí bất kỳ; hỗ trợ **Hoàn tác / Làm lại (Undo/Redo)**, sao chép ảnh, lưu PNG và gửi thẳng lên **Kệ tệp**.
- **OCR cục bộ tốc độ cao:** nhận dạng văn bản bằng mô hình ONNX chạy hoàn toàn trên máy (hỗ trợ Tiếng Việt, CJK, Hàn, Cyrillic, Thái...), xử lý đa luồng và nạp sẵn mô hình khi mở chụp. Cửa sổ kết quả OCR tự đặt **bên ngoài vùng chọn** và cho phép **chỉnh sửa, bôi đen, sao chép trực tiếp**.

### 📋 Bộ nhớ tạm, Ghi chú nhanh & Kéo-thả OLE
- **Lưu trữ cả văn bản lẫn hình ảnh:** tự động ghi nhận văn bản và ảnh/ảnh chụp màn hình (`CF_DIB` / `CF_DIBV5`) kèm **thumbnail bo góc nhỏ gọn** và kích thước `W×H`, nhấp để sao chép lại vào Clipboard.
- **Kéo-thả trực tiếp ra ngoài (OLE Drag-out):** nắm kéo thẳng đoạn văn bản, ghi chú nhanh hoặc ảnh từ Notch thả vào trình duyệt, trình soạn thảo hay ứng dụng khác — Notch tự thu gọn để không che đích thả.
- **Ghi chú nhanh & Bookmarks:** chuyển đổi nhanh giữa tab *Nhớ tạm* và *Ghi chú*, hỗ trợ ghim, sao chép nhanh hoặc nhấn trực tiếp để mở liên kết URL.
- **Tùy chọn lưu bền vững & bảo mật:** chỉ lưu lịch sử ra đĩa (`clipboard.json` và `clipboard_images/`) khi bật *Lưu lịch sử*; tự động bỏ qua nội dung riêng tư từ trình quản lý mật khẩu.

### 🗂️ Kệ tệp (Shelf) & LAN Drop bằng mã QR
- **Kệ tệp tạm tiện lợi:** kéo-thả tệp hoặc thư mục vào Notch để giữ tạm, chọn nhiều mục / **Chọn tất cả**, nhấn để mở nhanh hoặc kéo ngược ra ứng dụng khác. Gỡ khỏi kệ **không bao giờ xóa tệp gốc**.
- **LAN Drop tích hợp sẵn:** tạo máy chủ cục bộ qua Wi-Fi kèm **mã QR** ngay trong Kệ tệp (không cần cài app điện thoại, không cần tài khoản). Hỗ trợ gửi/nhận cả **thư mục** và nút **Tải tất cả** lần lượt từng tệp kèm dấu tích xanh trạng thái trên giao diện di động.

### ⏱️ Công cụ năng suất, Thiết bị & 5 Linh vật
- **Pomodoro:** quản lý chu kỳ tập trung / nghỉ ngắn / nghỉ dài với vòng tiến độ trực quan, nút **`−` / `+`** chỉnh nhanh thời gian (±1 phút), cấu hình mẫu, đặt tên từng pha và tự chuyển pha.
- **Uống nước:** ghi nhận nhanh lượng nước uống, nút **`−`** hoàn tác khi bấm nhầm, mục tiêu ngày, biểu đồ theo giờ và nhắc nhở định kỳ.
- **Công việc & Lịch biểu:** thêm việc nhanh một dòng; mở giao diện **Lịch** ở chế độ **Tháng** và **7 ngày tới** với kéo-thả đổi ngày, nhãn màu, lặp lại, ghi chú và thông báo *"Đến giờ"* kèm **Báo lại / Xong**.
- **Thiết bị không dây:** theo dõi pin tai nghe/chuột Bluetooth, tay cầm Xbox và thiết bị HID tương thích, kèm cảnh báo khi pin yếu.
- **HUD & Thông báo hệ thống:** bộ sạc, tai nghe, Internet, âm lượng, độ sáng, Caps Lock và ngôn ngữ bàn phím.
- **5 Linh vật tương tác:** chọn giữa **Bolitas**, **Neko**, **Pixel**, **Kitsune** và **Mochi** với nhiều hành động ngẫu nhiên (liếc mắt, ngó nghiêng, tò mò, vẫy chào, ngủ...), hỗ trợ vuốt ve, **xem trước trực tiếp** khi chọn trong Cài đặt và chế độ **Luôn hiển thị linh vật** (tự ẩn khi phát nhạc và chỉ ngủ khi không thao tác quá 3 phút).

---

## Thao tác nhanh & Phím tắt

| Thao tác | Kết quả |
| :--- | :--- |
| **Rê chuột / Nhấp vào Notch đóng** | Mở bảng điều khiển (tốc độ mở tùy chỉnh trong Cài đặt). |
| **Rê chuột cạnh dưới Notch mở** | Hiện thanh tab dock nổi kèm tooltip tên từng trang. |
| **Cuộn chuột (Scroll)** | Chuyển nhanh giữa các trang (hỗ trợ cả khi đang mở Lời bài hát). |
| **Nhấp đơn vào khoảng trống** | Đóng Notch (khi không ghim). |
| **Nhấp đúp vào khoảng trống** | Ghim Notch luôn mở; nhấp đúp lần nữa để bỏ ghim và đóng. |
| **Nút Ghim tròn cạnh thanh tab** | Bật/tắt chế độ ghim giữ Notch luôn mở. |
| **Nhấp chuột phải lên Notch** | Bật/tắt chế độ tối giản *hoặc* chuyển sang màn hình kế tiếp (tùy chọn). |
| **`PrintScreen`** *(mặc định)* | Chụp màn hình (ẩn Notch). |
| **`Ctrl+Shift+S`** *(mặc định)* | Chụp màn hình (kèm Notch). |

---

## Cửa sổ Cài đặt

Giao diện **Dark Mode** phân nhóm rõ ràng, áp dụng thay đổi tức thì và hỗ trợ xem trước trực tiếp:

- **Hệ thống:**
  - **Chung:** khởi động cùng Windows, ngôn ngữ (`Tiếng Việt` / `English` / `Español` / theo hệ thống), tốc độ mở, hiệu ứng nổi lên và hành động nhấp chuột phải.
  - **Màn hình:** chọn màn hình hiển thị trực quan và tỷ lệ kích thước Notch (`80%` – `160%`).
  - **Giao diện:** chọn **Hình dáng** (*Notch cổ điển* / *Viên thuốc nổi*) và **Kiểu dáng** (*Rusty Files*, *Cổ điển*, *Khói*, *Kính mờ*, *Kính lỏng*, *Sáng*); tinh chỉnh trực tiếp độ mờ, độ trong suốt, khúc xạ, tán sắc, ánh sáng viền và hiệu ứng đóng băng khi nghỉ; chế độ tối giản, định dạng ngày/giờ, ẩn khi chụp/chia sẻ màn hình và khi toàn màn hình.
- **Notch:**
  - **Trang:** bật/tắt, sắp xếp thứ tự 7 trang (luôn giữ tối thiểu 1 trang) và tùy chọn lưu lịch sử Bộ nhớ tạm.
  - **Thông báo và HUD:** bật/tắt thông báo bộ sạc, tai nghe, Internet và HUD âm lượng, độ sáng, Caps Lock, ngôn ngữ bàn phím.
  - **Thiết bị:** bật theo dõi pin không dây, ngưỡng cảnh báo pin yếu và ẩn/hiện từng thiết bị.
  - **Linh vật:** chọn loại linh vật (có xem trước trực tiếp), bật *Luôn hiển thị linh vật* và chỉnh thời gian chờ.
- **Tiện ích:**
  - **Nhạc & video:** lời bài hát trực tuyến, equalizer, ảnh thu nhỏ video khi đóng, **Hiển thị tên bài hát** / **Lời bài hát trực tiếp trên notch đóng** (loại trừ nhau), độ dày viền khi phát nhạc và **thanh kéo bù độ trễ lời bài hát (`-20` đến `+20`)**.
  - **Pomodoro:** cấu hình mẫu, thời lượng, tên pha, chu kỳ nghỉ dài, tự động chạy và âm báo.
  - **Uống nước:** mục tiêu ngày, dung tích mỗi lần uống, khung giờ và tần suất nhắc nhở.
  - **Công việc:** bật thông báo *"Đến giờ"* và chỉnh thời gian báo lại.
  - **Chụp màn hình:** phím tắt toàn cục, tự động thêm ảnh đã lưu vào Kệ tệp, ngôn ngữ OCR mặc định và quản lý gói mô hình OCR.
- **Giới thiệu:** tự động kiểm tra bản cập nhật mới từ GitHub (mỗi ngày 1 lần, kèm dấu chấm xanh báo trên nút Cài đặt), hiển thị tiến trình tải về, mở nhanh thư mục dữ liệu, nhật ký và giấy phép.

---

## Cài đặt & Cập nhật

### 1. Tải bản dựng sẵn (GitHub Releases)
1. Tải phiên bản mới nhất tại **[Releases](https://github.com/toolbykien/NotchNeik/releases)**:
   - `notchneik-<ver>-x64.zip` cho máy Windows 64-bit (Intel/AMD).
   - `notchneik-<ver>-arm64.zip` cho máy Windows ARM64.
2. Giải nén và chạy `NotchNeik-<ver>.exe`.
3. Những lần sau, bạn có thể kiểm tra và tải bản mới trực tiếp ngay trong mục **Cài đặt → Giới thiệu**.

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

Tệp thực thi sau khi build nằm tại: `target\release\notchneik.exe`.

**Mở cửa sổ Cài đặt bất cứ lúc nào bằng cách:**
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
│       ├── media/           # Trạng thái phát nhạc, timeline, parser LRC & LRCLIB
│       ├── productivity/    # Pomodoro, Nước, Công việc, Kệ tệp, Clipboard, Ghi chú
│       ├── system/          # Cài đặt, lưu trữ JSON, cập nhật & i18n (vi/en/es)
│       └── ui/              # Hình học, spring, kính, màu sắc, theme, linh vật & QR
├── app/                     # Ứng dụng Windows native (notchneik)
│   ├── res/                 # Biểu tượng (.svg, .ico), manifest & shader glass.hlsl
│   └── src/
│       ├── app/             # Vòng đời ứng dụng, thông điệp Win32, frame & lệnh
│       ├── capture_window/  # Cửa sổ overlay chụp màn hình, kính lúp & thanh công cụ
│       ├── gfx/             # Renderer Direct2D / DirectComposition & compositor kính
│       ├── pages/           # Các trang trên Notch & trình Lịch biểu
│       ├── platform/        # Win32: cửa sổ, kéo-thả OLE, khay hệ thống, đường dẫn
│       ├── services/        # SMTC, LRCLIB, OCR ONNX, LAN Drop, clipboard, updater
│       └── settings_window/ # Cửa sổ Cài đặt Dark Mode & các phân mục
├── assets/brand/            # Bộ nhận diện thương hiệu (wordmark, icon, preview)
└── tools/                   # Script đóng gói release / add-on
```

---

## Quyền riêng tư

- **Hoạt động cục bộ mặc định:** công việc, nhật ký uống nước, kệ tệp, ghi chú nhanh và cài đặt chỉ lưu trên máy của bạn (`%APPDATA%\NotchNeik`, bộ nhớ đệm và nhật ký tại `%LOCALAPPDATA%\NotchNeik`).
- **Kết nối mạng tùy chọn & minh bạch:**
  - **Lời bài hát:** khi bật *Lời bài hát* hoặc *Lời bài hát trực tiếp trên notch đóng*, gửi tên bài hát, nghệ sĩ, album và thời lượng tới [LRCLIB](https://lrclib.net).
  - **Cập nhật phiên bản:** kiểm tra bản phát hành mới từ GitHub Releases (1 lần/ngày hoặc khi bạn bấm kiểm tra thủ công).
  - **Gói ngôn ngữ OCR:** chỉ tải về khi bạn chủ động chọn tải gói mở rộng; quá trình nhận dạng chữ chạy hoàn toàn ngoại tuyến.
  - **LAN Drop:** chỉ mở máy chủ tạm thời trong mạng Wi-Fi nội bộ khi bạn bấm bật và tự dừng khi tắt.
- **Không yêu cầu quyền quản trị (Administrator)** và **không ghi lại nội dung bạn gõ**.
- **Bảo vệ mật khẩu:** các mục được trình quản lý mật khẩu đánh dấu riêng tư (`ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`, `CanIncludeInClipboardHistory = 0`) không bao giờ được lưu vào lịch sử bộ nhớ tạm.

---

## Giấy phép

Phát hành theo giấy phép [MIT License](LICENSE).
