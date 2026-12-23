# Đóng gói NotchNeik thành tiện ích bổ sung cho Rusty Files (D141, D150).
#
# Được workflow phát hành (.github/workflows/release.yml) dùng trên CI công
# khai, chạy một lần cho mỗi kiến trúc, và có thể chạy cục bộ để thử nghiệm
# (PowerShell, từ thư mục gốc của kho lưu trữ):
#     powershell -NoProfile -File tools/package_addon.ps1 -Repo <người-dùng>/<kho-lưu-trữ> [-Target aarch64-pc-windows-msvc] [-NoBuild]
#
# Xuất ra trong dist\:
#   - notchneik-<phiên-bản>-<x64|arm64>.zip: NotchNeik-<phiên-bản>.exe ở thư mục gốc và LICENSE.txt.
#   - notchneik-256.png: biểu tượng của mục (được tải lên release).
#   - addons-entry.json: mục nhập cho addons.json của gelenmedya/rustyfiles,
#     gồm một tệp cho mỗi file zip của phiên bản này có trong dist\ (URL của
#     release v<phiên-bản> từ -Repo, SHA-256 và kích thước).
#
# Phiên bản lấy từ Cargo.toml và phải là X.Y.Z không hậu tố: Rusty Files
# chỉ so sánh ba phần số đầu tiên (một "-beta.2" sẽ không được tính).

param(
    [Parameter(Mandatory = $true)][string]$Repo,
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')][string]$Target = 'x86_64-pc-windows-msvc',
    # Dùng file exe đã biên dịch sẵn (CI biên dịch ở bước riêng).
    [switch]$NoBuild,
    # Chỉ tạo biểu tượng và mục nhập từ các file zip đã có sẵn trong dist\
    # (bước cuối của CI, không đóng gói lại gì).
    [switch]$EntryOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Phiên bản trong Cargo.toml ($version) phải có dạng X.Y.Z: Rusty Files không phân biệt hậu tố"
}
if ($Repo -notmatch '^[\w.-]+/[\w.-]+$') { throw "-Repo phải có dạng <người-dùng>/<kho-lưu-trữ> ($Repo)" }
$arch = if ($Target -like 'aarch64*') { 'arm64' } else { 'x64' }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
if (-not $EntryOnly) {
if (-not $NoBuild) {
    # Một tiến trình notchneik.exe đang chạy sẽ khóa bước liên kết ("Access denied").
    Get-Process notchneik -ErrorAction SilentlyContinue | Stop-Process -Force
    cargo build -p notchneik --release --locked --target $Target
    if ($LASTEXITCODE -ne 0) { throw 'cargo build thất bại' }
}
$exe = Join-Path $root "target\$Target\release\notchneik.exe"
if (-not (Test-Path $exe)) { throw "Không tìm thấy $exe" }

$stage = Join-Path $dist "stage-$version-$arch"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $exe (Join-Path $stage "NotchNeik-$version.exe")
Copy-Item 'LICENSE' (Join-Path $stage 'LICENSE.txt')

$zipName = "notchneik-$version-$arch.zip"
$zip = Join-Path $dist $zipName
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage
}

# Biểu tượng cho danh sách: ảnh lớn nhất trong notchneik.ico. Ảnh 256 px nằm
# bên trong dưới dạng PNG và System.Drawing không chuyển được: sao chép nguyên byte.
$icoBytes = [System.IO.File]::ReadAllBytes((Join-Path $root 'app\res\notchneik.ico'))
$count = [BitConverter]::ToUInt16($icoBytes, 4)
$best = -1; $bestW = -1
for ($i = 0; $i -lt $count; $i++) {
    $w = $icoBytes[6 + 16 * $i]; if ($w -eq 0) { $w = 256 }
    if ($w -gt $bestW) { $bestW = $w; $best = $i }
}
$len = [BitConverter]::ToUInt32($icoBytes, 6 + 16 * $best + 8)
$off = [BitConverter]::ToUInt32($icoBytes, 6 + 16 * $best + 12)
$png = New-Object byte[] $len
[Array]::Copy($icoBytes, $off, $png, 0, $len)
$isPng = $png[0] -eq 0x89 -and $png[1] -eq 0x50 -and $png[2] -eq 0x4E -and $png[3] -eq 0x47
if ($isPng) {
    [System.IO.File]::WriteAllBytes((Join-Path $dist 'notchneik-256.png'), $png)
} else {
    Add-Type -AssemblyName System.Drawing
    $ico = New-Object System.Drawing.Icon((Join-Path $root 'app\res\notchneik.ico'), $bestW, $bestW)
    $bmp = $ico.ToBitmap()
    $bmp.Save((Join-Path $dist 'notchneik-256.png'), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose(); $ico.Dispose()
}

# Một mục tệp cho mỗi file zip của phiên bản này trong dist\ (CI gộp cả hai tại đây).
$files = [ordered]@{}
foreach ($a in 'x64', 'arm64') {
    $z = Join-Path $dist "notchneik-$version-$a.zip"
    if (Test-Path $z) {
        $files[$a] = [ordered]@{
            url    = "https://github.com/$Repo/releases/download/v$version/notchneik-$version-$a.zip"
            sha256 = (Get-FileHash $z -Algorithm SHA256).Hash.ToLower()
            size   = (Get-Item $z).Length
        }
    }
}

$entry = [ordered]@{
    id           = 'notchneik'
    name         = 'NotchNeik'
    version      = $version
    license      = 'MIT'
    by           = 'community'
    author       = ($Repo -split '/')[0]
    source       = "https://github.com/$Repo"
    files        = $files
    # Tham số Rusty Files truyền vào trước khi xóa nếu hỗ trợ trường này
    # (D151): xóa giá trị trong khóa Run trỏ tới thư mục của nó.
    uninstall    = '--uninstall'
    icon         = "https://github.com/$Repo/releases/download/v$version/notchneik-256.png"
    summary      = 'A living notch at the top of the screen: music and video with lyrics, clipboard history, Pomodoro, to-dos, a shelf for files and system HUDs'
    description  = 'A notch at the top edge of the screen that opens when you hover it. Music shows the cover, controls, volume and synced lyrics, looked up on LRCLIB only when you open them. A video, also one in the browser, shows its thumbnail, 10 seconds back and forward and a button that brings its window to the front. The clipboard history keeps the text you copy, with pins; copies that password managers mark as private are never recorded, and it stays in memory unless you choose to keep it. There is a Pomodoro timer, a water reminder, to-dos with a month planner, a shelf where you drop files to carry them, the battery of your wireless devices, and HUDs for volume, brightness, Caps Lock and keyboard language. It hides while a program is full screen. Frost and Liquid glass styles, or one that follows rustyfiles'' own backdrop and accent. It draws nothing while nothing moves: 0 % CPU at rest. Nothing else leaves the PC. In English, Spanish and Vietnamese, with the language and light or dark look of rustyfiles (or of Windows); both can be changed in its Settings.'
    usage        = 'Install it, then Open it. The first time it asks, on the notch, whether to start with Windows; nothing is set until you answer. Hover the top edge of the screen; the wheel or the dots change pages. Open again (or run notchneik.exe --settings) for Settings; notchneik.exe --quit closes it. Pressing Open after an update replaces the running version. It never updates itself: rustyfiles does. Settings and data are in %APPDATA%\NotchNeik.'
}
$json = $entry | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText((Join-Path $dist 'addons-entry.json'), $json, (New-Object System.Text.UTF8Encoding($false)))

foreach ($a in $files.Keys) {
    Write-Output "notchneik-$version-$a.zip  SHA-256 $($files[$a].sha256)  $($files[$a].size) bytes"
}
Write-Output (Join-Path $dist 'addons-entry.json')
