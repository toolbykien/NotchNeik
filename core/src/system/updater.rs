//! Logic kiểm tra và phân tích bản phát hành mới từ GitHub Releases.

use serde_json::Value;

pub const GITHUB_REPO: &str = "toolbykien/NotchNeik";
pub const LATEST_RELEASE_API: &str = "https://api.github.com/repos/toolbykien/NotchNeik/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/toolbykien/NotchNeik/releases/latest";

/// Thông tin một bản phát hành trên GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub html_url: String,
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
}

/// Trạng thái hiện tại của trình cập nhật.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        version: String,
    },
    ReadyToInstall {
        version: String,
    },
    Error(String),
}

/// Phân tích chuỗi phiên bản `vX.Y.Z` hoặc `X.Y.Z` thành `(major, minor, patch)`.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch_raw = parts.next()?;
    let patch_digits: String = patch_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = patch_digits.parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Trả về `true` nếu `latest` mới hơn `current`.
pub fn is_newer(current: &str, latest: &str) -> bool {
    matches!((parse_version(current), parse_version(latest)), (Some(c), Some(l)) if l > c)
}

/// Phân tích phản hồi JSON từ GitHub Releases API và chọn tệp `.zip` phù hợp với kiến trúc `arch` (`x64` / `arm64`).
pub fn parse_release_json(body: &str, arch: &str) -> Result<ReleaseInfo, String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("invalid JSON: {e}"))?;
    let tag = root
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing tag_name".to_string())?
        .to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if parse_version(&version).is_none() {
        return Err(format!("invalid version: {tag}"));
    }
    let html_url = root
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(RELEASES_URL)
        .to_string();

    let suffix = format!("-{arch}.zip").to_ascii_lowercase();
    let mut asset_url = None;
    let mut asset_name = None;
    if let Some(assets) = root.get("assets").and_then(Value::as_array) {
        for asset in assets {
            let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
            let url = asset.get("browser_download_url").and_then(Value::as_str).unwrap_or("");
            if name.to_ascii_lowercase().ends_with(&suffix) && !url.is_empty() {
                asset_name = Some(name.to_string());
                asset_url = Some(url.to_string());
                break;
            }
        }
    }

    Ok(ReleaseInfo {
        version,
        tag,
        html_url,
        asset_url,
        asset_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_v_prefix_and_ordering() {
        assert_eq!(parse_version("1.2.1"), Some((1, 2, 1)));
        assert_eq!(parse_version("v1.3.0"), Some((1, 3, 0)));
        assert_eq!(parse_version("V2.0.1-beta.1"), Some((2, 0, 1)));
        assert_eq!(parse_version("invalid"), None);
        assert!(is_newer("1.2.1", "v1.2.2"));
        assert!(is_newer("1.2.1", "1.3.0"));
        assert!(is_newer("1.2.1", "2.0.0"));
        assert!(!is_newer("1.2.1", "v1.2.1"));
        assert!(!is_newer("1.2.1", "1.2.0"));
    }

    #[test]
    fn parse_release_json_picks_matching_arch_asset() {
        let json = r#"{
            "tag_name": "v1.3.0",
            "html_url": "https://github.com/toolbykien/NotchNeik/releases/tag/v1.3.0",
            "assets": [
                {
                    "name": "notchneik-1.3.0-arm64.zip",
                    "browser_download_url": "https://example.com/arm64.zip"
                },
                {
                    "name": "notchneik-1.3.0-x64.zip",
                    "browser_download_url": "https://example.com/x64.zip"
                }
            ]
        }"#;
        let x64 = parse_release_json(json, "x64").unwrap();
        assert_eq!(x64.version, "1.3.0");
        assert_eq!(x64.tag, "v1.3.0");
        assert_eq!(x64.asset_url.as_deref(), Some("https://example.com/x64.zip"));
        assert_eq!(x64.asset_name.as_deref(), Some("notchneik-1.3.0-x64.zip"));

        let arm = parse_release_json(json, "arm64").unwrap();
        assert_eq!(arm.asset_url.as_deref(), Some("https://example.com/arm64.zip"));
    }

    #[test]
    fn parse_release_json_rejects_invalid_json() {
        assert!(parse_release_json("not json", "x64").is_err());
        assert!(parse_release_json(r#"{"tag_name":""}"#, "x64").is_err());
        assert!(parse_release_json(r#"{"tag_name":"latest"}"#, "x64").is_err());
    }
}
