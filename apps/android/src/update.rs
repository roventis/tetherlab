//! Android in-app auto-update (v0.1.33).
//!
//! Same contract as the desktop updater: check GitHub latest release
//! (roventis/tetherlab), compare versions, download the APK asset +
//! SHA256SUMS.txt over HTTPS from GitHub hosts only, verify SHA-256
//! fail-closed, then hand the verified APK to the Android package
//! installer. Android requires the user to tap Install for sideloaded
//! updates — silent install is not possible and is never claimed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use tetherlab_desktop_native::update::{
    allowed_url, expected_checksum, is_newer, parse_release_json, parse_version, verify_checksum,
    ReleaseInfo, LATEST_RELEASE_URL, MAX_DOWNLOAD_BYTES, SUMS_NAME,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct AndroidUpdate {
    pub info: ReleaseInfo,
    pub notes: String,
}

pub fn apk_asset_name(version: &str) -> String {
    format!("TETHERLAB-Android-v{version}.apk")
}

/// Short plain-text summary of release notes for the update dialog:
/// first non-empty lines, markdown markers stripped, capped.
pub fn notes_summary(body: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for raw in body.lines() {
        let line = raw
            .trim()
            .trim_start_matches('#')
            .trim()
            .trim_start_matches(['-', '*', '>'])
            .trim()
            .replace("**", "")
            .replace('`', "");
        if line.is_empty() {
            continue;
        }
        lines.push(line);
        if lines.len() >= 4 {
            break;
        }
    }
    let mut text = lines.join("\n");
    if text.chars().count() > 320 {
        text = text.chars().take(317).collect::<String>() + "…";
    }
    if text.is_empty() {
        text = "Bug fixes and improvements.".to_owned();
    }
    text
}

/// Parse latest-release JSON for the Android APK asset. Ok(None) when
/// not newer than `current`; Err on malformed/unsafe data (fail closed).
pub fn parse_android_release(
    json: &serde_json::Value,
    current: &str,
) -> Result<Option<AndroidUpdate>, String> {
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("release has no tag_name")?;
    let version = tag.trim().strip_prefix('v').unwrap_or(tag.trim());
    if parse_version(version).is_none() {
        return Err(format!("unrecognised release version {tag}"));
    }
    if !is_newer(version, current) {
        // Still validate draft/prerelease handling via shared parser path
        // is unnecessary: not newer means no update either way.
        return Ok(None);
    }
    let asset_name = apk_asset_name(version);
    let info = parse_release_json(json, current, &asset_name)?
        .ok_or("release is not an installable update")?;
    let notes = notes_summary(json.get("body").and_then(|v| v.as_str()).unwrap_or(""));
    Ok(Some(AndroidUpdate { info, notes }))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("TETHERLAB-Android/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(180))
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

pub async fn check_latest() -> Result<Option<AndroidUpdate>, String> {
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
    parse_android_release(&json, CURRENT_VERSION)
}

/// Download APK + SHA256SUMS, verify fail-closed, write the verified APK
/// into `<data_dir>/updates/`. Nothing is written as an installable APK
/// before the checksum passes. `progress(downloaded, total)` per chunk.
pub async fn download_and_verify<F>(
    update: &AndroidUpdate,
    data_dir: &Path,
    mut progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let info = &update.info;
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
    // Fail closed before the APK touches disk as installable.
    verify_checksum(&bytes, &sums, &info.asset_name)?;
    let dir = data_dir.join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create update folder: {e}"))?;
    let dest = dir.join(&info.asset_name);
    let part = dir.join(format!("{}.part", info.asset_name));
    std::fs::write(&part, &bytes).map_err(|e| format!("cannot write update: {e}"))?;
    std::fs::rename(&part, &dest).map_err(|e| format!("cannot finish update file: {e}"))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetherlab_desktop_native::update::sha256_hex;

    fn release_json(tag: &str) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "body": "## v9.9.9\n- **Faster** login\n- Dark theme polish\n",
            "assets": [
                {"name": "tetherlab-native-windows-x86_64.exe", "size": 13078016,
                 "browser_download_url": "https://github.com/roventis/tetherlab/releases/download/v9.9.9/tetherlab-native-windows-x86_64.exe"},
                {"name": "TETHERLAB-Android-v9.9.9.apk", "size": 17300000,
                 "browser_download_url": "https://github.com/roventis/tetherlab/releases/download/v9.9.9/TETHERLAB-Android-v9.9.9.apk"},
                {"name": "SHA256SUMS.txt", "size": 562,
                 "browser_download_url": "https://github.com/roventis/tetherlab/releases/download/v9.9.9/SHA256SUMS.txt"}
            ]
        })
    }

    #[test]
    fn android_release_parse_newer() {
        let update = parse_android_release(&release_json("v9.9.9"), "0.1.33")
            .unwrap()
            .unwrap();
        assert_eq!(update.info.version, "9.9.9");
        assert_eq!(update.info.asset_name, "TETHERLAB-Android-v9.9.9.apk");
        assert!(update.notes.contains("Faster login"));
        assert!(!update.notes.contains("**"));
    }

    #[test]
    fn android_release_not_newer_missing_apk_and_bad_tag() {
        assert!(parse_android_release(&release_json("v0.1.33"), "0.1.33").unwrap().is_none());
        assert!(parse_android_release(&release_json("v0.1.32"), "0.1.33").unwrap().is_none());
        let mut no_apk = release_json("v9.9.9");
        no_apk["assets"].as_array_mut().unwrap().retain(|a| {
            !a["name"].as_str().unwrap().ends_with(".apk")
        });
        assert!(parse_android_release(&no_apk, "0.1.33").is_err());
        assert!(parse_android_release(&release_json("v9.9.9-beta"), "0.1.33").is_err());
    }

    #[test]
    fn checksum_fail_closed_for_apk() {
        let bytes = b"fake-apk-bytes";
        let sums = format!("{}  TETHERLAB-Android-v9.9.9.apk\n", sha256_hex(bytes));
        assert!(verify_checksum(bytes, &sums, "TETHERLAB-Android-v9.9.9.apk").is_ok());
        assert!(verify_checksum(b"tampered", &sums, "TETHERLAB-Android-v9.9.9.apk").is_err());
        assert!(verify_checksum(bytes, "", "TETHERLAB-Android-v9.9.9.apk").is_err());
    }

    #[test]
    fn notes_summary_caps_and_defaults() {
        assert_eq!(notes_summary(""), "Bug fixes and improvements.");
        let long = "x".repeat(500);
        assert!(notes_summary(&long).chars().count() <= 320);
    }
}
