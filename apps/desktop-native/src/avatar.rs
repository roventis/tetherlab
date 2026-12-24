//! Google profile-photo fetch + disk cache (v0.1.41).
//! Only https Googleusercontent URLs the server stored from the
//! verified Google identity are fetched; bytes are magic-checked and
//! size-capped, cached by URL hash, and decoded by Slint from disk.
//! Any failure returns None and the UI keeps the initials fallback.
//! Never blocks the UI thread (callers spawn this).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

const MAX_AVATAR_BYTES: usize = 1_048_576;

/// Accept only https URLs on Google's avatar CDN.
pub fn valid_avatar_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    host == "googleusercontent.com" || host.ends_with(".googleusercontent.com")
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

fn cache_path(cache_dir: &std::path::Path, url: &str, ext: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    cache_dir.join(format!("avatar-{:016x}.{ext}", hasher.finish()))
}

/// Return a cached avatar file path, downloading once if needed.
/// A larger Google size is requested (s256) so the header/overview
/// circles stay sharp; the stored URL itself is never modified.
pub async fn fetch_avatar_cached(url: &str, cache_dir: PathBuf) -> Option<PathBuf> {
    if !valid_avatar_url(url) {
        return None;
    }
    for ext in ["jpg", "png", "webp"] {
        let path = cache_path(&cache_dir, url, ext);
        if path.is_file() {
            return Some(path);
        }
    }
    let sized = if url.contains("=s") {
        url.to_owned()
    } else {
        format!("{url}=s256-c")
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let response = client.get(&sized).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_AVATAR_BYTES {
        return None;
    }
    let ext = image_extension(&bytes)?;
    std::fs::create_dir_all(&cache_dir).ok()?;
    let path = cache_path(&cache_dir, url, ext);
    // Write-then-rename so a killed download never leaves a torn file
    // that the cache check above would trust forever.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes).ok()?;
    std::fs::rename(&tmp, &path).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::{image_extension, valid_avatar_url};

    #[test]
    fn only_google_https_avatars() {
        assert!(valid_avatar_url("https://lh3.googleusercontent.com/a/ACg8oc=s96-c"));
        assert!(!valid_avatar_url("http://lh3.googleusercontent.com/a/x"));
        assert!(!valid_avatar_url("https://evilgoogleusercontent.com/a/x"));
        assert!(!valid_avatar_url("https://googleusercontent.com.evil.example/a/x"));
        assert!(!valid_avatar_url(""));
    }

    #[test]
    fn magic_bytes_checked() {
        assert_eq!(image_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_extension(&[0x89, b'P', b'N', b'G', 0x0D]), Some("png"));
        assert_eq!(image_extension(b"<html>nope</html>"), None);
        assert_eq!(image_extension(&[]), None);
    }
}
