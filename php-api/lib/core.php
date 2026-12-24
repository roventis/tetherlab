<?php
declare(strict_types=1);
/* TETHERLAB PHP API core: config, PDO, errors, JWT, sessions, helpers.
   Mirrors the Rust API contract in packages/shared (snake_case JSON,
   {error:{code,message}} errors). No framework; PHP 8.0+; PDO only. */

const TL_VERSION = '0.1.3';
const TL_ACCESS_TTL = 900;          // 15 minutes, as Rust ACCESS_TOKEN_TTL_SECS
const TL_SESSION_TTL = 12 * 3600;   // absolute session expiry, as Rust
const TL_REFRESH_GRACE = 10;        // concurrent-refresh grace seconds, as Rust
const TL_COOKIE_DESKTOP = 'tetherlab_refresh';
const TL_COOKIE_ADMIN = 'tetherlab_admin_refresh';

final class ApiError extends Exception {
    public function __construct(public int $status, public string $errCode, string $message) {
        parent::__construct($message);
    }
}
function errBad(string $m): ApiError { return new ApiError(400, 'validation_error', $m); }
function errUnauth(string $m): ApiError { return new ApiError(401, 'unauthorized', $m); }
function errForbidden(string $m): ApiError { return new ApiError(403, 'forbidden', $m); }
function errNotFound(string $what): ApiError { return new ApiError(404, 'not_found', "$what not found"); }
function errRate(): ApiError { return new ApiError(429, 'rate_limited', 'Too many attempts; wait a minute'); }
function errConflict(string $code, string $m): ApiError { return new ApiError(409, $code, $m); }

/* ---------------- config ---------------- */
/* config.php (written by install.php, never committed) returns an array:
   driver mysql|sqlite, host, port, dbname, username, password, sqlite_path,
   jwt_secret, webhook_secret ('' = webhook fails closed),
   cookie_path (default /api), cookie_secure (bool; default true when HTTPS),
   cors_origins (array), trusted_proxy (bool), payment_provider. */
function tl_config(): ?array {
    static $cfg = false;
    if ($cfg === false) {
        $env = getenv('TETHERLAB_PHP_CONFIG');
        $file = ($env !== false && $env !== '') ? $env : dirname(__DIR__) . '/config.php';
        if (!defined('TL_CONFIG_ACCESS')) define('TL_CONFIG_ACCESS', true);
        $cfg = is_file($file) ? require $file : null;
        if (!is_array($cfg)) $cfg = null;
    }
    return $cfg;
}
function tl_cfg(string $key, mixed $default = null): mixed {
    $c = tl_config();
    return ($c !== null && array_key_exists($key, $c)) ? $c[$key] : $default;
}

function tl_db(): PDO {
    static $pdo = null;
    if ($pdo instanceof PDO) return $pdo;
    $c = tl_config();
    if ($c === null) throw new ApiError(503, 'not_installed', 'TETHERLAB API is not installed; run install.php');
    $driver = (string)($c['driver'] ?? 'mysql');
    try {
        if ($driver === 'sqlite') {
            $path = (string)($c['sqlite_path'] ?? (dirname(__DIR__) . '/tetherlab.sqlite'));
            $pdo = new PDO('sqlite:' . $path, null, null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
            $pdo->exec('PRAGMA journal_mode=WAL');
            $pdo->exec('PRAGMA foreign_keys=ON');
            $pdo->exec('PRAGMA busy_timeout=5000');
        } else {
            $dsn = sprintf('mysql:host=%s;port=%d;dbname=%s;charset=utf8mb4',
                $c['host'] ?? 'localhost', (int)($c['port'] ?? 3306), $c['dbname'] ?? '');
            $pdo = new PDO($dsn, (string)($c['username'] ?? ''), (string)($c['password'] ?? ''), [
                PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION,
                PDO::ATTR_EMULATE_PREPARES => false,
            ]);
        }
    } catch (PDOException $e) {
        throw new ApiError(503, 'database_unavailable', 'database is unavailable; try again');
    }
    $pdo->setAttribute(PDO::ATTR_DEFAULT_FETCH_MODE, PDO::FETCH_ASSOC);
    return $pdo;
}
function tl_driver(): string { return (string)tl_cfg('driver', 'mysql'); }

/* Run $fn in a transaction. SQLite: BEGIN IMMEDIATE (write lock up front,
   so balance/idempotency checks cannot race). MySQL: normal transaction;
   callers lock rows with SELECT ... FOR UPDATE where needed. */
function tl_tx(callable $fn): mixed {
    $pdo = tl_db();
    if ($pdo->inTransaction()) return $fn($pdo); // nested: join outer tx
    $sqlite = tl_driver() === 'sqlite';
    if ($sqlite) $pdo->exec('BEGIN IMMEDIATE'); else $pdo->beginTransaction();
    try {
        $out = $fn($pdo);
        // MySQL DDL (CREATE/ALTER TABLE) implicitly commits and ends the
        // transaction; PDO::commit() then throws "There is no active
        // transaction" and a successful request 500s. Callers must run
        // schema ensures BEFORE tl_tx (see h_login), but never let a
        // stray implicit commit mask success here either.
        if ($sqlite) $pdo->exec('COMMIT');
        elseif ($pdo->inTransaction()) $pdo->commit();
        return $out;
    } catch (Throwable $e) {
        try { if ($sqlite) $pdo->exec('ROLLBACK'); elseif ($pdo->inTransaction()) $pdo->rollBack(); } catch (Throwable) {}
        throw $e;
    }
}
function tl_for_update(): string { return tl_driver() === 'mysql' ? ' FOR UPDATE' : ''; }

/* Prepared-statement helpers (the only query path). */
function q1(PDO $pdo, string $sql, array $params = []): ?array {
    $st = $pdo->prepare($sql); $st->execute($params);
    $row = $st->fetch();
    return $row === false ? null : $row;
}
function qAll(PDO $pdo, string $sql, array $params = []): array {
    $st = $pdo->prepare($sql); $st->execute($params);
    return $st->fetchAll();
}
function qExec(PDO $pdo, string $sql, array $params = []): int {
    $st = $pdo->prepare($sql); $st->execute($params);
    return $st->rowCount();
}
function qCount(PDO $pdo, string $sql, array $params = []): int {
    $row = q1($pdo, $sql, $params);
    return $row === null ? 0 : (int)array_values($row)[0];
}

/* ---------------- primitives ---------------- */
function tl_now(): int { return time(); }
function tl_iso(?int $epoch): ?string {
    return $epoch === null ? null : gmdate('Y-m-d\TH:i:s.000\Z', $epoch);
}
function tl_uuid(): string {
    $b = random_bytes(16);
    $b[6] = chr((ord($b[6]) & 0x0f) | 0x40);
    $b[8] = chr((ord($b[8]) & 0x3f) | 0x80);
    return vsprintf('%s%s-%s-%s-%s-%s%s%s', str_split(bin2hex($b), 4));
}
function tl_reference(string $prefix): string {
    // Internal reference only — explicitly NOT a blockchain transaction hash.
    return $prefix . '-' . strtoupper(substr(str_replace('-', '', tl_uuid()), 0, 12));
}
function tl_opaque_token(): string {
    return rtrim(strtr(base64_encode(random_bytes(32)), '+/', '-_'), '=');
}
function tl_hash_token(string $token): string { return hash('sha256', $token); }
function tl_b64url(string $raw): string { return rtrim(strtr(base64_encode($raw), '+/', '-_'), '='); }
function tl_b64url_decode(string $s): ?string {
    $raw = base64_decode(strtr($s, '-_', '+/') . str_repeat('=', (4 - strlen($s) % 4) % 4), true);
    return $raw === false ? null : $raw;
}
function tl_hash_password(string $password): string {
    $algo = defined('PASSWORD_ARGON2ID') ? PASSWORD_ARGON2ID : PASSWORD_BCRYPT;
    $hash = password_hash($password, $algo);
    if ($hash === false) throw new ApiError(500, 'hash_error', 'could not hash password');
    return $hash;
}
/** @return string[] issues, same wording as Rust password_issues */
function tl_password_issues(string $password): array {
    $issues = [];
    if (strlen($password) < 10) $issues[] = 'at least 10 characters';
    if (strlen($password) > 128) $issues[] = 'at most 128 characters';
    if (!preg_match('/[a-z]/', $password)) $issues[] = 'a lowercase letter';
    if (!preg_match('/[A-Z]/', $password)) $issues[] = 'an uppercase letter';
    if (!preg_match('/[0-9]/', $password)) $issues[] = 'a number';
    return $issues;
}
function tl_valid_email(string $email): bool {
    $email = trim($email);
    if (preg_match('/\s/', $email)) return false;
    $parts = explode('@', $email);
    if (count($parts) !== 2 || $parts[0] === '') return false;
    $domain = $parts[1];
    return str_contains($domain, '.') && !str_starts_with($domain, '.') && !str_ends_with($domain, '.');
}

/* ---------------- HTTP request/response ---------------- */
function tl_header(string $name): ?string {
    $key = 'HTTP_' . strtoupper(str_replace('-', '_', $name));
    $v = $_SERVER[$key] ?? null;
    if ($name === 'content-type') $v = $_SERVER['CONTENT_TYPE'] ?? $v;
    return is_string($v) && $v !== '' ? $v : null;
}
function tl_raw_body(): string {
    static $raw = null;
    if ($raw === null) $raw = file_get_contents('php://input') ?: '';
    return $raw;
}
/** JSON body as assoc array; empty body => []. Invalid JSON => 400 like Rust. */
function tl_body(): array {
    $raw = trim(tl_raw_body());
    if ($raw === '') return [];
    $data = json_decode($raw, true);
    if (!is_array($data)) throw errBad('invalid request body');
    return $data;
}
function tl_client_ip(): string {
    if (tl_cfg('trusted_proxy', false)) {
        $xff = tl_header('x-forwarded-for');
        if ($xff !== null) {
            $parts = explode(',', $xff);
            $last = trim(end($parts));
            if (filter_var($last, FILTER_VALIDATE_IP)) return $last;
        }
    }
    return (string)($_SERVER['REMOTE_ADDR'] ?? 'unknown');
}
/** Normalize a host for same-host comparison: lowercase, strip :port
    (shared-host SSL proxies set HTTP_HOST=example.com:443 while the
    browser Origin/Referer host has no port), unwrap IPv6 brackets. */

/** Validated client IP or null (never store 'unknown'/spoofed values).
    Forwarded headers trusted only when trusted_proxy config is on
    (InfinityFree single proxy), last XFF entry only — see tl_client_ip. */
function tl_valid_ip(?string $ip): ?string {
    if ($ip === null) return null;
    $ip = trim($ip);
    return filter_var($ip, FILTER_VALIDATE_IP) ? $ip : null;
}
function tl_request_ip(): ?string { return tl_valid_ip(tl_client_ip()); }
/** Allowlisted device info from software register/login. No serials,
    MAC addresses or fingerprinting fields are accepted/stored. */
function tl_sanitize_device($raw): ?array {
    if (!is_array($raw)) return null;
    $out = [];
    foreach (['os','os_version','device_name','app_version','cpu','arch','screen','timezone','language'] as $k) {
        if (isset($raw[$k]) && is_string($raw[$k])) {
            $v = trim(substr($raw[$k], 0, 120));
            if ($v !== '') $out[$k] = $v;
        }
    }
    if (isset($raw['ram_mb']) && is_numeric($raw['ram_mb'])) {
        $ram = (int)$raw['ram_mb'];
        if ($ram > 0 && $ram < 1048576) $out['ram_mb'] = $ram;
    }
    return $out === [] ? null : $out;
}
/** Approximate IP geo (country/region/city) via free no-key provider,
    cached 30 days in ip_geo_cache. Private/reserved IPs and any failure
    return nulls (unknown) — never invented, never precise GPS. */
function tl_ip_geo(PDO $pdo, ?string $ip): array {
    $none = ['country' => null, 'region' => null, 'city' => null];
    if ($ip === null) return $none;
    if (!filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE)) return $none;
    try {
        $cached = q1($pdo, 'SELECT * FROM ip_geo_cache WHERE ip = ?', [$ip]);
        if ($cached !== null && (int)$cached['created_at'] > tl_now() - 2592000) {
            return ['country' => $cached['country'], 'region' => $cached['region'], 'city' => $cached['city']];
        }
        $ctx = stream_context_create(['http' => ['timeout' => 2, 'ignore_errors' => true,
            'header' => "User-Agent: TETHERLAB-Admin/1.0
"]]);
        $raw = @file_get_contents('https://ipwho.is/' . rawurlencode($ip), false, $ctx);
        $data = $raw ? json_decode($raw, true) : null;
        if (!is_array($data) || empty($data['success'])) return $none;
        $geo = [
            'country' => isset($data['country']) ? substr((string)$data['country'], 0, 80) : null,
            'region' => isset($data['region']) ? substr((string)$data['region'], 0, 80) : null,
            'city' => isset($data['city']) ? substr((string)$data['city'], 0, 80) : null,
        ];
        qExec($pdo, 'REPLACE INTO ip_geo_cache (ip, country, region, city, created_at) VALUES (?, ?, ?, ?, ?)',
            [$ip, $geo['country'], $geo['region'], $geo['city'], tl_now()]);
        return $geo;
    } catch (Throwable $e) { return $none; }
}
/** Record register/login device+IP+geo and a device_history row.
    Call inside the auth transaction. $event: register|login.
    The caller MUST run tl_ensure_user_device_schema() BEFORE opening
    that transaction: its CREATE/ALTER TABLE DDL implicitly commits on
    MySQL, which ended the login transaction and made every successful
    MySQL login/register 500 at commit (SQLite tests could not see it). */
function tl_record_device(PDO $pdo, string $userId, string $event, ?string $ip, ?array $device): void {
    $now = tl_now();
    $deviceJson = $device === null ? null : json_encode($device);
    if ($event === 'register') {
        qExec($pdo, 'UPDATE users SET registration_ip = ?, last_login_ip = ?, last_seen_ip = ?, last_seen_at = ? WHERE id = ?',
            [$ip, $ip, $ip, $now, $userId]);
    } else {
        qExec($pdo, 'UPDATE users SET last_login_ip = ?, last_seen_ip = ?, last_seen_at = ? WHERE id = ?',
            [$ip, $ip, $now, $userId]);
    }
    if ($deviceJson !== null) {
        qExec($pdo, 'UPDATE users SET last_device_json = ?, last_device_at = ? WHERE id = ?',
            [$deviceJson, $now, $userId]);
    }
    if ($ip !== null) {
        $geo = tl_ip_geo($pdo, $ip);
        if ($geo['country'] !== null || $geo['city'] !== null) {
            qExec($pdo, 'UPDATE users SET geo_country = ?, geo_region = ?, geo_city = ?, geo_ip = ? WHERE id = ?',
                [$geo['country'], $geo['region'], $geo['city'], $ip, $userId]);
        }
    }
    qExec($pdo, 'INSERT INTO device_history (id, user_id, event, ip, device_json, created_at) VALUES (?, ?, ?, ?, ?, ?)',
        [tl_uuid(), $userId, $event, $ip, $deviceJson, $now]);
}
function tl_normalize_host(?string $host): ?string {
    if ($host === null) return null;
    $host = strtolower(trim($host));
    if ($host === '' || $host === 'null') return null;
    if (str_starts_with($host, '[')) {
        $end = strpos($host, ']');
        if ($end === false) return null;
        $host = substr($host, 1, $end - 1);
    } elseif (substr_count($host, ':') === 1) {
        $host = substr($host, 0, strpos($host, ':'));
    }
    $host = rtrim($host, '.');
    return $host === '' ? null : $host;
}
/** True when an Origin/Referer value is same-host as HTTP_HOST (port-insensitive).
    Returns null for hostless values (missing, "null", unparseable) so callers skip them. */
function tl_same_host_value(?string $value, ?string $httpHost): ?bool {
    if ($value === null) return null;
    $value = trim($value);
    if ($value === '' || $value === 'null') return null;
    $valueHost = tl_normalize_host(parse_url($value, PHP_URL_HOST));
    if ($valueHost === null) return null;
    $host = tl_normalize_host($httpHost);
    return $host !== null && $valueHost === $host;
}
function tl_is_https(): bool {
    return (!empty($_SERVER['HTTPS']) && $_SERVER['HTTPS'] !== 'off')
        || (($_SERVER['SERVER_PORT'] ?? '') === '443');
}
function tl_security_headers(): void {
    header('X-Content-Type-Options: nosniff');
    header('X-Frame-Options: DENY');
    header('Referrer-Policy: no-referrer');
    header("Content-Security-Policy: default-src 'none'; frame-ancestors 'none'");
    header('Cache-Control: no-store');
    if (tl_is_https()) header('Strict-Transport-Security: max-age=31536000; includeSubDomains');
}
/** CORS: same-host origins and config allowlist only; credentials allowed. */
function tl_cors(): bool {
    $origin = tl_header('origin');
    if ($origin === null) return false;
    $sameHost = tl_same_host_value($origin, $_SERVER['HTTP_HOST'] ?? '') === true;
    $allowlist = (array)tl_cfg('cors_origins', []);
    if (!$sameHost && !in_array($origin, $allowlist, true)) return false;
    header('Access-Control-Allow-Origin: ' . $origin);
    header('Access-Control-Allow-Credentials: true');
    header('Vary: Origin');
    header('Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS');
    header('Access-Control-Allow-Headers: authorization, content-type, idempotency-key, x-tetherlab-app, x-tetherlab-csrf, accept');
    header('Access-Control-Max-Age: 600');
    return true;
}
function tl_json(mixed $data, int $status = 200): void {
    http_response_code($status);
    header('Content-Type: application/json; charset=utf-8');
    echo json_encode($data, JSON_UNESCAPED_SLASHES);
}
function tl_error_json(ApiError $e): void {
    tl_json(['error' => ['code' => $e->errCode, 'message' => $e->getMessage()]], $e->status);
}

/* ---------------- rate limiting (DB table, fixed 60s window, fail closed) ---------------- */
/** @param array<string,int> $checks key => max per minute */
function tl_rate_ok(array $checks): bool {
    try {
        return tl_tx(function (PDO $pdo) use ($checks) {
            $window = intdiv(tl_now(), 60) * 60;
            foreach ($checks as $key => $limit) {
                $row = q1($pdo, 'SELECT cnt FROM rate_limits WHERE rl_key = ? AND window_start = ?' . tl_for_update(), [$key, $window]);
                $cnt = $row === null ? 0 : (int)$row['cnt'];
                if ($cnt >= $limit) return false;
            }
            foreach ($checks as $key => $limit) {
                $row = q1($pdo, 'SELECT cnt FROM rate_limits WHERE rl_key = ? AND window_start = ?', [$key, $window]);
                if ($row === null) {
                    qExec($pdo, 'INSERT INTO rate_limits (rl_key, window_start, cnt) VALUES (?, ?, 1)', [$key, $window]);
                } else {
                    qExec($pdo, 'UPDATE rate_limits SET cnt = cnt + 1 WHERE rl_key = ? AND window_start = ?', [$key, $window]);
                }
            }
            // Opportunistic prune of old windows.
            qExec($pdo, 'DELETE FROM rate_limits WHERE window_start < ?', [$window - 3600]);
            return true;
        });
    } catch (ApiError $e) {
        throw $e; // not_installed etc. must surface, not masquerade as 429
    } catch (Throwable) {
        return false; // fail closed, like Rust
    }
}
function tl_rate_or_fail(array $checks): void {
    if (!tl_rate_ok($checks)) throw errRate();
}
function tl_account_key(string $email): string {
    return substr(tl_hash_token(strtolower(trim($email))), 0, 16);
}

/* ---------------- JWT (HS256) + sessions ---------------- */
function tl_jwt_secret(): string {
    $secret = (string)tl_cfg('jwt_secret', '');
    if (strlen($secret) < 32) throw new ApiError(503, 'not_configured', 'server signing secret is not configured');
    return $secret;
}
function tl_issue_access_token(array $user, string $sessionId): string {
    $now = tl_now();
    $header = tl_b64url(json_encode(['alg' => 'HS256', 'typ' => 'JWT']));
    $payload = tl_b64url(json_encode([
        'sub' => $user['id'], 'email' => $user['email'], 'email_verified' => false,
        'role' => $user['role'], 'iss' => 'tetherlab-local',
        'iat' => $now, 'exp' => $now + TL_ACCESS_TTL,
        'sid' => $sessionId, 'jti' => tl_uuid(), 'auth_version' => (int)$user['auth_version'],
    ]));
    $sig = tl_b64url(hash_hmac('sha256', "$header.$payload", tl_jwt_secret(), true));
    return "$header.$payload.$sig";
}
/** Verified claims or null. Signature, issuer, expiry, session binding required. */
function tl_verify_access_token(string $token): ?array {
    $parts = explode('.', $token);
    if (count($parts) !== 3) return null;
    [$h, $p, $s] = $parts;
    $headerRaw = tl_b64url_decode($h);
    $payloadRaw = tl_b64url_decode($p);
    if ($headerRaw === null || $payloadRaw === null) return null;
    $header = json_decode($headerRaw, true);
    if (!is_array($header) || ($header['alg'] ?? '') !== 'HS256') return null;
    $expected = tl_b64url(hash_hmac('sha256', "$h.$p", tl_jwt_secret(), true));
    if (!hash_equals($expected, $s)) return null;
    $claims = json_decode($payloadRaw, true);
    if (!is_array($claims)) return null;
    if (($claims['iss'] ?? '') !== 'tetherlab-local') return null;
    if (!isset($claims['exp'], $claims['iat'], $claims['sub'])) return null;
    if ((int)$claims['exp'] <= tl_now()) return null;
    if (empty($claims['sid']) || empty($claims['jti']) || !isset($claims['auth_version'])) return null;
    return $claims;
}
function tl_bearer(): ?string {
    $auth = tl_header('authorization');
    if ($auth !== null && str_starts_with($auth, 'Bearer ')) {
        $t = trim(substr($auth, 7));
        return $t !== '' ? $t : null;
    }
    return null;
}
/** Authenticate access token against live session + DB record (role from DB).
    @return array{user:array, claims:array} */
function tl_authenticate(): array {
    $token = tl_bearer();
    if ($token === null) throw errUnauth('missing bearer token');
    $claims = tl_verify_access_token($token);
    if ($claims === null) throw errUnauth('invalid or expired session token');
    $pdo = tl_db();
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [(string)$claims['sub']]);
    if ($user === null) throw errUnauth('account not found; complete session sync');
    $session = q1($pdo, 'SELECT * FROM sessions WHERE id = ?', [(string)$claims['sid']]);
    if ($session === null) throw errUnauth('session not found; sign in again');
    if ($session['user_id'] !== $user['id']
        || $session['revoked_at'] !== null
        || (int)$session['expires_at'] <= tl_now()
        || (int)$session['auth_version'] !== (int)$user['auth_version']
        || (int)$claims['auth_version'] !== (int)$user['auth_version']
        || ($claims['role'] ?? '') !== $user['role']
        || ($claims['email'] ?? '') !== $user['email']) {
        throw errUnauth('session is no longer valid; sign in again');
    }
    if ($user['status'] === 'suspended') throw errForbidden('account suspended; contact support');
    // Last-seen IP (admin-only), throttled: only on IP change or >5 min.
    try {
        $seenIp = tl_request_ip();
        if ($seenIp !== null && (($user['last_seen_ip'] ?? null) !== $seenIp
            || (int)($user['last_seen_at'] ?? 0) < tl_now() - 300)) {
            tl_ensure_user_device_schema($pdo, tl_driver());
            qExec($pdo, 'UPDATE users SET last_seen_ip = ?, last_seen_at = ? WHERE id = ?',
                [$seenIp, tl_now(), $user['id']]);
            $user['last_seen_ip'] = $seenIp;
            $user['last_seen_at'] = tl_now();
        }
    } catch (Throwable $e) { /* last-seen is best-effort */ }
    return ['user' => $user, 'claims' => $claims];
}
function tl_require_admin(): array {
    $auth = tl_authenticate();
    if (!in_array($auth['user']['role'], ['admin', 'super_admin'], true)) {
        throw errForbidden('administrator role required');
    }
    return $auth;
}
function tl_require_super(): array {
    $auth = tl_authenticate();
    if ($auth['user']['role'] !== 'super_admin') throw errForbidden('super administrator role required');
    return $auth;
}
function tl_admin_rate(array $actor): void {
    tl_rate_or_fail(['admin-mutation:' . $actor['id'] => 60]);
}
/** Revalidate actor inside a mutation transaction (role/status/auth_version
    + live session), mirroring Rust revalidate_actor/revalidate_user_session. */
function tl_revalidate(PDO $pdo, array $snapshot, string $sessionId, ?string $needRole): array {
    $current = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$snapshot['id']]);
    if ($current === null || $current['status'] !== 'active'
        || (int)$current['auth_version'] !== (int)$snapshot['auth_version']) {
        throw errUnauth('session is no longer valid; sign in again');
    }
    if ($needRole === 'super' && $current['role'] !== 'super_admin') {
        throw errForbidden('super administrator role required');
    }
    if ($needRole === 'admin' && !in_array($current['role'], ['admin', 'super_admin'], true)) {
        throw errForbidden('administrator role required');
    }
    $live = q1($pdo, 'SELECT id FROM sessions WHERE id = ? AND user_id = ? AND revoked_at IS NULL AND expires_at > ? AND auth_version = ?',
        [$sessionId, $current['id'], tl_now(), (int)$current['auth_version']]);
    if ($live === null) throw errUnauth('session is no longer valid; sign in again');
    return $current;
}

/* client_type handling, same as Rust: absent=native; browser/admin-browser
   are cookie clients; native/tauri get the refresh token in JSON and are
   rejected from a real browser Origin. */
function tl_parse_client_type(mixed $value): string {
    if ($value === null || $value === 'native') return 'native';
    if (in_array($value, ['browser', 'admin-browser', 'tauri'], true)) return $value;
    throw errBad("unknown client_type '" . (is_string($value) ? $value : '') . "'");
}
function tl_cookie_name_for_client(string $clientType): ?string {
    return match ($clientType) {
        'browser' => TL_COOKIE_DESKTOP,
        'admin-browser' => TL_COOKIE_ADMIN,
        default => null,
    };
}
function tl_validate_client_origin(string $clientType): void {
    if (tl_cookie_name_for_client($clientType) !== null) return;
    $origin = tl_header('origin');
    if ($origin === null) return;
    $scheme = strtolower((string)parse_url($origin, PHP_URL_SCHEME));
    $host = strtolower((string)parse_url($origin, PHP_URL_HOST));
    if (in_array($scheme, ['http', 'https'], true) && $host !== 'tauri.localhost' && $host !== '') {
        throw errBad('native/tauri client_type is not allowed from a browser origin; use browser or admin-browser');
    }
}
function tl_set_refresh_cookie(string $name, string $value, int $maxAge): void {
    $path = (string)tl_cfg('cookie_path', '/api');
    $secure = tl_cfg('cookie_secure', null);
    $secure = $secure === null ? tl_is_https() : (bool)$secure;
    $cookie = "$name=$value; HttpOnly; Path=$path; SameSite=Lax; Max-Age=" . max(0, $maxAge);
    if ($secure) $cookie .= '; Secure';
    header('Set-Cookie: ' . $cookie, false);
}
/** Select per-app refresh cookie via x-tetherlab-app, else single cookie.
    @return array{name:?string,value:?string,ambiguous:bool,any:bool} */
function tl_select_cookie(): array {
    $desktop = $_COOKIE[TL_COOKIE_DESKTOP] ?? null;
    $admin = $_COOKIE[TL_COOKIE_ADMIN] ?? null;
    $desktop = is_string($desktop) && $desktop !== '' ? $desktop : null;
    $admin = is_string($admin) && $admin !== '' ? $admin : null;
    $any = $desktop !== null || $admin !== null;
    $app = tl_header('x-tetherlab-app');
    if ($app !== null) {
        $app = trim($app);
        if ($app === 'admin') return ['name' => TL_COOKIE_ADMIN, 'value' => $admin, 'ambiguous' => false, 'any' => $any];
        if ($app === 'desktop') return ['name' => TL_COOKIE_DESKTOP, 'value' => $desktop, 'ambiguous' => false, 'any' => $any];
        throw errBad('x-tetherlab-app must be admin or desktop');
    }
    if ($desktop !== null && $admin !== null) return ['name' => null, 'value' => null, 'ambiguous' => true, 'any' => true];
    if ($desktop !== null) return ['name' => TL_COOKIE_DESKTOP, 'value' => $desktop, 'ambiguous' => false, 'any' => true];
    if ($admin !== null) return ['name' => TL_COOKIE_ADMIN, 'value' => $admin, 'ambiguous' => false, 'any' => true];
    return ['name' => null, 'value' => null, 'ambiguous' => false, 'any' => false];
}
function tl_ambiguous_cookie(): ApiError {
    return errBad('multiple refresh cookies present; send x-tetherlab-app: admin or desktop');
}
/** CSRF for cookie-authenticated mutations: custom header required, and any
    Origin/Referer present must be same-host or allowlisted. */
function tl_check_csrf(): void {
    if (trim((string)tl_header('x-tetherlab-csrf')) !== '1') throw errForbidden('missing CSRF header');
    $host = $_SERVER['HTTP_HOST'] ?? '';
    $allowlist = (array)tl_cfg('cors_origins', []);
    foreach (['origin', 'referer'] as $h) {
        $value = tl_header($h);
        $sameHost = tl_same_host_value($value, $host);
        if ($sameHost === null) continue; // hostless / "null" Origin: skip
        $origin = parse_url($value, PHP_URL_SCHEME) . '://' . parse_url($value, PHP_URL_HOST)
            . (parse_url($value, PHP_URL_PORT) ? ':' . parse_url($value, PHP_URL_PORT) : '');
        if (!$sameHost && !in_array($origin, $allowlist, true)) {
            throw errForbidden('origin not allowed');
        }
    }
}
function tl_create_session(PDO $pdo, array $user, string $clientType): array {
    $token = tl_opaque_token();
    $now = tl_now();
    $id = tl_uuid();
    qExec($pdo, 'INSERT INTO sessions (id, user_id, refresh_hash, auth_version, client_type, last_rotated_at, created_at, expires_at, last_used_at, revoked_at)
                 VALUES (?, ?, ?, ?, ?, NULL, ?, ?, ?, NULL)',
        [$id, $user['id'], tl_hash_token($token), (int)$user['auth_version'], $clientType, $now, $now + TL_SESSION_TTL, $now]);
    return ['session_id' => $id, 'refresh_token' => $token, 'expires_at' => $now + TL_SESSION_TTL];
}
/** Auth success response: cookie clients get refresh only as HttpOnly cookie. */
function tl_session_response(array $user, ?string $cookieName, array $issued, int $cookieMaxAge = TL_SESSION_TTL): void {
    $body = [
        'token' => tl_issue_access_token($user, $issued['session_id']),
        'user' => tl_public_user($user),
        'expires_in' => TL_ACCESS_TTL,
        'local_dev_auth' => true,
    ];
    if ($cookieName !== null) {
        tl_set_refresh_cookie($cookieName, $issued['refresh_token'], $cookieMaxAge);
    } else {
        $body['refresh_token'] = $issued['refresh_token'];
    }
    tl_json($body);
}
function tl_revoke_user_sessions(PDO $pdo, string $userId): void {
    qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL', [tl_now(), $userId]);
}

/* ---------------- shared domain helpers ---------------- */
function tl_audit(PDO $pdo, ?array $actor, string $action, string $targetType, ?string $targetId, string $detail): void {
    qExec($pdo, 'INSERT INTO audit_logs (id, actor_id, actor_email, action, target_type, target_id, detail, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
        [tl_uuid(), $actor['id'] ?? null, $actor['email'] ?? null, $action, $targetType, $targetId, $detail, tl_now()]);
}
function tl_notify(PDO $pdo, string $userId, string $title, string $body, string $kind): void {
    qExec($pdo, 'INSERT INTO notifications (id, user_id, title, body, kind, is_read, created_at) VALUES (?, ?, ?, ?, ?, 0, ?)',
        [tl_uuid(), $userId, $title, $body, $kind, tl_now()]);
}
function tl_settings(PDO $pdo): array {
    $row = q1($pdo, 'SELECT data FROM settings WHERE id = 1');
    if ($row === null) throw new ApiError(503, 'not_installed', 'settings missing; run install.php');
    return json_decode($row['data'], true);
}
function tl_maintenance_block(PDO $pdo, array $user): void {
    $settings = tl_settings($pdo);
    if (!empty($settings['maintenance_mode']) && !in_array($user['role'], ['admin', 'super_admin'], true)) {
        throw new ApiError(503, 'maintenance', (string)($settings['maintenance_message'] ?? 'Scheduled maintenance.'));
    }
}
/** Atomic credit delta + ledger entry. Throws ApiError(402) on insufficient. */
function tl_apply_credit_delta(PDO $pdo, string $userId, int $delta, string $entryType, string $reason, ?string $referenceId, ?string $actorId): array {
    $wallet = q1($pdo, 'SELECT * FROM wallets WHERE user_id = ?' . tl_for_update(), [$userId]);
    if ($wallet === null) {
        qExec($pdo, 'INSERT INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)', [$userId, tl_now()]);
        $wallet = ['user_id' => $userId, 'demo_credit_balance' => 0, 'updated_at' => tl_now()];
    }
    $balance = (int)$wallet['demo_credit_balance'];
    $newBalance = $balance + $delta;
    if ($newBalance < 0) {
        throw new ApiError(402, 'insufficient_demo_credits', "insufficient credits: balance $balance, required " . (-$delta));
    }
    qExec($pdo, 'UPDATE wallets SET demo_credit_balance = ?, updated_at = ? WHERE user_id = ?', [$newBalance, tl_now(), $userId]);
    $entry = [
        'id' => tl_uuid(), 'user_id' => $userId, 'entry_type' => $entryType,
        'amount' => $delta, 'balance_after' => $newBalance, 'reason' => $reason,
        'reference_id' => $referenceId, 'actor_id' => $actorId, 'created_at' => tl_now(),
    ];
    qExec($pdo, 'INSERT INTO ledger (id, user_id, entry_type, amount, balance_after, reason, reference_id, actor_id, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
        [$entry['id'], $userId, $entryType, $delta, $newBalance, $reason, $referenceId, $actorId, $entry['created_at']]);
    return $entry;
}
function tl_wallet(PDO $pdo, string $userId): array {
    $row = q1($pdo, 'SELECT * FROM wallets WHERE user_id = ?', [$userId]);
    // network_holdings (v0.1.45) rides along everywhere tl_wallet is
    // returned (wallet, buy, transfer, subscription, admin adjust).
    $holdings = tl_network_holdings($pdo, $userId);
    if ($row === null) return ['user_id' => $userId, 'demo_credit_balance' => 0, 'updated_at' => tl_iso(tl_now()), 'network_holdings' => $holdings];
    return ['user_id' => $row['user_id'], 'demo_credit_balance' => (int)$row['demo_credit_balance'], 'updated_at' => tl_iso((int)$row['updated_at']), 'network_holdings' => $holdings];
}
/** Idempotency: returns stored response on replay, null to proceed.
    Same key + different fingerprint => 409, as Rust. Call inside tx. */
function tl_idempotent_replay(PDO $pdo, string $scope, string $key, string $userId, string $fingerprint): ?array {
    $row = q1($pdo, 'SELECT * FROM idempotency_keys WHERE scope = ? AND idem_key = ? AND user_id = ?', [$scope, $key, $userId]);
    if ($row === null) return null;
    if ($row['request_fingerprint'] !== $fingerprint) {
        throw errConflict('idempotency_conflict', 'idempotency key was already used for a different request');
    }
    return json_decode($row['response_json'], true);
}
function tl_record_idempotency(PDO $pdo, string $scope, string $key, string $userId, string $fingerprint, array $response): void {
    qExec($pdo, 'INSERT INTO idempotency_keys (scope, idem_key, user_id, request_fingerprint, response_json, created_at, expires_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)',
        [$scope, $key, $userId, $fingerprint, json_encode($response), tl_now(), tl_now() + 7 * 86400]);
}
function tl_idempotency_key_required(): string {
    $key = tl_header('idempotency-key');
    if ($key === null || strlen($key) > 128) throw errBad('Idempotency-Key header is required');
    return $key;
}
function tl_paginate(array $items, int $total): array {
    $page = max(1, (int)($_GET['page'] ?? 1));
    $pageSize = max(1, min(100, (int)($_GET['page_size'] ?? 20)));
    return ['items' => $items, 'total' => $total, 'page' => $page, 'page_size' => $pageSize];
}
function tl_page_params(): array {
    $page = max(1, (int)($_GET['page'] ?? 1));
    $pageSize = max(1, min(100, (int)($_GET['page_size'] ?? 20)));
    return [$pageSize, ($page - 1) * $pageSize];
}
function tl_search(): ?string {
    $s = $_GET['search'] ?? null;
    // ESCAPE '!' is portable: a backslash escape breaks on MySQL
    // (escaped quote swallows placeholders -> 500) while SQLite passes.
    return is_string($s) && trim($s) !== '' ? '%' . strtr(trim($s), ['!' => '!!', '%' => '!%', '_' => '!_']) . '%' : null;
}
function tl_expire_invoices(PDO $pdo): void {
    qExec($pdo, "UPDATE invoices SET status = 'expired' WHERE status = 'awaiting_payment' AND expires_at < ?", [tl_now()]);
}
