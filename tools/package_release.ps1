param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')][string]$Target = 'x86_64-pc-windows-msvc',
    # Dùng file exe đã biên dịch sẵn (CI biên dịch ở bước riêng).
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Phiên bản trong Cargo.toml ($version) phải có dạng X.Y.Z"
}
$arch = if ($Target -like 'aarch64*') { 'arm64' } else { 'x64' }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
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

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
$size = (Get-Item $zip).Length
Write-Output "$zipName  SHA-256 $hash  $size bytes"
