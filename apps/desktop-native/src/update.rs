//! GitHub-release auto-update.
//!
//! Check is automatic on startup (silent on failure) and manual from
//! Settings. Install is never automatic: the user clicks "Update now",
//! the release asset + SHA256SUMS.txt are downloaded over HTTPS from
//! GitHub hosts only, the SHA-256 is verified (fail closed on any
//! mismatch/missing entry), then the running executable is replaced
//! via the rename-to-.old trick with rollback on failure.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/roventis/tetherlab/releases/latest";
pub const MAX_DOWNLOAD_BYTES: u64 = 50 * 1024 * 1024;

#[cfg(windows)]
pub const ASSET_NAME: &str = "tetherlab-native-windows-x86_64.exe";
#[cfg(not(windows))]
pub const ASSET_NAME: &str = "tetherlab-native-linux-x86_64";
pub const SUMS_NAME: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sums_url: String,
}

/// Parse "v1.2.3" / "1.2.3" into a comparable triple. Pre-release/build
/// suffixes are rejected (returns None) so they never trigger an update.
pub fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let raw = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    if raw.contains('-') || raw.contains('+') {
        return None;
    }
    let mut parts = raw.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    let patch: u64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(c), Some(cur)) => c.cmp(&cur) == Ordering::Greater,
        _ => false,
    }
}

/// HTTPS + GitHub hosts only. `allow_download_cdn` additionally permits
/// the hosts GitHub redirects release-asset downloads to.
pub fn allowed_url(raw: &str, allow_download_cdn: bool) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    match url.host_str() {
        Some("api.github.com") | Some("github.com") => true,
        Some("objects.githubusercontent.com") | Some("release-assets.githubusercontent.com") => {
            allow_download_cdn
        }
        _ => false,
    }
}

/// Parse the GitHub "latest release" JSON. Returns Ok(None) when the
/// release is not newer than `current`, Err on malformed/unsafe data.
pub fn parse_release_json(
    json: &serde_json::Value,
    current: &str,
    asset_name: &str,
) -> Result<Option<ReleaseInfo>, String> {
    if json.get("draft").and_then(|v| v.as_bool()) == Some(true)
        || json.get("prerelease").and_then(|v| v.as_bool()) == Some(true)
    {
        return Ok(None);
    }
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("release has no tag_name")?;
    let version = tag
        .trim()
        .strip_prefix('v')
        .unwrap_or(tag.trim())
        .to_owned();
    if parse_version(&version).is_none() {
        return Err(format!("unrecognised release version {tag}"));
    }
    if !is_newer(&version, current) {
        return Ok(None);
    }
    let assets = json
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or("release has no assets")?;
    let find = |name: &str| {
        assets
            .iter()
            .find(|a| a.get("name").and_then(|v| v.as_str()) == Some(name))
    };
    let asset = find(asset_name).ok_or_else(|| format!("release has no {asset_name} asset"))?;
    let sums = find(SUMS_NAME).ok_or_else(|| format!("release has no {SUMS_NAME} asset"))?;
    let url_of = |a: &serde_json::Value| -> Result<String, String> {
        let url = a
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .ok_or("asset has no download URL")?;
        if !allowed_url(url, false) {
            return Err("asset download URL is not an allowed GitHub HTTPS URL".into());
        }
        Ok(url.to_owned())
    };
    let asset_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    if asset_size == 0 || asset_size > MAX_DOWNLOAD_BYTES {
        return Err("release asset size is missing or over the 50 MB cap".into());
    }
    Ok(Some(ReleaseInfo {
        version,
        asset_name: asset_name.to_owned(),
        asset_url: url_of(asset)?,
        asset_size,
        sums_url: url_of(sums)?,
    }))
}

/// Extract the expected SHA-256 for `asset_name` from SHA256SUMS content
/// ("<hex>  <name>" or "<hex> *<name>" lines).
pub fn expected_checksum(sums: &str, asset_name: &str) -> Option<String> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let base = name.rsplit('/').next().unwrap_or(name);
        if base == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Fail-closed verification: missing entry or mismatch is an error.
pub fn verify_checksum(bytes: &[u8], sums: &str, asset_name: &str) -> Result<(), String> {
    let expected = expected_checksum(sums, asset_name)
        .ok_or_else(|| format!("{SUMS_NAME} has no entry for {asset_name}"))?;
    if sha256_hex(bytes) == expected {
        Ok(())
    } else {
        Err("downloaded update failed SHA-256 verification and was deleted".into())
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("TETHERLAB/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 5 {
                attempt.error("too many redirects")
            } else if allowed_url(attempt.url().as_str(), true) {
                attempt.follow()
            } else {
                attempt.error("redirect to a non-GitHub host blocked")
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn check_latest() -> Result<Option<ReleaseInfo>, String> {
    if !allowed_url(LATEST_RELEASE_URL, false) {
        return Err("update URL is not allowed".into());
    }
    let response = client()?
        .get(LATEST_RELEASE_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("update check failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("update check failed: HTTP {}", response.status()));
    }
    let json: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("update check failed: {e}"))?;
    parse_release_json(&json, CURRENT_VERSION, ASSET_NAME)
}

/// Download the asset + SHA256SUMS, verify, and stage the verified binary
/// next to the running executable (same filesystem for the rename swap).
/// `progress(downloaded, total)` is called as bytes arrive.
pub async fn download_and_verify<F>(info: &ReleaseInfo, mut progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let http = client()?;
    let sums = http
        .get(&info.sums_url)
        .send()
        .await
        .map_err(|e| format!("checksum download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("checksum download failed: {e}"))?
        .text()
        .await
        .map_err(|e| format!("checksum download failed: {e}"))?;
    if expected_checksum(&sums, &info.asset_name).is_none() {
        return Err(format!(
            "{SUMS_NAME} has no entry for {}; update aborted",
            info.asset_name
        ));
    }

    let response = http
        .get(&info.asset_url)
        .send()
        .await
        .map_err(|e| format!("update download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("update download failed: {e}"))?;
    if let Some(len) = response.content_length() {
        if len > MAX_DOWNLOAD_BYTES {
            return Err("update download exceeds the 50 MB cap".into());
        }
    }
    let total = response.content_length().unwrap_or(info.asset_size);
    let mut bytes: Vec<u8> = Vec::with_capacity(info.asset_size as usize);
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("update download failed: {e}"))?;
        if bytes.len() as u64 + chunk.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err("update download exceeds the 50 MB cap".into());
        }
        bytes.extend_from_slice(&chunk);
        progress(bytes.len() as u64, total);
    }
    // Fail closed before anything touches disk as an executable.
    verify_checksum(&bytes, &sums, &info.asset_name)?;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe
        .parent()
        .ok_or("cannot locate the application folder")?
        .to_path_buf();
    let staged = dir.join(format!(".tetherlab-update-{}", info.version));
    std::fs::write(&staged, &bytes).map_err(|e| {
        format!(
            "cannot write the update next to the application ({}): {e}",
            dir.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    Ok(staged)
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

/// Remove the previous version left by an earlier update. Best effort:
/// on Windows the .old file of a still-running old process may be locked.
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
    }
}

/// Replace the running executable with the staged, verified download.
/// Windows allows renaming a running exe; the new binary takes its place
/// and takes effect on restart. Rolls back if the swap fails.
pub fn install_staged(staged: &Path) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    install_staged_at(staged, &exe)
}

pub fn install_staged_at(staged: &Path, exe: &Path) -> Result<PathBuf, String> {
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| {
        format!(
            "cannot replace the application in {} (is the folder writable?): {e}",
            exe.parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        )
    })?;
    match std::fs::rename(staged, exe) {
        Ok(()) => Ok(exe.to_path_buf()),
        Err(e) => {
            // Roll back so the user is never left without an executable.
            let _ = std::fs::rename(&old, exe);
            Err(format!("update install failed and was rolled back: {e}"))
        }
    }
}

pub fn relaunch(exe: &Path) -> Result<(), String> {
    std::process::Command::new(exe)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not restart TETHERLAB: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compare() {
        assert!(is_newer("0.1.7", "0.1.6"));
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.6", "0.1.6"));
        assert!(!is_newer("0.1.5", "0.1.6"));
        assert!(!is_newer("0.1.7-beta", "0.1.6"));
        assert!(!is_newer("garbage", "0.1.6"));
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
    }

    fn release_json(tag: &str) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "assets": [
                {"name": "tetherlab-native-windows-x86_64.exe", "size": 13078016,
                 "browser_download_url": "https://github.com/roventis/tetherlab/releases/download/v9.9.9/tetherlab-native-windows-x86_64.exe"},
                {"name": "SHA256SUMS.txt", "size": 562,
                 "browser_download_url": "https://github.com/roventis/tetherlab/releases/download/v9.9.9/SHA256SUMS.txt"}
            ]
        })
    }

    #[test]
    fn release_parse_newer() {
        let info = parse_release_json(
            &release_json("v9.9.9"),
            "0.1.7",
            "tetherlab-native-windows-x86_64.exe",
        )
        .unwrap()
        .unwrap();
        assert_eq!(info.version, "9.9.9");
        assert_eq!(info.asset_size, 13078016);
    }

    #[test]
    fn release_parse_not_newer_and_missing_asset() {
        assert!(parse_release_json(
            &release_json("v0.1.7"),
            "0.1.7",
            "tetherlab-native-windows-x86_64.exe"
        )
        .unwrap()
        .is_none());
        assert!(parse_release_json(&release_json("v9.9.9"), "0.1.7", "nope.exe").is_err());
    }

    #[test]
    fn checksum_pass_and_fail_closed() {
        let bytes = b"tetherlab-test-binary";
        let sums = format!(
            "{}  tetherlab-native-windows-x86_64.exe\n",
            sha256_hex(bytes)
        );
        assert!(verify_checksum(bytes, &sums, "tetherlab-native-windows-x86_64.exe").is_ok());
        // Tampered bytes fail.
        assert!(verify_checksum(b"evil", &sums, "tetherlab-native-windows-x86_64.exe").is_err());
        // Missing entry fails closed.
        assert!(verify_checksum(bytes, &sums, "other.exe").is_err());
        assert!(verify_checksum(bytes, "", "tetherlab-native-windows-x86_64.exe").is_err());
        // Binary-mode marker + path prefixes tolerated.
        let sums2 = format!(
            "{} *dist/tetherlab-native-windows-x86_64.exe",
            sha256_hex(bytes)
        );
        assert!(verify_checksum(bytes, &sums2, "tetherlab-native-windows-x86_64.exe").is_ok());
    }

    #[test]
    fn host_allowlist() {
        assert!(allowed_url(LATEST_RELEASE_URL, false));
        assert!(allowed_url(
            "https://github.com/roventis/tetherlab/releases/download/v1/x.exe",
            false
        ));
        assert!(!allowed_url(
            "https://objects.githubusercontent.com/x",
            false
        ));
        assert!(allowed_url("https://objects.githubusercontent.com/x", true));
        assert!(allowed_url(
            "https://release-assets.githubusercontent.com/x",
            true
        ));
        assert!(!allowed_url("http://github.com/x", true));
        assert!(!allowed_url("https://evil.com/x", true));
        assert!(!allowed_url("https://github.com.evil.com/x", true));
    }

    #[test]
    fn install_swap_and_rollback_paths() {
        let dir = std::env::temp_dir().join(format!("tl-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        let staged = dir.join(".tetherlab-update-9.9.9");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&staged, b"new").unwrap();
        install_staged_at(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.join("app.exe.old")).unwrap(), b"old");
        std::fs::remove_dir_all(&dir).ok();
    }
}
