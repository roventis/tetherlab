//! Private payment-screenshot storage for credit-purchase requests.
//! Mirrors php-api/lib/uploads.php: random filenames, private directory
//! (beside the database, or `TETHERLAB_UPLOAD_DIR`), served only by the
//! admin-authenticated endpoint. The DB stores basename + mime only.

use std::path::{Path, PathBuf};

pub const SCREENSHOT_MAX_BYTES: usize = 5 * 1024 * 1024;

pub fn screenshot_ext(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

fn dims_ok(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= 20_000
        && height <= 20_000
        && (width as u64) * (height as u64) <= 50_000_000
}

/// Validate screenshot bytes by content (never client mime/filename);
/// returns the detected mime type.
pub fn validate_screenshot(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("screenshot is empty".into());
    }
    if bytes.len() > SCREENSHOT_MAX_BYTES {
        return Err("screenshot must be at most 5 MB".into());
    }
    // PNG: signature + IHDR + IEND trailer.
    if bytes.len() >= 33
        && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
        && &bytes[12..16] == b"IHDR"
    {
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        if !dims_ok(width, height) {
            return Err("screenshot dimensions are not supported".into());
        }
        if !bytes[bytes.len().saturating_sub(12)..]
            .windows(4)
            .any(|w| w == b"IEND")
        {
            return Err("screenshot must be a PNG, JPEG or WebP image".into());
        }
        return Ok("image/png");
    }
    // JPEG: SOI + marker, EOI trailer, SOF dimensions when present.
    if bytes.len() >= 4 && bytes[..3] == [0xff, 0xd8, 0xff] {
        if bytes[bytes.len() - 2..] != [0xff, 0xd9] {
            return Err("screenshot must be a PNG, JPEG or WebP image".into());
        }
        if let Some((width, height)) = jpeg_dimensions(bytes) {
            if !dims_ok(width, height) {
                return Err("screenshot dimensions are not supported".into());
            }
        }
        return Ok("image/jpeg");
    }
    // WebP: RIFF container with a VP8/VP8L/VP8X chunk.
    if bytes.len() >= 21
        && &bytes[0..4] == b"RIFF"
        && &bytes[8..12] == b"WEBP"
        && (&bytes[12..16] == b"VP8 " || &bytes[12..16] == b"VP8L" || &bytes[12..16] == b"VP8X")
    {
        let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if riff_size + 8 > bytes.len() + 1 {
            return Err("screenshot must be a PNG, JPEG or WebP image".into());
        }
        return Ok("image/webp");
    }
    Err("screenshot must be a PNG, JPEG or WebP image".into())
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xd9 || marker == 0xda {
            return None; // EOI / SOS before any SOF
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            return None;
        }
        // SOF0/SOF1/SOF2 carry precision(1) + height(2) + width(2).
        if matches!(marker, 0xc0 | 0xc1 | 0xc2) && len >= 7 {
            let height = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let width = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((width, height));
        }
        i += 2 + len;
    }
    None
}

/// Private upload directory: `TETHERLAB_UPLOAD_DIR` when set, else
/// `private_uploads` beside the database file.
pub fn upload_dir(db_path: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("TETHERLAB_UPLOAD_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    db_path
        .parent()
        .map(|p| p.join("private_uploads"))
        .unwrap_or_else(|| PathBuf::from("private_uploads"))
}

fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Store validated screenshot bytes; returns the random basename for the DB.
pub fn store_screenshot(dir: &Path, bytes: &[u8], mime: &str) -> Result<String, String> {
    let ext = screenshot_ext(mime)
        .ok_or_else(|| "screenshot must be a PNG, JPEG or WebP image".to_string())?;
    ensure_dir(dir).map_err(|e| e.to_string())?;
    let name = format!("{}.{}", uuid::Uuid::new_v4().simple(), ext);
    let path = dir.join(&name);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(name)
}

/// Resolve a stored basename to a path. Traversal-safe: only the exact
/// random-name shape this module writes is accepted.
pub fn screenshot_path(dir: &Path, file: Option<&str>) -> Option<PathBuf> {
    let file = file?;
    let (stem, ext) = file.rsplit_once('.')?;
    if stem.len() != 32
        || !stem
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || !matches!(ext, "png" | "jpg" | "webp")
    {
        return None;
    }
    let path = dir.join(file);
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

pub fn delete_screenshot(dir: &Path, file: Option<&str>) {
    if let Some(path) = screenshot_path(dir, file) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn png_bytes() -> Vec<u8> {
        // Minimal structurally-valid PNG header (1x1) + IEND trailer.
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&[8, 2, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 0, 0]); // CRC (not checked)
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(b"IEND");
        b.extend_from_slice(&[0xae, 0x42, 0x60, 0x82]);
        b
    }

    #[test]
    fn validate_screenshot_accepts_png_jpeg_webp_rejects_others() {
        assert_eq!(validate_screenshot(&png_bytes()).unwrap(), "image/png");
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', 0xff, 0xd9];
        assert_eq!(validate_screenshot(&jpeg).unwrap(), "image/jpeg");
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&13u32.to_le_bytes());
        webp.extend_from_slice(b"WEBPVP8L");
        webp.extend_from_slice(&[0u8; 5]);
        assert_eq!(validate_screenshot(&webp).unwrap(), "image/webp");
        assert!(validate_screenshot(b"GIF89a......").is_err());
        assert!(validate_screenshot(b"not an image at all").is_err());
        assert!(validate_screenshot(&[]).is_err());
        let oversize = vec![0u8; SCREENSHOT_MAX_BYTES + 1];
        assert!(validate_screenshot(&oversize).is_err());
    }

    #[test]
    fn screenshot_path_rejects_traversal() {
        let dir = Path::new("/tmp");
        assert!(screenshot_path(dir, Some("../etc/passwd")).is_none());
        assert!(screenshot_path(dir, Some("..\\secret.png")).is_none());
        assert!(screenshot_path(dir, Some("zzzz.png")).is_none());
        assert!(screenshot_path(dir, None).is_none());
    }
}
