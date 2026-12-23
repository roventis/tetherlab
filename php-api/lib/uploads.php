<?php
declare(strict_types=1);
/* Private payment-screenshot storage for credit-purchase requests.
   Screenshots are evidence a user claims to have paid; they are never
   public. Files get random names, live outside the webroot when that is
   detectable (else api/private_uploads with an .htaccess deny), and are
   served only by the admin-authenticated screenshot endpoint. The DB
   stores only the random basename + mime; API responses expose neither. */

const TL_SCREENSHOT_MAX_BYTES = 5 * 1024 * 1024;

/** @return array<string,string> mime => file extension */
function tl_screenshot_mime_ext(): array {
    return ['image/png' => 'png', 'image/jpeg' => 'jpg', 'image/webp' => 'webp'];
}

/** Validate screenshot bytes; returns the detected mime type.
    Client-supplied mime/filename are never trusted. */
function tl_validate_screenshot(string $bytes): string {
    $len = strlen($bytes);
    if ($len === 0) throw errBad('screenshot is empty');
    if ($len > TL_SCREENSHOT_MAX_BYTES) {
        throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
    }
    $info = @getimagesizefromstring($bytes);
    $mime = is_array($info) ? (string)($info['mime'] ?? '') : '';
    if (!isset(tl_screenshot_mime_ext()[$mime])) {
        throw errBad('screenshot must be a PNG, JPEG or WebP image');
    }
    // Second opinion from libmagic when available; must agree.
    if (function_exists('finfo_open')) {
        $finfo = finfo_open(FILEINFO_MIME_TYPE);
        if ($finfo !== false) {
            $detected = finfo_buffer($finfo, $bytes);
            if (is_string($detected) && $detected !== $mime) {
                throw errBad('screenshot must be a PNG, JPEG or WebP image');
            }
        }
    }
    $width = (int)($info[0] ?? 0);
    $height = (int)($info[1] ?? 0);
    if ($width <= 0 || $height <= 0 || $width > 20000 || $height > 20000
        || $width * $height > 50_000_000) {
        throw errBad('screenshot dimensions are not supported');
    }
    return $mime;
}

/** Candidate storage directories, most private first. */
function tl_screenshot_dir_candidates(): array {
    $dirs = [];
    $configured = tl_cfg('upload_dir', '');
    if (is_string($configured) && trim($configured) !== '') {
        $dirs[] = rtrim(trim($configured), '/\\');
    }
    $apiDir = dirname(__DIR__);
    $webrootNames = ['htdocs', 'public_html', 'www', 'httpdocs', 'webroot', 'public'];
    $docroot = (string)($_SERVER['DOCUMENT_ROOT'] ?? '');
    if ($docroot !== '' && in_array(strtolower(basename(rtrim($docroot, '/\\'))), $webrootNames, true)) {
        // e.g. InfinityFree: .../htdocs/api -> .../tetherlab_private_uploads
        $dirs[] = dirname(rtrim($docroot, '/\\')) . '/tetherlab_private_uploads';
    } elseif (in_array(strtolower(basename(dirname($apiDir))), $webrootNames, true)) {
        $dirs[] = dirname(dirname($apiDir)) . '/tetherlab_private_uploads';
    }
    $dirs[] = $apiDir . '/private_uploads';
    return array_values(array_unique($dirs));
}

function tl_screenshot_ensure_dir(string $dir): bool {
    if (!is_dir($dir) && !@mkdir($dir, 0700, true) && !is_dir($dir)) return false;
    if (!is_writable($dir)) return false;
    // Defence in depth if the directory ever ends up web-reachable.
    if (!is_file($dir . '/.htaccess')) {
        @file_put_contents($dir . '/.htaccess', "Require all denied\nDeny from all\nOptions -Indexes\n");
    }
    if (!is_file($dir . '/index.html')) {
        @file_put_contents($dir . '/index.html', '');
    }
    return true;
}

/** Store validated screenshot bytes; returns the random basename for the DB. */
function tl_store_screenshot(string $bytes, string $mime): string {
    $ext = tl_screenshot_mime_ext()[$mime] ?? null;
    if ($ext === null) throw errBad('screenshot must be a PNG, JPEG or WebP image');
    $name = bin2hex(random_bytes(16)) . '.' . $ext;
    foreach (tl_screenshot_dir_candidates() as $dir) {
        if (!tl_screenshot_ensure_dir($dir)) continue;
        $path = $dir . '/' . $name;
        if (@file_put_contents($path, $bytes, LOCK_EX) === strlen($bytes)) {
            @chmod($path, 0600);
            return $name;
        }
        @unlink($path);
    }
    throw new ApiError(503, 'screenshot_storage_failed',
        'screenshot could not be stored on the server; contact the administrator');
}

/** Resolve a stored basename to a path, or null. Traversal-safe: only the
    exact random-name shape this module writes is ever accepted. */
function tl_screenshot_path(?string $file): ?string {
    if (!is_string($file) || !preg_match('/^[a-f0-9]{32}\.(png|jpg|webp)$/', $file)) {
        return null;
    }
    foreach (tl_screenshot_dir_candidates() as $dir) {
        $path = $dir . '/' . $file;
        if (is_file($path)) return $path;
    }
    return null;
}

function tl_delete_screenshot(?string $file): void {
    $path = tl_screenshot_path($file);
    if ($path !== null) @unlink($path);
}
