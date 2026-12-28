<?php
declare(strict_types=1);
/* Public + auth + user endpoint handlers. Semantics mirror
   services/api/src/routes.rs; shapes mirror packages/shared/src/client.ts. */

/* ---------------- public ---------------- */
function h_health(): void {
    $ready = false;
    try {
        $pdo = tl_db();
        $ready = q1($pdo, 'SELECT id FROM settings WHERE id = 1') !== null;
    } catch (Throwable) { $ready = false; }
    tl_json([
        'status' => 'ok', 'version' => TL_VERSION, 'auth_mode' => 'local',
        'store_backend' => tl_driver() === 'sqlite' ? 'sqlite' : 'mysql',
        'database_ready' => $ready,
        'payment_provider' => (string)tl_cfg('payment_provider', 'local_test_double'),
        'payment_provider_is_test_double' => true,
    ]);
}
function h_public_config(): void {
    $pdo = tl_db();
    $networks = array_map('tl_fmt_network', qAll($pdo, 'SELECT * FROM networks ORDER BY id'));
    // Keep seed order trc20, erc20, bep20 (ORDER BY id would scramble).
    $order = ['trc20' => 0, 'erc20' => 1, 'bep20' => 2];
    usort($networks, fn($a, $b) => ($order[$a['id']] ?? 9) <=> ($order[$b['id']] ?? 9));
    tl_json([
        'auth_mode' => 'local',
        'firebase' => null, // Google/Firebase login removed; local auth only
        'settings' => tl_fmt_settings(tl_settings($pdo)),
        'networks' => $networks,
        'payment_provider_is_test_double' => true,
        'test_payments_enabled' => false,
    ]);
}
/** SSE for the client's subscribeEvents(): one connected event + heartbeat,
    then close (shared hosting cannot hold streams). Client reconnects. */
function h_events(): void {
    if (isset($_GET['token'])) throw errUnauth('query-string tokens are not accepted; use the Authorization header');
    tl_authenticate();
    http_response_code(200);
    header('Content-Type: text/event-stream');
    header('Cache-Control: no-cache, no-store');
    header('X-Accel-Buffering: no');
    echo "event: connected\ndata: ok\n\n";
    echo ": heartbeat\n\n";
    if (function_exists('ob_flush')) @ob_flush();
    flush();
}
function h_events_poll(): void {
    tl_authenticate();
    tl_json(['events' => [], 'server_time' => tl_iso(tl_now())]);
}

/* ---------------- auth ---------------- */
function h_register(): void {
    $body = tl_body();
    $clientType = tl_parse_client_type($body['client_type'] ?? null);
    tl_validate_client_origin($clientType);
    $email = strtolower(trim((string)($body['email'] ?? '')));
    $fullName = trim((string)($body['full_name'] ?? ''));
    $password = (string)($body['password'] ?? '');
    $ip = tl_client_ip();
    tl_rate_or_fail(['register:' . tl_account_key($email) . ":$ip" => 5, "register-ip:$ip" => 20]);
    if (strlen($fullName) < 2 || strlen($fullName) > 120) throw errBad('full name is required');
    if (!tl_valid_email($email)) throw errBad('enter a valid email address');
    $issues = tl_password_issues($password);
    if ($issues) throw errBad('password needs ' . implode(', ', $issues));
    $hash = tl_hash_password($password);
    $device = tl_sanitize_device($body['device'] ?? null);
    // Before the transaction: MySQL DDL implicitly commits (see
    // tl_record_device). Inside the tx this 500'd every MySQL register.
    tl_ensure_user_device_schema(tl_db(), tl_driver());
    [$user, $issued] = tl_tx(function (PDO $pdo) use ($email, $fullName, $hash, $clientType, $ip, $device) {
        $settings = tl_settings($pdo);
        if (empty($settings['feature_flags']['registrations_open'])) {
            throw errForbidden('registrations are currently closed by the administrator');
        }
        if (q1($pdo, 'SELECT id FROM users WHERE email = ?', [$email]) !== null) {
            throw errBad('registration could not be completed'); // generic, as Rust
        }
        $now = tl_now();
        $user = [
            'id' => tl_uuid(), 'email' => $email, 'full_name' => $fullName,
            'role' => 'user', 'status' => 'active', 'email_verified' => 0,
            'auth_provider' => 'local', 'password_hash' => $hash, 'auth_version' => 0,
            'subscription_tier' => 'free', 'subscription_expires_at' => null,
            'created_at' => $now, 'last_login_at' => $now,
        ];
        qExec($pdo, 'INSERT INTO users (id, email, full_name, role, status, email_verified, auth_provider, password_hash, auth_version, subscription_tier, subscription_expires_at, created_at, last_login_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
            [$user['id'], $email, $fullName, 'user', 'active', 0, 'local', $hash, 0, 'free', null, $now, $now]);
        // New accounts start empty: 0 credits, no notifications.
        qExec($pdo, 'INSERT INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)', [$user['id'], $now]);
        tl_record_device($pdo, $user['id'], 'register', tl_valid_ip($ip), $device);
        tl_audit($pdo, $user, 'auth.register', 'user', $user['id'], 'local registration');
        return [$user, tl_create_session($pdo, $user, $clientType)];
    });
    tl_session_response($user, tl_cookie_name_for_client($clientType), $issued);
}
function h_login(): void {
    $body = tl_body();
    $clientType = tl_parse_client_type($body['client_type'] ?? null);
    tl_validate_client_origin($clientType);
    $email = strtolower(trim((string)($body['email'] ?? '')));
    $password = (string)($body['password'] ?? '');
    $ip = tl_client_ip();
    tl_rate_or_fail([
        'login:' . tl_account_key($email) . ":$ip" => 10,
        'login-account:' . tl_account_key($email) => 30,
        "login-ip:$ip" => 30,
    ]);
    $pdo = tl_db();
    $candidate = q1($pdo, "SELECT * FROM users WHERE email = ? AND auth_provider = 'local'", [$email]);
    // Unknown accounts verify against a dummy hash: identical timing/error.
    static $dummy = null;
    if ($dummy === null) $dummy = tl_hash_password(tl_opaque_token());
    $verified = false;
    if ($candidate !== null && !empty($candidate['password_hash'])) {
        $verified = password_verify($password, $candidate['password_hash']);
    } else {
        password_verify($password, $dummy);
    }
    if (!$verified) throw errUnauth('invalid email or password');
    if ($candidate['status'] === 'suspended') throw errForbidden('account suspended; contact support');
    $expectedHash = $candidate['password_hash'];
    $device = tl_sanitize_device($body['device'] ?? null);
    // Before the transaction: MySQL DDL implicitly commits (see
    // tl_record_device). Inside the tx this 500'd every successful
    // MySQL login while wrong passwords still returned 401.
    tl_ensure_user_device_schema(tl_db(), tl_driver());
    [$user, $issued] = tl_tx(function (PDO $pdo) use ($candidate, $expectedHash, $clientType, $ip, $device) {
        $record = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$candidate['id']]);
        if ($record === null || $record['password_hash'] !== $expectedHash || $record['status'] === 'suspended') {
            throw errUnauth('invalid email or password');
        }
        qExec($pdo, 'UPDATE users SET last_login_at = ? WHERE id = ?', [tl_now(), $record['id']]);
        $record['last_login_at'] = tl_now();
        tl_record_device($pdo, $record['id'], 'login', tl_valid_ip($ip), $device);
        tl_audit($pdo, $record, 'auth.login', 'user', $record['id'], 'local login');
        return [$record, tl_create_session($pdo, $record, $clientType)];
    });
    tl_session_response($user, tl_cookie_name_for_client($clientType), $issued);
}
/* ---------------- Google login via Supabase ----------------
   The client completes Google OAuth against Supabase Auth (PKCE, system
   browser) and sends us the Supabase access token. We NEVER trust
   client-supplied email/name: identity comes only from Supabase's
   /auth/v1/user response for that token. The publishable key below is
   a public client key (safe in code); the Google client secret lives
   only in Supabase. config.php may override both values. */
function tl_supabase_url(): string {
    return rtrim((string)tl_cfg('supabase_url', 'https://xgnihnwkkwfukhvmxerz.supabase.co'), '/');
}
function tl_supabase_publishable_key(): string {
    return (string)tl_cfg('supabase_publishable_key', 'sb_publishable_hmsC5MlMb2ah_wXnwgJ6eg__R47ZVNt');
}
/** Pure identity extraction from a Supabase /auth/v1/user payload.
    Returns [google_subject, email, full_name, avatar_url] or throws 401. Requires
    the google provider and a verified email. */
function tl_google_identity(array $u): array {
    $email = strtolower(trim((string)($u['email'] ?? '')));
    $meta = is_array($u['user_metadata'] ?? null) ? $u['user_metadata'] : [];
    $appMeta = is_array($u['app_metadata'] ?? null) ? $u['app_metadata'] : [];
    $providers = is_array($appMeta['providers'] ?? null) ? $appMeta['providers'] : [];
    $subject = null;
    $identityVerified = false;
    $isGoogle = ($appMeta['provider'] ?? null) === 'google' || in_array('google', $providers, true);
    foreach ((array)($u['identities'] ?? []) as $identity) {
        if (!is_array($identity) || ($identity['provider'] ?? null) !== 'google') continue;
        $isGoogle = true;
        $data = is_array($identity['identity_data'] ?? null) ? $identity['identity_data'] : [];
        $sub = trim((string)($data['sub'] ?? $identity['id'] ?? ''));
        if ($sub !== '') $subject = $sub;
        if (($data['email_verified'] ?? null) === true || ($data['email_verified'] ?? null) === 'true') $identityVerified = true;
        if ($email === '' && !empty($data['email'])) $email = strtolower(trim((string)$data['email']));
    }
    if (!$isGoogle) throw new ApiError(401, 'google_identity_rejected', 'Google sign-in could not be verified. Try again.');
    if ($subject === null) {
        $uid = trim((string)($u['id'] ?? ''));
        if ($uid === '') throw new ApiError(401, 'google_identity_rejected', 'Google sign-in could not be verified. Try again.');
        $subject = 'supabase:' . $uid;
    }
    $verified = $identityVerified
        || ($meta['email_verified'] ?? null) === true
        || ($meta['email_verified'] ?? null) === 'true'
        || !empty($u['email_confirmed_at']);
    if (!$verified || !tl_valid_email($email)) {
        throw new ApiError(401, 'google_email_unverified', 'Your Google email is not verified. Verify it with Google, then try again.');
    }
    $name = trim((string)($meta['full_name'] ?? $meta['name'] ?? ''));
    if ($name === '') $name = trim(strstr($email, '@', true) ?: 'TETHERLAB user');
    // Profile photo Google/Supabase provides (public URL, may be absent).
    $avatar = trim((string)($meta['avatar_url'] ?? $meta['picture'] ?? ''));
    if ($avatar === '') {
        foreach ((array)($u['identities'] ?? []) as $identity) {
            $data = is_array($identity['identity_data'] ?? null) ? $identity['identity_data'] : [];
            $avatar = trim((string)($data['avatar_url'] ?? $data['picture'] ?? ''));
            if ($avatar !== '') break;
        }
    }
    if (!preg_match('#^https://#', $avatar) || strlen($avatar) > 1024) $avatar = null;
    // Sanitized extra identity claims for the admin Google section
    // (v0.1.41): only fields Google/Supabase actually provides with
    // login scopes. Never tokens, never password (Google gives none).
    $claim = static function (array $src, string $key): ?string {
        $v = trim((string)($src[$key] ?? ''));
        return $v === '' ? null : substr($v, 0, 255);
    };
    $identityData = [];
    $identityCreatedAt = null;
    foreach ((array)($u['identities'] ?? []) as $identity) {
        if (!is_array($identity) || ($identity['provider'] ?? null) !== 'google') continue;
        $identityData = is_array($identity['identity_data'] ?? null) ? $identity['identity_data'] : [];
        $identityCreatedAt = $claim($identity, 'created_at');
        break;
    }
    $pick = static fn(string $key): ?string =>
        $claim($meta, $key) ?? $claim($identityData, $key);
    $identity = array_filter([
        'name' => substr($name, 0, 120),
        'email' => $email,
        'given_name' => $pick('given_name'),
        'family_name' => $pick('family_name'),
        'locale' => $pick('locale'),
        'hd' => $pick('hd'),
        'picture' => $avatar ?: null,
        'email_verified' => true,
        'supabase_user_id' => $claim($u, 'id'),
        'providers' => array_values(array_filter(array_map(
            static fn($v) => is_string($v) ? substr($v, 0, 32) : null, $providers))),
        'identity_created_at' => $identityCreatedAt,
        'last_sign_in_at' => $claim($u, 'last_sign_in_at'),
    ], static fn($v) => $v !== null && $v !== []);
    return [$subject, $email, substr($name, 0, 120), $avatar ?: null,
        json_encode($identity, JSON_UNESCAPED_SLASHES)];
}
function tl_fetch_supabase_user(string $accessToken): array {
    // Distinct error codes per failure stage (no token ever logged or
    // returned) so a client screenshot identifies the exact stage:
    // google_verify_unreachable = this host could not reach Supabase
    // (allow_url_fopen off / TLS / timeout on shared hosting),
    // google_token_rejected = Supabase answered and rejected the token.
    $url = tl_supabase_url() . '/auth/v1/user';
    $headers = [
        'apikey: ' . tl_supabase_publishable_key(),
        'Authorization: Bearer ' . $accessToken,
        'User-Agent: TETHERLAB-API/1.0',
    ];
    $raw = null;
    $status = 0;
    if (function_exists('curl_init')) {
        $ch = curl_init($url);
        curl_setopt_array($ch, [
            CURLOPT_RETURNTRANSFER => true,
            CURLOPT_TIMEOUT => 8,
            CURLOPT_CONNECTTIMEOUT => 5,
            CURLOPT_HTTPHEADER => $headers,
        ]);
        $body = curl_exec($ch);
        if (is_string($body)) {
            $raw = $body;
            $status = (int)curl_getinfo($ch, CURLINFO_RESPONSE_CODE);
        }
        curl_close($ch);
    }
    if ($raw === null) {
        // Stream fallback (also the only path without ext-curl).
        $ctx = stream_context_create(['http' => [
            'method' => 'GET', 'timeout' => 8, 'ignore_errors' => true,
            'header' => implode("\r\n", $headers) . "\r\n",
        ]]);
        $body = @file_get_contents($url, false, $ctx);
        if (is_string($body)) {
            $raw = $body;
            foreach ((array)($http_response_header ?? []) as $line) {
                if (preg_match('#^HTTP/\S+ (\d{3})#', (string)$line, $m)) $status = (int)$m[1];
            }
        }
    }
    if ($raw === null || $status === 0) {
        error_log('tetherlab google verify: supabase unreachable');
        throw new ApiError(502, 'google_verify_unreachable',
            'Google sign-in could not reach the verification server. Try again in a minute.');
    }
    $data = json_decode($raw, true);
    if ($status !== 200 || !is_array($data)) {
        error_log('tetherlab google verify: supabase status ' . $status);
        throw new ApiError(401, 'google_token_rejected',
            'Google sign-in could not be verified. Try again.');
    }
    return $data;
}
/** POST /auth/google {supabase_access_token, client_type, device} —
    resolve by immutable Google subject, else link by verified email,
    else create. Issues the normal TETHERLAB session (same as login). */
function h_google(): void {
    $body = tl_body();
    $clientType = tl_parse_client_type($body['client_type'] ?? null);
    tl_validate_client_origin($clientType);
    $token = trim((string)($body['supabase_access_token'] ?? ''));
    if ($token === '' || strlen($token) > 8192) throw errUnauth('Google sign-in could not be verified. Try again.');
    $ip = tl_client_ip();
    tl_rate_or_fail([
        'google-ip:' . $ip => 20,
        'google-token:' . substr(hash('sha256', $token), 0, 16) => 10,
    ]);
    [$subject, $email, $fullName, $avatarUrl, $identityJson] = tl_google_identity(tl_fetch_supabase_user($token));
    $device = tl_sanitize_device($body['device'] ?? null);
    // Before the transaction: MySQL DDL implicitly commits (see h_login).
    tl_ensure_user_device_schema(tl_db(), tl_driver());
    tl_ensure_google_schema(tl_db(), tl_driver());
    $unusableHash = tl_hash_password(tl_opaque_token() . tl_opaque_token());
    [$user, $issued] = tl_tx(function (PDO $pdo) use ($subject, $email, $fullName, $avatarUrl, $identityJson, $clientType, $ip, $device, $unusableHash) {
        $now = tl_now();
        $record = q1($pdo, 'SELECT * FROM users WHERE google_subject = ?' . tl_for_update(), [$subject]);
        $event = 'login';
        $auditAction = 'auth.google_login';
        $auditDetail = 'Google login via Supabase';
        if ($record === null) {
            $byEmail = q1($pdo, 'SELECT * FROM users WHERE email = ?' . tl_for_update(), [$email]);
            if ($byEmail !== null) {
                if (!empty($byEmail['google_subject']) && $byEmail['google_subject'] !== $subject) {
                    throw errConflict('google_link_conflict',
                        'This email is already linked to a different Google account. Sign in with email and password.');
                }
                // Verified Google email == account email: link, keep the
                // existing password so email login keeps working.
                qExec($pdo, 'UPDATE users SET google_subject = ?, email_verified = 1,
                        avatar_url = COALESCE(?, avatar_url),
                        google_linked_at = COALESCE(google_linked_at, ?) WHERE id = ?',
                    [$subject, $avatarUrl, $now, $byEmail['id']]);
                $byEmail['google_subject'] = $subject;
                $byEmail['email_verified'] = 1;
                $record = $byEmail;
                $auditAction = 'auth.google_link';
                $auditDetail = 'Google account linked by verified email';
            } else {
                $settings = tl_settings($pdo);
                if (empty($settings['feature_flags']['registrations_open'])) {
                    throw errForbidden('registrations are currently closed by the administrator');
                }
                $record = [
                    'id' => tl_uuid(), 'email' => $email, 'full_name' => $fullName,
                    'role' => 'user', 'status' => 'active', 'email_verified' => 1,
                    'auth_provider' => 'google', 'password_hash' => $unusableHash,
                    'google_subject' => $subject, 'avatar_url' => $avatarUrl,
                    'google_linked_at' => $now, 'last_google_login_at' => $now,
                    'google_identity_json' => $identityJson, 'google_login_count' => 0, 'auth_version' => 0,
                    'subscription_tier' => 'free', 'subscription_expires_at' => null,
                    'created_at' => $now, 'last_login_at' => $now,
                ];
                qExec($pdo, 'INSERT INTO users (id, email, full_name, role, status, email_verified, auth_provider, password_hash, google_subject, avatar_url, google_linked_at, last_google_login_at, google_identity_json, google_login_count, auth_version, subscription_tier, subscription_expires_at, created_at, last_login_at)
                             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
                    [$record['id'], $email, $fullName, 'user', 'active', 1, 'google',
                     $unusableHash, $subject, $avatarUrl, $now, $now, $identityJson, 0, 0, 'free', null, $now, $now]);
                qExec($pdo, 'INSERT INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)',
                    [$record['id'], $now]);
                $event = 'register';
                $auditAction = 'auth.google_register';
                $auditDetail = 'Google registration via Supabase';
            }
        }
        if ($record['status'] === 'suspended') throw errForbidden('account suspended; contact support');
        qExec($pdo, 'UPDATE users SET last_login_at = ?, last_google_login_at = ?,
                avatar_url = COALESCE(?, avatar_url),
                google_identity_json = ?,
                google_login_count = COALESCE(google_login_count, 0) + 1,
                google_linked_at = COALESCE(google_linked_at, ?) WHERE id = ?',
            [$now, $now, $avatarUrl, $identityJson, $now, $record['id']]);
        $record['last_login_at'] = $now;
        $record['last_google_login_at'] = $now;
        if ($avatarUrl !== null) $record['avatar_url'] = $avatarUrl;
        tl_record_device($pdo, $record['id'], $event, tl_valid_ip($ip), $device);
        tl_audit($pdo, $record, $auditAction, 'user', $record['id'], $auditDetail);
        return [$record, tl_create_session($pdo, $record, $clientType)];
    });
    tl_session_response($user, tl_cookie_name_for_client($clientType), $issued);
}
/* ---------------- Admin Google login (single allowlisted Gmail) ----------------
   The admin panel completes Google OAuth against Supabase Auth (PKCE,
   full-page redirect back to /admin/) and sends the Supabase access
   token here. Identity comes only from Supabase /auth/v1/user, exactly
   like h_google(), but this endpoint NEVER creates or links a new
   account on its own: the verified Google email must equal the single
   allowlisted admin Gmail (config.php 'admin_google_email' may
   override; default is the owner's Gmail) AND map to the existing
   super_admin record with that email. Every other Google account,
   unverified email, non-Google provider, missing record, non-super
   role, subject mismatch or suspended record is refused 403
   admin_not_allowed with an audit entry and no session. The Supabase
   token is used once for verification, never stored or logged. */
function tl_admin_google_email(): string {
    return strtolower(trim((string)tl_cfg('admin_google_email', 'roventistechnologies@gmail.com')));
}
function tl_admin_google_denied(?string $email, string $reason, string $ip): ApiError {
    // Audit the attempt (actor email only, never the token). Audit
    // failure must not turn a refusal into a 500.
    try {
        tl_audit(tl_db(), ['id' => null, 'email' => $email],
            'auth.admin_google_denied', 'user', null,
            'Admin Google login denied: ' . $reason . ' (ip ' . $ip . ')');
    } catch (Throwable) { /* refusal stands */ }
    return new ApiError(403, 'admin_not_allowed', 'This Google account is not allowed for admin.');
}
/** POST /auth/admin-google {supabase_access_token, client_type} —
    admin-panel-only Google sign-in for the one allowlisted Gmail.
    Issues the normal admin-browser session (HttpOnly refresh cookie),
    identical to password admin login. */
function h_admin_google(): void {
    $body = tl_body();
    $clientType = tl_parse_client_type($body['client_type'] ?? 'admin-browser');
    if ($clientType !== 'admin-browser') {
        throw errBad('admin Google login is only available from the admin panel');
    }
    $token = trim((string)($body['supabase_access_token'] ?? ''));
    if ($token === '' || strlen($token) > 8192) throw errUnauth('Google sign-in could not be verified. Try again.');
    $ip = tl_client_ip();
    tl_rate_or_fail([
        'admin-google-ip:' . $ip => 10,
        'admin-google-token:' . substr(hash('sha256', $token), 0, 16) => 10,
    ]);
    $payload = tl_fetch_supabase_user($token); // 401 token rejected / 502 unreachable
    try {
        [$subject, $email, $fullName, $avatarUrl, $identityJson] = tl_google_identity($payload);
    } catch (ApiError $e) {
        // Non-Google provider or unverified email: same flat refusal as
        // a wrong account, so the endpoint reveals nothing extra.
        $rawEmail = strtolower(trim((string)($payload['email'] ?? '')));
        throw tl_admin_google_denied(tl_valid_email($rawEmail) ? $rawEmail : null, $e->errCode, $ip);
    }
    if (!hash_equals(tl_admin_google_email(), $email)) {
        throw tl_admin_google_denied($email, 'email_not_allowlisted', $ip);
    }
    $device = tl_sanitize_device($body['device'] ?? null);
    // Before the transaction: MySQL DDL implicitly commits (see h_login).
    tl_ensure_user_device_schema(tl_db(), tl_driver());
    tl_ensure_google_schema(tl_db(), tl_driver());
    try {
        [$user, $issued] = tl_tx(function (PDO $pdo) use ($subject, $email, $avatarUrl, $identityJson, $ip, $device) {
            $record = q1($pdo, 'SELECT * FROM users WHERE email = ?' . tl_for_update(), [$email]);
            if ($record === null) throw new ApiError(403, 'admin_not_allowed', 'missing_super_admin');
            if ($record['role'] !== 'super_admin') throw new ApiError(403, 'admin_not_allowed', 'not_super_admin');
            if ($record['status'] === 'suspended') throw new ApiError(403, 'admin_not_allowed', 'suspended');
            if (!empty($record['google_subject']) && $record['google_subject'] !== $subject) {
                throw new ApiError(403, 'admin_not_allowed', 'google_subject_mismatch');
            }
            $now = tl_now();
            qExec($pdo, 'UPDATE users SET google_subject = ?, email_verified = 1,
                    avatar_url = COALESCE(?, avatar_url),
                    google_linked_at = COALESCE(google_linked_at, ?),
                    last_login_at = ?, last_google_login_at = ?,
                    google_identity_json = ?,
                    google_login_count = COALESCE(google_login_count, 0) + 1
                    WHERE id = ?',
                [$subject, $avatarUrl, $now, $now, $now, $identityJson, $record['id']]);
            $record['google_subject'] = $subject;
            $record['email_verified'] = 1;
            $record['last_login_at'] = $now;
            $record['last_google_login_at'] = $now;
            if ($avatarUrl !== null) $record['avatar_url'] = $avatarUrl;
            tl_record_device($pdo, $record['id'], 'login', tl_valid_ip($ip), $device);
            tl_audit($pdo, $record, 'auth.admin_google_login', 'user', $record['id'],
                'Admin Google login via Supabase (allowlisted Gmail)');
            return [$record, tl_create_session($pdo, $record, 'admin-browser')];
        });
    } catch (ApiError $e) {
        if ($e->errCode === 'admin_not_allowed') {
            // Internal reason travels in the message slot only inside
            // this function; the client sees the flat refusal.
            throw tl_admin_google_denied($email, $e->getMessage(), $ip);
        }
        throw $e;
    }
    tl_session_response($user, TL_COOKIE_ADMIN, $issued);
}
/** POST /auth/session — local mode only (Firebase removed): profile sync for
    an already-authenticated server session; no new session is issued. */
function h_session_sync(): void {
    $body = tl_body();
    $clientType = tl_parse_client_type($body['client_type'] ?? null);
    tl_validate_client_origin($clientType);
    tl_rate_or_fail(['session-sync-ip:' . tl_client_ip() => 30]);
    $auth = tl_authenticate();
    tl_json([
        'token' => tl_issue_access_token($auth['user'], (string)$auth['claims']['sid']),
        'user' => tl_public_user($auth['user']),
        'expires_in' => TL_ACCESS_TTL,
        'local_dev_auth' => true,
    ]);
}
function h_refresh(): void {
    $body = tl_body();
    $bodyToken = isset($body['refresh_token']) && is_string($body['refresh_token']) && trim($body['refresh_token']) !== ''
        ? trim($body['refresh_token']) : null;
    $cookieName = null;
    if ($bodyToken !== null) {
        $presented = $bodyToken;
    } else {
        $sel = tl_select_cookie();
        if ($sel['ambiguous']) throw tl_ambiguous_cookie();
        if ($sel['name'] === null || $sel['value'] === null) throw errUnauth('missing refresh token');
        $presented = $sel['value'];
        $cookieName = $sel['name'];
        tl_check_csrf();
    }
    $ip = tl_client_ip();
    $presentedHash = tl_hash_token($presented);
    tl_rate_or_fail(["refresh-ip:$ip" => 30, 'refresh-token:' . substr($presentedHash, 0, 16) => 30]);

    $outcome = tl_tx(function (PDO $pdo) use ($presentedHash) {
        // Grace: immediately-previous token within 10s of rotation = conflict.
        $prev = q1($pdo, 'SELECT s.* FROM sessions s JOIN session_previous_hashes p ON p.session_id = s.id WHERE p.refresh_hash = ?', [$presentedHash]);
        if ($prev !== null) {
            $withinGrace = $prev['last_rotated_at'] !== null
                && (tl_now() - (int)$prev['last_rotated_at']) <= TL_REFRESH_GRACE
                && $prev['revoked_at'] === null && (int)$prev['expires_at'] > tl_now();
            if ($withinGrace) return ['kind' => 'conflict'];
            // Reuse after grace: revoke the whole session.
            if ($prev['revoked_at'] === null) {
                qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE id = ?', [tl_now(), $prev['id']]);
                $actor = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$prev['user_id']]);
                tl_audit($pdo, $actor, 'auth.refresh_reuse', 'session', $prev['user_id'],
                    'rotated refresh token presented again; session revoked');
            }
            return ['kind' => 'invalid'];
        }
        $session = q1($pdo, 'SELECT * FROM sessions WHERE refresh_hash = ?' . tl_for_update(), [$presentedHash]);
        if ($session === null) return ['kind' => 'invalid'];
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$session['user_id']]);
        if ($user === null || $session['revoked_at'] !== null || (int)$session['expires_at'] <= tl_now()
            || (int)$session['auth_version'] !== (int)$user['auth_version'] || $user['status'] === 'suspended') {
            if ($session['revoked_at'] === null) {
                qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE id = ?', [tl_now(), $session['id']]);
            }
            return ['kind' => 'invalid'];
        }
        $newToken = tl_opaque_token();
        $now = tl_now();
        qExec($pdo, 'INSERT INTO session_previous_hashes (session_id, refresh_hash) VALUES (?, ?)',
            [$session['id'], $session['refresh_hash']]);
        qExec($pdo, 'UPDATE sessions SET refresh_hash = ?, last_rotated_at = ?, last_used_at = ? WHERE id = ?',
            [tl_hash_token($newToken), $now, $now, $session['id']]);
        return ['kind' => 'rotated', 'user' => $user, 'client_type' => $session['client_type'],
                'issued' => ['session_id' => $session['id'], 'refresh_token' => $newToken, 'expires_at' => (int)$session['expires_at']]];
    });
    if ($outcome['kind'] === 'conflict') {
        throw errConflict('refresh_conflict', 'refresh token was just rotated; retry with the current token');
    }
    if ($outcome['kind'] === 'invalid') {
        if ($cookieName !== null) tl_set_refresh_cookie($cookieName, '', 0);
        throw errUnauth('invalid or expired refresh token');
    }
    $remaining = max(0, min(TL_SESSION_TTL, $outcome['issued']['expires_at'] - tl_now()));
    $deliveryCookie = $cookieName ?? tl_cookie_name_for_client($outcome['client_type']);
    tl_session_response($outcome['user'], $deliveryCookie, $outcome['issued'], $remaining);
}
function h_logout(): void {
    tl_rate_or_fail(['logout-ip:' . tl_client_ip() => 30]);
    $body = tl_body();
    $bodyToken = isset($body['refresh_token']) && is_string($body['refresh_token']) && trim($body['refresh_token']) !== ''
        ? trim($body['refresh_token']) : null;
    $sel = tl_select_cookie();
    if ($sel['any']) tl_check_csrf();
    if ($sel['ambiguous']) throw tl_ambiguous_cookie();
    $clearName = $sel['name'] ?? TL_COOKIE_DESKTOP;
    $sessionId = null;
    $token = tl_bearer();
    if ($token !== null) {
        $claims = tl_verify_access_token($token);
        if ($claims !== null) $sessionId = (string)$claims['sid'];
    }
    $presented = $bodyToken ?? $sel['value'];
    $presentedHash = $presented !== null ? tl_hash_token($presented) : null;
    tl_tx(function (PDO $pdo) use ($sessionId, $presentedHash) {
        if ($sessionId !== null) {
            qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL', [tl_now(), $sessionId]);
        }
        if ($presentedHash !== null) {
            qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE refresh_hash = ? AND revoked_at IS NULL', [tl_now(), $presentedHash]);
            qExec($pdo, 'UPDATE sessions SET revoked_at = ? WHERE revoked_at IS NULL AND id IN (SELECT session_id FROM session_previous_hashes WHERE refresh_hash = ?)',
                [tl_now(), $presentedHash]);
        }
    });
    tl_set_refresh_cookie($clearName, '', 0);
    tl_json(['ok' => true]);
}
function tl_user_for_refresh(PDO $pdo, string $presentedHash): ?array {
    $session = q1($pdo, 'SELECT * FROM sessions WHERE refresh_hash = ?', [$presentedHash]);
    if ($session === null || $session['revoked_at'] !== null || (int)$session['expires_at'] <= tl_now()) return null;
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$session['user_id']]);
    if ($user === null || (int)$session['auth_version'] !== (int)$user['auth_version']) return null;
    return $user;
}
function h_logout_all(): void {
    tl_rate_or_fail(['logout-all-ip:' . tl_client_ip() => 30]);
    $body = tl_body();
    $bodyToken = isset($body['refresh_token']) && is_string($body['refresh_token']) && trim($body['refresh_token']) !== ''
        ? trim($body['refresh_token']) : null;
    $sel = tl_select_cookie();
    if ($sel['ambiguous']) throw tl_ambiguous_cookie();
    $clearName = $sel['name'] ?? TL_COOKIE_DESKTOP;
    $identified = null;
    $accessError = null;
    if (tl_bearer() !== null) {
        try { $identified = tl_authenticate()['user']; }
        catch (ApiError $e) { $accessError = $e; }
    }
    $pdo = tl_db();
    if ($identified === null && $bodyToken !== null) {
        $identified = tl_user_for_refresh($pdo, tl_hash_token($bodyToken));
    }
    if ($identified === null && $bodyToken === null && $sel['any']) {
        tl_check_csrf();
        if ($sel['value'] !== null) $identified = tl_user_for_refresh($pdo, tl_hash_token($sel['value']));
    }
    if ($identified === null) {
        throw $accessError ?? errUnauth('missing or invalid session credentials');
    }
    tl_tx(function (PDO $pdo) use ($identified) {
        tl_revoke_user_sessions($pdo, $identified['id']);
        tl_audit($pdo, $identified, 'auth.logout_all', 'user', $identified['id'], 'all sessions revoked');
    });
    tl_set_refresh_cookie($clearName, '', 0);
    tl_json(['ok' => true]);
}
function h_forgot_password(): void {
    $body = tl_body();
    $email = strtolower(trim((string)($body['email'] ?? '')));
    $ip = tl_client_ip();
    tl_rate_or_fail([
        'forgot:' . tl_account_key($email) . ":$ip" => 5,
        'forgot-account:' . tl_account_key($email) => 15,
        "forgot-ip:$ip" => 20,
    ]);
    // Generic response always. InfinityFree mail() is disabled/unreliable, so
    // no email is sent and the token is never returned or logged; a super
    // admin can reset via POST /admin/users/{id}/reset-password instead.
    // The hashed token is still stored (30 min) so a future mailer can use it.
    if (tl_valid_email($email)) {
        $token = tl_opaque_token();
        tl_tx(function (PDO $pdo) use ($email, $token) {
            $user = q1($pdo, "SELECT * FROM users WHERE email = ? AND auth_provider = 'local' AND status = 'active' AND password_hash IS NOT NULL", [$email]);
            if ($user === null) return;
            qExec($pdo, 'UPDATE password_resets SET used_at = ? WHERE user_id = ? AND used_at IS NULL', [tl_now(), $user['id']]);
            qExec($pdo, 'INSERT INTO password_resets (id, user_id, token_hash, expires_at, used_at, created_at) VALUES (?, ?, ?, ?, NULL, ?)',
                [tl_uuid(), $user['id'], tl_hash_token($token), tl_now() + 1800, tl_now()]);
            tl_audit($pdo, $user, 'auth.password_reset_requested', 'user', $user['id'], 'password reset token issued');
        });
    }
    tl_json(['message' => 'If an account exists for this email, password-reset instructions will be sent.']);
}
function h_reset_password(): void {
    $body = tl_body();
    $tokenHash = tl_hash_token(trim((string)($body['token'] ?? '')));
    $newPassword = (string)($body['new_password'] ?? '');
    tl_rate_or_fail(['reset-token:' . substr($tokenHash, 0, 16) => 10, 'reset-ip:' . tl_client_ip() => 30]);
    $pdo = tl_db();
    $reset = q1($pdo, 'SELECT * FROM password_resets WHERE token_hash = ?', [$tokenHash]);
    $valid = $reset !== null && $reset['used_at'] === null && (int)$reset['expires_at'] > tl_now()
        && q1($pdo, "SELECT id FROM users WHERE id = ? AND status = 'active' AND auth_provider = 'local'", [$reset['user_id']]) !== null;
    if (!$valid) throw errBad('reset link is invalid or has expired');
    $issues = tl_password_issues($newPassword);
    if ($issues) throw errBad('password needs ' . implode(', ', $issues));
    $newHash = tl_hash_password($newPassword);
    $done = tl_tx(function (PDO $pdo) use ($tokenHash, $newHash) {
        $reset = q1($pdo, 'SELECT * FROM password_resets WHERE token_hash = ?' . tl_for_update(), [$tokenHash]);
        if ($reset === null || $reset['used_at'] !== null || (int)$reset['expires_at'] <= tl_now()) return false;
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$reset['user_id']]);
        if ($user === null || $user['status'] !== 'active' || $user['auth_provider'] !== 'local') return false;
        qExec($pdo, 'UPDATE password_resets SET used_at = ? WHERE user_id = ? AND used_at IS NULL', [tl_now(), $user['id']]);
        qExec($pdo, 'UPDATE users SET password_hash = ?, auth_version = auth_version + 1 WHERE id = ?', [$newHash, $user['id']]);
        tl_revoke_user_sessions($pdo, $user['id']);
        tl_audit($pdo, $user, 'auth.password_reset', 'user', $user['id'], 'password reset via token; all sessions revoked');
        return true;
    });
    if (!$done) throw errBad('reset link is invalid or has expired');
    $sel = null;
    try { $sel = tl_select_cookie(); } catch (ApiError) { $sel = null; }
    tl_set_refresh_cookie($sel['name'] ?? TL_COOKIE_DESKTOP, '', 0);
    tl_json(['message' => 'Password reset. Sign in with your new password.']);
}
function h_me(): void {
    $auth = tl_authenticate();
    tl_json(['user' => tl_public_user($auth['user'])]);
}
function h_update_me(): void {
    $auth = tl_authenticate();
    $body = tl_body();
    $fullName = trim((string)($body['full_name'] ?? ''));
    if (strlen($fullName) < 2 || strlen($fullName) > 120) throw errBad('full name is required');
    $updated = tl_tx(function (PDO $pdo) use ($auth, $fullName) {
        tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        qExec($pdo, 'UPDATE users SET full_name = ? WHERE id = ?', [$fullName, $auth['user']['id']]);
        return q1($pdo, 'SELECT * FROM users WHERE id = ?', [$auth['user']['id']]);
    });
    tl_json(['user' => tl_public_user($updated)]);
}
function h_change_password(): void {
    $auth = tl_authenticate();
    $body = tl_body();
    $current = (string)($body['current_password'] ?? '');
    $new = (string)($body['new_password'] ?? '');
    tl_rate_or_fail([
        'change-password:' . $auth['user']['id'] => 10,
        'change-password-account:' . $auth['user']['id'] => 20,
        'change-password-ip:' . tl_client_ip() => 30,
    ]);
    $issues = tl_password_issues($new);
    if ($issues) throw errBad('password needs ' . implode(', ', $issues));
    $expectedHash = $auth['user']['password_hash'];
    if (empty($expectedHash) || !password_verify($current, $expectedHash)) {
        throw errUnauth('current password is incorrect');
    }
    $newHash = tl_hash_password($new);
    tl_tx(function (PDO $pdo) use ($auth, $expectedHash, $newHash) {
        $record = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$auth['user']['id']]);
        if ($record === null) throw errNotFound('user');
        if ($record['password_hash'] !== $expectedHash) throw errUnauth('current password is incorrect');
        qExec($pdo, 'UPDATE users SET password_hash = ?, auth_version = auth_version + 1 WHERE id = ?', [$newHash, $record['id']]);
        tl_revoke_user_sessions($pdo, $record['id']);
        tl_audit($pdo, $record, 'auth.password_changed', 'user', $record['id'], 'password changed; all sessions revoked');
    });
    $sel = null;
    try { $sel = tl_select_cookie(); } catch (ApiError) { $sel = null; }
    tl_set_refresh_cookie($sel['name'] ?? TL_COOKIE_DESKTOP, '', 0);
    tl_json(['message' => 'Password changed. Sign in with your new password.']);
}

/* ---------------- catalogue / dashboard ---------------- */
function tl_product_order_sql(): string {
    $desc = ($_GET['dir'] ?? '') === 'desc' ? ' DESC' : ' ASC';
    return match ($_GET['sort'] ?? '') {
        'amount' => 'simulated_usdt_amount' . $desc,
        // demo_credit_cost is synced to the 90-day price, so cost sort
        // is 90-day-price sort.
        'cost' => 'demo_credit_cost' . $desc,
        'name' => 'name' . $desc,
        default => 'sort_order' . $desc,
    };
}
function h_products(): void {
    tl_authenticate();
    $pdo = tl_db();
    tl_ensure_product_duration_schema($pdo, tl_driver());
    $where = ['p.active = 1', 'n.enabled = 1'];
    $params = [];
    if (!empty($_GET['network'])) { $where[] = 'p.network = ?'; $params[] = (string)$_GET['network']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(p.name LIKE ? ESCAPE '!' OR p.network LIKE ? ESCAPE '!' OR p.description LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search); }
    $from = 'FROM products p JOIN networks n ON n.id = p.network WHERE ' . implode(' AND ', $where);
    $total = qCount($pdo, "SELECT COUNT(*) $from", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT p.* $from ORDER BY " . tl_product_order_sql() . ' LIMIT ? OFFSET ?', [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_fmt_product', $rows), $total));
}
function h_networks(): void {
    tl_authenticate();
    $rows = qAll(tl_db(), 'SELECT * FROM networks');
    $order = ['trc20' => 0, 'erc20' => 1, 'bep20' => 2];
    usort($rows, fn($a, $b) => ($order[$a['id']] ?? 9) <=> ($order[$b['id']] ?? 9));
    tl_json(['items' => array_map('tl_fmt_network', $rows)]);
}
function h_announcements(): void {
    tl_authenticate();
    tl_json(['items' => array_map('tl_fmt_announcement', tl_live_announcements())]);
}
/** Public (no auth): live announcements for the landing banner. Same
    active + schedule-window filter as the signed-in list, newest first. */
function h_public_announcements(): void {
    tl_json(['items' => array_map('tl_fmt_announcement', tl_live_announcements())]);
}
function tl_live_announcements(): array {
    tl_ensure_announcement_schema(tl_db(), tl_driver());
    $now = tl_now();
    return qAll(tl_db(),
        'SELECT * FROM announcements
          WHERE active = 1
            AND (starts_at IS NULL OR starts_at <= ?)
            AND (ends_at IS NULL OR ends_at > ?)
          ORDER BY created_at DESC, updated_at DESC', [$now, $now]);
}
function h_dashboard(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    $pdo = tl_db();
    $runs = qAll($pdo, 'SELECT * FROM runs WHERE user_id = ? ORDER BY created_at DESC', [$user['id']]);
    $volume = 0.0;
    foreach ($runs as $r) $volume += (float)$r['simulated_usdt_amount'];
    $breakdown = [];
    foreach (['trc20', 'erc20', 'bep20'] as $network) {
        $subset = array_filter($runs, fn($r) => $r['network'] === $network);
        $breakdown[] = [
            'network' => $network, 'runs' => count($subset),
            'simulated_volume' => array_sum(array_map(fn($r) => (float)$r['simulated_usdt_amount'], $subset)) + 0.0,
        ];
    }
    $range = (string)($_GET['range'] ?? 'daily');
    [$days, $bucketDays] = match ($range) { 'weekly' => [49, 7], 'monthly' => [180, 30], default => [14, 1] };
    $activity = [];
    $buckets = intdiv($days, $bucketDays);
    for ($i = $buckets - 1; $i >= 0; $i--) {
        $start = tl_now() - ($i + 1) * $bucketDays * 86400;
        $end = tl_now() - $i * $bucketDays * 86400;
        $subset = array_filter($runs, fn($r) => (int)$r['created_at'] >= $start && (int)$r['created_at'] < $end);
        $activity[] = [
            'date' => gmdate('Y-m-d', $start), 'runs' => count($subset),
            'simulated_volume' => array_sum(array_map(fn($r) => (float)$r['simulated_usdt_amount'], $subset)) + 0.0,
        ];
    }
    $wallet = tl_wallet($pdo, $user['id']);
    tl_json([
        'demo_credit_balance' => $wallet['demo_credit_balance'],
        'total_simulation_runs' => count($runs),
        'total_simulated_usdt_volume' => $volume + 0.0,
        'account_status' => $user['status'],
        'subscription_tier' => tl_effective_tier($user),
        'network_breakdown' => $breakdown,
        'activity' => $activity,
        'recent_simulations' => array_map('tl_fmt_run', array_slice($runs, 0, 8)),
    ]);
}

/* ---------------- runs / wallet ---------------- */
function h_run_simulation(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    $body = tl_body();
    $productId = (string)($body['product_id'] ?? '');
    tl_maintenance_block(tl_db(), $user);
    $key = tl_header('idempotency-key');
    if ($key === null || strlen($key) > 128) throw errBad('Idempotency-Key header is required for runs');
    // Duration pricing: optional, defaults to 90 (old software sends
    // nothing). The price is always picked server-side from the product
    // row below — a client-sent price is never read.
    $durationDays = isset($body['duration_days'])
        ? tl_int_input($body['duration_days'], 'duration_days') : 90;
    if (!in_array($durationDays, [90, 180], true)) {
        throw errBad('duration_days must be 90 or 180');
    }
    // Before the transaction: MySQL ALTER implicitly commits.
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    // Buy response wallet carries network_holdings (v0.1.45).
    tl_ensure_transfer_schema(tl_db(), tl_driver());
    $fingerprint = hash('sha256', "simulation:$productId:$durationDays");
    $response = tl_tx(function (PDO $pdo) use ($auth, $user, $productId, $durationDays, $key, $fingerprint) {
        $user = tl_revalidate($pdo, $user, (string)$auth['claims']['sid'], null);
        $replay = tl_idempotent_replay($pdo, 'simulation', $key, $user['id'], $fingerprint);
        if ($replay !== null) return $replay;
        $settings = tl_settings($pdo);
        if (empty($settings['feature_flags']['simulator_enabled']) && !in_array($user['role'], ['admin', 'super_admin'], true)) {
            throw errForbidden('currently disabled by the administrator');
        }
        $product = q1($pdo, 'SELECT * FROM products WHERE id = ? AND active = 1', [$productId]);
        if ($product === null) throw errNotFound('active product');
        $network = q1($pdo, 'SELECT * FROM networks WHERE id = ?', [$product['network']]);
        if ($network === null || !(int)$network['enabled']) {
            throw errForbidden("network {$product['network']} is currently disabled");
        }
        $runId = tl_uuid();
        // Server-side price snapshot for the chosen duration; this exact
        // amount is debited, stored on the run, and refunded on reject.
        $price = tl_product_price_for_duration($product, $durationDays);
        // Atomic: deduct + ledger inside this transaction; 402 rolls back.
        tl_apply_credit_delta($pdo, $user['id'], -$price, 'simulation_spend',
            "Local: {$product['name']} ($durationDays days, fictional credits)", $runId, $user['id']);
        $run = [
            'id' => $runId, 'reference' => tl_reference('TL'), 'user_id' => $user['id'],
            'product_id' => $product['id'], 'product_name' => $product['name'],
            'network' => $product['network'],
            'simulated_usdt_amount' => (float)$product['simulated_usdt_amount'],
            'demo_credits_spent' => $price,
            'duration_days' => $durationDays,
            // Buying creates a PENDING order: credits above are held
            // (debited) until an admin completes or rejects it (reject
            // refunds via the ledger). Fictional, in-app only.
            'status' => 'pending',
            'steps_json' => json_encode(tl_pending_order_steps($price, $durationDays)),
            'created_at' => tl_now(),
        ];
        qExec($pdo, 'INSERT INTO runs (id, reference, user_id, product_id, product_name, network, simulated_usdt_amount, demo_credits_spent, duration_days, status, steps_json, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
            [$run['id'], $run['reference'], $run['user_id'], $run['product_id'], $run['product_name'],
             $run['network'], $run['simulated_usdt_amount'], $run['demo_credits_spent'], $run['duration_days'],
             $run['status'], $run['steps_json'], $run['created_at']]);
        $amountStr = rtrim(rtrim(number_format((float)$product['simulated_usdt_amount'], 2, '.', ''), '0'), '.');
        tl_notify($pdo, $user['id'], 'Order pending',
            "{$product['name']} — $amountStr USDT, $durationDays days (fictional, in-app only). Reference {$run['reference']}. $price credits are held until an administrator completes or rejects this order; nothing is sent to any external wallet.", 'info');
        $response = ['run' => tl_fmt_run($run), 'wallet' => tl_wallet($pdo, $user['id'])];
        tl_record_idempotency($pdo, 'simulation', $key, $user['id'], $fingerprint, $response);
        return $response;
    });
    tl_json($response);
}
function tl_runs_query(PDO $pdo, ?string $userId): array {
    $where = [];
    $params = [];
    if ($userId !== null) { $where[] = 'user_id = ?'; $params[] = $userId; }
    if (!empty($_GET['network'])) { $where[] = 'network = ?'; $params[] = (string)$_GET['network']; }
    if (!empty($_GET['status'])) { $where[] = 'status = ?'; $params[] = (string)$_GET['status']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(reference LIKE ? ESCAPE '!' OR product_name LIKE ? ESCAPE '!' OR network LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search); }
    if (!empty($_GET['from']) && ($ts = strtotime((string)$_GET['from'] . ' UTC')) !== false) { $where[] = 'created_at >= ?'; $params[] = $ts; }
    if (!empty($_GET['to']) && ($ts = strtotime((string)$_GET['to'] . ' UTC')) !== false) { $where[] = 'created_at < ?'; $params[] = $ts + 86400; }
    $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
    $dir = ($_GET['dir'] ?? '') === 'asc' ? 'ASC' : 'DESC';
    $order = match ($_GET['sort'] ?? '') {
        'amount' => "simulated_usdt_amount $dir",
        'cost' => "demo_credits_spent $dir",
        default => "created_at $dir",
    };
    $total = qCount($pdo, "SELECT COUNT(*) FROM runs$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM runs$whereSql ORDER BY $order LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    return tl_paginate(array_map('tl_fmt_run', $rows), $total);
}
function h_simulations(): void {
    $auth = tl_authenticate();
    tl_json(tl_runs_query(tl_db(), $auth['user']['id']));
}
function h_testnet_records(): void {
    $auth = tl_authenticate();
    $rows = qAll(tl_db(), 'SELECT * FROM testnet_records WHERE user_id = ? ORDER BY created_at DESC', [$auth['user']['id']]);
    tl_json(['items' => array_map('tl_fmt_testnet', $rows)]);
}
function h_wallet(): void {
    $auth = tl_authenticate();
    tl_ensure_transfer_schema(tl_db(), tl_driver());
    tl_json(['wallet' => tl_wallet(tl_db(), $auth['user']['id'])]);
}

/* ---------------- transfers (v0.1.45, in-app F USDT only) ----------------
   Holding transfers move derived network holdings (completed orders
   minus sent plus received — see tl_network_holdings); balance
   transfers move whole USDT (credits) through the ledger. Nothing
   moves on any blockchain; references are internal, never tx hashes. */

/** Receiver by email, case-insensitive. Allowlisted columns only. */
function tl_transfer_receiver(PDO $pdo, string $email): ?array {
    return q1($pdo,
        'SELECT id, email, full_name, status FROM users WHERE LOWER(email) = LOWER(?)',
        [$email]);
}
function h_transfer_lookup(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    // Enumeration throttle: per-account and per-IP.
    tl_rate_or_fail([
        'transfer-lookup:' . $user['id'] => 20,
        'transfer-lookup-ip:' . tl_client_ip() => 60,
    ]);
    $body = tl_body();
    $email = $body['email'] ?? null;
    if (!is_string($email) || trim($email) === '') throw errBad('email is required');
    $email = trim($email);
    if (strtolower($email) === strtolower((string)$user['email'])) {
        throw new ApiError(422, 'self_transfer', 'you cannot transfer to yourself');
    }
    $receiver = tl_transfer_receiver(tl_db(), $email);
    if ($receiver === null) {
        throw new ApiError(404, 'receiver_not_found', 'no account found for that email');
    }
    if ($receiver['id'] === $user['id']) {
        throw new ApiError(422, 'self_transfer', 'you cannot transfer to yourself');
    }
    // Display name + canonical email only; status/role/etc never leak.
    tl_json(['found' => true, 'display_name' => $receiver['full_name'], 'email' => $receiver['email']]);
}
function h_transfer_send(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    tl_maintenance_block(tl_db(), $user);
    $key = tl_idempotency_key_required();
    $body = tl_body();
    $receiverEmail = $body['receiver_email'] ?? null;
    if (!is_string($receiverEmail) || trim($receiverEmail) === '') {
        throw errBad('receiver_email is required');
    }
    $receiverEmail = trim($receiverEmail);
    $amountRaw = $body['amount'] ?? null;
    if (!is_int($amountRaw) && !is_float($amountRaw)) throw errBad('amount must be a number');
    $amount = (float)$amountRaw;
    if (!is_finite($amount) || $amount <= 0) throw errBad('amount must be greater than 0');
    if ($amount > 10000000) throw errBad('amount is too large');
    $cents = (int)round($amount * 100);
    if (abs($amount * 100 - $cents) > 0.000001) {
        throw errBad('amount must have at most 2 decimal places');
    }
    if ($cents < 100) throw errBad('amount must be at least 1');
    $source = $body['source'] ?? null;
    if (!in_array($source, ['holding', 'balance'], true)) {
        throw errBad('source must be holding or balance');
    }
    $network = null;
    if ($source === 'holding') {
        $rawNetwork = $body['network'] ?? null;
        if (!is_string($rawNetwork) || trim($rawNetwork) === '') {
            throw errBad('network is required for holding transfers');
        }
        $network = strtolower(trim($rawNetwork));
        if (!preg_match('/^[a-z0-9][a-z0-9_-]{0,9}$/', $network)) {
            throw errBad('network is invalid');
        }
    } elseif ($cents % 100 !== 0) {
        // Balance is whole USDT (credits); a sent network is ignored.
        throw errBad('balance transfers must be a whole number');
    }
    tl_rate_or_fail(['transfer-send:' . $user['id'] => 30]);
    // Before the transaction: MySQL CREATE implicitly commits.
    tl_ensure_transfer_schema(tl_db(), tl_driver());
    if (tl_driver() === 'mysql') {
        // READ COMMITTED for this transaction only: after waiting on
        // the wallet row locks below, plain SELECTs (idempotency
        // replay, holdings/daily aggregates, receiver status) must see
        // the latest committed state, not a REPEATABLE READ snapshot
        // taken before the lock wait — otherwise two concurrent sends
        // could both pass the holdings check on stale data.
        tl_db()->exec('SET TRANSACTION ISOLATION LEVEL READ COMMITTED');
    }
    $fingerprint = hash('sha256',
        'transfer:' . strtolower($receiverEmail) . ":$cents:$source:" . ($network ?? ''));
    $response = tl_tx(function (PDO $pdo) use ($auth, $user, $key, $fingerprint, $receiverEmail, $cents, $source, $network) {
        // Fast-path replay first (also covers a receiver deleted since
        // the original send); re-checked after the wallet locks below
        // for the concurrent-duplicate race.
        $replay = tl_idempotent_replay($pdo, 'transfer', $key, $user['id'], $fingerprint);
        if ($replay !== null) return $replay;
        $receiver = tl_transfer_receiver($pdo, $receiverEmail);
        if ($receiver === null) {
            throw new ApiError(404, 'receiver_not_found', 'no account found for that email');
        }
        if ($receiver['id'] === $user['id']) {
            throw new ApiError(422, 'self_transfer', 'you cannot transfer to yourself');
        }
        // Lock both wallet rows in user_id order (deadlock-free against
        // opposite-direction transfers on MySQL; SQLite already holds
        // the write lock). Missing wallet rows are created first.
        $ids = [$user['id'], $receiver['id']];
        sort($ids, SORT_STRING);
        $insertIgnore = tl_driver() === 'mysql'
            ? 'INSERT IGNORE INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)'
            : 'INSERT OR IGNORE INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)';
        foreach ($ids as $id) qExec($pdo, $insertIgnore, [$id, tl_now()]);
        $wallets = [];
        foreach (qAll($pdo,
            'SELECT * FROM wallets WHERE user_id IN (?, ?) ORDER BY user_id' . tl_for_update(),
            $ids) as $row) {
            $wallets[$row['user_id']] = $row;
        }
        // Replay re-check after the locks: a concurrent duplicate that
        // committed while this request waited on the wallet rows
        // replays instead of double-debiting.
        $replay = tl_idempotent_replay($pdo, 'transfer', $key, $user['id'], $fingerprint);
        if ($replay !== null) return $replay;
        $sender = tl_revalidate($pdo, $user, (string)$auth['claims']['sid'], null);
        // Re-read the receiver under the locks (status may have changed).
        $receiver = tl_transfer_receiver($pdo, $receiverEmail);
        if ($receiver === null) {
            throw new ApiError(404, 'receiver_not_found', 'no account found for that email');
        }
        if ($receiver['status'] !== 'active') {
            throw new ApiError(422, 'receiver_unavailable', 'that account cannot receive transfers right now');
        }
        // Daily sent cap: 100,000 across both sources, UTC day.
        $dayStart = intdiv(tl_now(), 86400) * 86400;
        $sentToday = q1($pdo,
            "SELECT COALESCE(SUM(amount), 0) AS total FROM transfers
              WHERE sender_id = ? AND status = 'completed' AND created_at >= ?",
            [$sender['id'], $dayStart]);
        if ((int)round((float)$sentToday['total'] * 100) + $cents > 100000 * 100) {
            throw new ApiError(422, 'daily_limit',
                'daily transfer limit of 100,000 USDT (credits) reached');
        }
        $amountFloat = (float)($cents / 100);
        $amountStr = tl_amount_str($amountFloat);
        if ($source === 'holding') {
            $availableCents = 0;
            foreach (tl_network_holdings($pdo, $sender['id']) as $holding) {
                if ($holding['network'] === $network) {
                    $availableCents = (int)round($holding['amount'] * 100);
                    break;
                }
            }
            if ($cents > $availableCents) {
                throw new ApiError(422, 'insufficient_holding',
                    'insufficient ' . strtoupper((string)$network) . ' holding: available '
                    . tl_amount_str((float)($availableCents / 100)) . ' USDT');
            }
        } else {
            $balance = (int)($wallets[$sender['id']]['demo_credit_balance'] ?? 0);
            if ($cents > $balance * 100) {
                throw new ApiError(422, 'insufficient_balance',
                    "insufficient balance: available $balance USDT (credits)");
            }
        }
        $transfer = [
            'id' => tl_uuid(), 'reference' => tl_reference('TRF'),
            'sender_id' => $sender['id'], 'receiver_id' => $receiver['id'],
            'amount' => $amountFloat, 'source' => $source, 'network' => $network,
            'status' => 'completed', 'created_at' => tl_now(),
        ];
        qExec($pdo,
            'INSERT INTO transfers (id, reference, sender_id, receiver_id, amount, source, network, status, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
            [$transfer['id'], $transfer['reference'], $transfer['sender_id'],
             $transfer['receiver_id'], number_format($amountFloat, 2, '.', ''),
             $source, $network, 'completed', $transfer['created_at']]);
        if ($source === 'balance') {
            $whole = intdiv($cents, 100);
            // Pre-checked above under the wallet lock, so the 402 inside
            // tl_apply_credit_delta cannot fire here; the contract error
            // for this endpoint is 422 insufficient_balance.
            tl_apply_credit_delta($pdo, $sender['id'], -$whole, 'transfer_sent',
                "USDT sent to {$receiver['email']} (in-app F balance transfer, {$transfer['reference']})",
                $transfer['id'], $sender['id']);
            tl_apply_credit_delta($pdo, $receiver['id'], $whole, 'transfer_received',
                "USDT received from {$sender['email']} (in-app F balance transfer, {$transfer['reference']})",
                $transfer['id'], $sender['id']);
        }
        $label = $source === 'holding'
            ? strtoupper((string)$network) . ' holding' : 'credits balance';
        tl_notify($pdo, $sender['id'], 'USDT sent',
            "You sent $amountStr USDT ($label) to {$receiver['full_name']} ({$receiver['email']}) in-app. Reference {$transfer['reference']}. F in-app transfer only — nothing moved on any blockchain.",
            'info');
        tl_notify($pdo, $receiver['id'], 'USDT received',
            "You received $amountStr USDT ($label) from {$sender['full_name']} ({$sender['email']}) in-app. Reference {$transfer['reference']}. F in-app transfer only — nothing moved on any blockchain.",
            'info');
        tl_audit($pdo, $sender, 'transfer.send', 'transfer', $transfer['id'],
            "sent $amountStr USDT source=$source network=" . ($network ?? '-')
            . " to {$receiver['email']} ref={$transfer['reference']}");
        $response = [
            'transfer' => [
                'id' => $transfer['id'], 'reference' => $transfer['reference'],
                'sender_id' => $transfer['sender_id'], 'receiver_id' => $transfer['receiver_id'],
                'receiver_email' => $receiver['email'], 'receiver_name' => $receiver['full_name'],
                'amount' => $amountFloat, 'source' => $source, 'network' => $network,
                'status' => 'completed', 'created_at' => tl_iso($transfer['created_at']),
            ],
            'wallet' => tl_wallet($pdo, $sender['id']),
        ];
        tl_record_idempotency($pdo, 'transfer', $key, $sender['id'], $fingerprint, $response);
        return $response;
    });
    tl_json($response);
}
function h_transfers(): void {
    $auth = tl_authenticate();
    $me = $auth['user']['id'];
    $pdo = tl_db();
    tl_ensure_transfer_schema($pdo, tl_driver());
    $total = qCount($pdo,
        'SELECT COUNT(*) FROM transfers WHERE sender_id = ? OR receiver_id = ?',
        [$me, $me]);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo,
        'SELECT t.*, su.full_name AS sender_name, su.email AS sender_email,
                ru.full_name AS receiver_name, ru.email AS receiver_email
           FROM transfers t
           LEFT JOIN users su ON su.id = t.sender_id
           LEFT JOIN users ru ON ru.id = t.receiver_id
          WHERE t.sender_id = ? OR t.receiver_id = ?
          ORDER BY t.created_at DESC, t.id DESC LIMIT ? OFFSET ?',
        [$me, $me, $limit, $offset]);
    tl_json(tl_paginate(array_map(fn($r) => tl_fmt_transfer($r, $me), $rows), $total));
}
function h_ledger(): void {
    $auth = tl_authenticate();
    $pdo = tl_db();
    $where = ['user_id = ?'];
    $params = [$auth['user']['id']];
    if (!empty($_GET['status'])) { $where[] = 'entry_type = ?'; $params[] = (string)$_GET['status']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(entry_type LIKE ? ESCAPE '!' OR reason LIKE ? ESCAPE '!')"; array_push($params, $search, $search); }
    $whereSql = ' WHERE ' . implode(' AND ', $where);
    $dir = ($_GET['dir'] ?? '') === 'asc' ? 'ASC' : 'DESC';
    $total = qCount($pdo, "SELECT COUNT(*) FROM ledger$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM ledger$whereSql ORDER BY created_at $dir LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_fmt_ledger', $rows), $total));
}
function h_credit_requests(): void {
    $auth = tl_authenticate();
    $pdo = tl_db();
    $where = ['user_id = ?'];
    $params = [$auth['user']['id']];
    if (!empty($_GET['status'])) { $where[] = 'status = ?'; $params[] = (string)$_GET['status']; }
    $whereSql = ' WHERE ' . implode(' AND ', $where);
    $total = qCount($pdo, "SELECT COUNT(*) FROM credit_requests$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM credit_requests$whereSql ORDER BY created_at DESC LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map(fn($r) => tl_fmt_credit_request($r), $rows), $total));
}
/** Screenshot bytes from a multipart upload, or null when no file was sent. */
function tl_multipart_screenshot(): ?string {
    $file = $_FILES['screenshot'] ?? null;
    if (!is_array($file) || !isset($file['error']) || is_array($file['error'])) return null;
    $error = (int)$file['error'];
    if ($error === UPLOAD_ERR_NO_FILE) return null;
    if ($error === UPLOAD_ERR_INI_SIZE || $error === UPLOAD_ERR_FORM_SIZE) {
        throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
    }
    if ($error !== UPLOAD_ERR_OK || empty($file['tmp_name'])
        || !is_uploaded_file((string)$file['tmp_name'])) {
        throw errBad('screenshot upload failed; try again');
    }
    if ((int)($file['size'] ?? 0) > TL_SCREENSHOT_MAX_BYTES) {
        throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
    }
    $bytes = file_get_contents((string)$file['tmp_name']);
    if ($bytes === false) throw errBad('screenshot upload failed; try again');
    return $bytes;
}
/** Screenshot bytes from a base64 JSON field, or null when absent/empty. */
function tl_base64_screenshot(array $body): ?string {
    $raw = $body['screenshot_base64'] ?? null;
    if ($raw === null || $raw === '') return null;
    if (!is_string($raw)) throw errBad('screenshot_base64 must be a base64 string');
    $raw = trim($raw);
    if (preg_match('#^data:image/[a-z]+;base64,#i', $raw, $m)) {
        $raw = substr($raw, strlen($m[0])); // data-URL prefix tolerated, mime never trusted
    }
    $raw = preg_replace('/\s+/', '', $raw);
    // Reject oversize before decoding (5 MB image ~= 6.7 MB base64).
    if (strlen($raw) > (int)(ceil(TL_SCREENSHOT_MAX_BYTES / 3) * 4) + 4) {
        throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
    }
    $bytes = base64_decode($raw, true);
    if ($bytes === false) throw errBad('screenshot_base64 is not valid base64');
    return $bytes;
}
/** Credit purchase request: 1 USDT = 1 credit, so usdt_amount = amount.
    Accepts JSON {amount, reason, tx_hash, screenshot_base64,
    screenshot_mime} (native client contract; tx_hash + screenshot required,
    screenshot_mime ignored) or multipart form fields amount/reason/tx_hash
    plus a `screenshot` file. Screenshot/tx_hash are user-supplied evidence only —
    credits are granted solely by admin approval after verifying payment. */
function h_create_credit_request(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    $contentType = strtolower((string)tl_header('content-type'));
    $contentLength = (int)($_SERVER['CONTENT_LENGTH'] ?? 0);
    if ($contentLength > (int)(TL_SCREENSHOT_MAX_BYTES * 1.4) + 65536) {
        throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
    }
    if (str_starts_with($contentType, 'multipart/form-data')) {
        if (empty($_POST) && empty($_FILES) && $contentLength > 0) {
            // PHP empties both when post_max_size is exceeded.
            throw new ApiError(413, 'payload_too_large', 'screenshot must be at most 5 MB');
        }
        $body = $_POST;
        $screenshotBytes = tl_multipart_screenshot();
    } else {
        $body = tl_body();
        $screenshotBytes = tl_base64_screenshot($body);
    }
    tl_maintenance_block(tl_db(), $user);
    $key = tl_idempotency_key_required();
    $amount = $body['amount'] ?? null;
    if (!is_int($amount) && !(is_string($amount) && ctype_digit(ltrim($amount, '-')))) $amount = 0;
    $amount = (int)$amount;
    if ($amount <= 0 || $amount > 100000) throw errBad('amount must be between 1 and 100,000 credits');
    $reason = trim((string)($body['reason'] ?? ''));
    if (strlen($reason) > 500) throw errBad('reason is too long');
    if ($reason === '') $reason = "Credit purchase: $amount USDT for $amount credits";
    if ($screenshotBytes === null) {
        throw errBad('payment screenshot is required');
    }
    // screenshot_mime in the body is accepted for contract compatibility
    // but never trusted; the stored mime is detected from the bytes.
    $screenshotMime = tl_validate_screenshot($screenshotBytes);
    $settings = tl_settings(tl_db());
    $walletShown = trim((string)($settings['payment_wallet_address'] ?? ''));
    $paymentNetwork = strtoupper(trim((string)($settings['payment_wallet_network'] ?? '')));
    if ($walletShown === '' || $paymentNetwork === '') {
        throw new ApiError(409, 'payment_wallet_not_configured',
            'credit purchases are not available yet; the payment wallet is not configured');
    }
    $txHash = tl_normalize_tx_hash($paymentNetwork, (string)($body['tx_hash'] ?? ''));
    tl_rate_or_fail(['credit-request:' . $user['id'] => 10]);
    tl_ensure_credit_purchase_schema(tl_db(), tl_driver());
    $fingerprint = hash('sha256', 'credit_request:' . $amount . ':' . $reason . ':'
        . $txHash . ':' . hash('sha256', $screenshotBytes));
    $storedFile = null;
    try {
        $response = tl_tx(function (PDO $pdo) use ($auth, $user, $key, $amount, $reason, $txHash, $walletShown, $paymentNetwork, $screenshotBytes, $screenshotMime, $fingerprint, &$storedFile) {
            $user = tl_revalidate($pdo, $user, (string)$auth['claims']['sid'], null);
            $replay = tl_idempotent_replay($pdo, 'credit_request', $key, $user['id'], $fingerprint);
            if ($replay !== null) return $replay;
            $settings = tl_settings($pdo);
            if (empty($settings['feature_flags']['credit_requests_enabled']) && !in_array($user['role'], ['admin', 'super_admin'], true)) {
                throw errForbidden('credit requests are currently disabled');
            }
            // Snapshot must be the wallet the user was shown; if the admin
            // changed it mid-submit, make the client refresh and re-check.
            if (trim((string)($settings['payment_wallet_address'] ?? '')) !== $walletShown
                || strtoupper(trim((string)($settings['payment_wallet_network'] ?? ''))) !== $paymentNetwork) {
                throw errConflict('payment_wallet_changed',
                    'the payment wallet changed; refresh and verify the address before submitting');
            }
            $duplicate = q1($pdo, 'SELECT id FROM credit_requests
                                    WHERE tx_hash IS NOT NULL AND LOWER(tx_hash) = LOWER(?)
                                    LIMIT 1', [$txHash]);
            if ($duplicate !== null) {
                throw errConflict('duplicate_tx_hash',
                    'this transaction hash was already submitted for a credit request');
            }
            $storedFile = tl_store_screenshot($screenshotBytes, $screenshotMime);
            $request = [
                'id' => tl_uuid(), 'user_id' => $user['id'], 'amount' => $amount,
                'usdt_amount' => (float)$amount, 'tx_hash' => $txHash,
                'wallet_address_shown' => $walletShown, 'payment_network' => $paymentNetwork,
                'screenshot_file' => $storedFile, 'screenshot_mime' => $screenshotMime,
                'reason' => $reason, 'status' => 'pending', 'reviewed_by' => null,
                'review_note' => null, 'created_at' => tl_now(), 'reviewed_at' => null,
            ];
            qExec($pdo, 'INSERT INTO credit_requests (id, user_id, amount, usdt_amount, tx_hash, wallet_address_shown, payment_network, screenshot_file, screenshot_mime, reason, status, reviewed_by, review_note, created_at, reviewed_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, NULL)',
                [$request['id'], $user['id'], $amount, (float)$amount, $txHash,
                 $walletShown, $paymentNetwork, $storedFile,
                 $screenshotMime, $reason, 'pending', $request['created_at']]);
            $response = ['request' => tl_fmt_credit_request($request)];
            tl_record_idempotency($pdo, 'credit_request', $key, $user['id'], $fingerprint, $response);
            return $response;
        });
    } catch (PDOException $e) {
        if ($storedFile !== null) tl_delete_screenshot($storedFile);
        // Unique-index race on tx_hash: same clear error as the pre-check.
        if (str_contains($e->getMessage(), 'uq_credit_requests_tx_hash')
            || str_contains($e->getMessage(), 'Duplicate entry')) {
            throw errConflict('duplicate_tx_hash',
                'this transaction hash was already submitted for a credit request');
        }
        throw $e;
    } catch (Throwable $e) {
        if ($storedFile !== null) tl_delete_screenshot($storedFile);
        throw $e;
    }
    tl_json($response);
}

/* ---------------- notifications ---------------- */
function h_notifications(): void {
    $auth = tl_authenticate();
    $pdo = tl_db();
    $where = ['user_id = ?'];
    $params = [$auth['user']['id']];
    $search = tl_search();
    if ($search !== null) { $where[] = "(title LIKE ? ESCAPE '!' OR body LIKE ? ESCAPE '!')"; array_push($params, $search, $search); }
    $whereSql = ' WHERE ' . implode(' AND ', $where);
    $total = qCount($pdo, "SELECT COUNT(*) FROM notifications$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM notifications$whereSql ORDER BY created_at DESC LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_fmt_notification', $rows), $total));
}
function h_notification_read(string $id): void {
    $auth = tl_authenticate();
    tl_tx(function (PDO $pdo) use ($auth, $id) {
        tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        $item = q1($pdo, 'SELECT id FROM notifications WHERE id = ? AND user_id = ?', [$id, $auth['user']['id']]);
        if ($item === null) throw errNotFound('notification');
        qExec($pdo, 'UPDATE notifications SET is_read = 1 WHERE id = ?', [$id]);
    });
    tl_json(['ok' => true]);
}
function h_notifications_read_all(): void {
    $auth = tl_authenticate();
    tl_tx(function (PDO $pdo) use ($auth) {
        tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        qExec($pdo, 'UPDATE notifications SET is_read = 1 WHERE user_id = ?', [$auth['user']['id']]);
    });
    tl_json(['ok' => true]);
}


/* ---------------- subscriptions + support messages ---------------- */
function h_subscription_plans(): void {
    tl_authenticate();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $rows = qAll(tl_db(), 'SELECT * FROM plans WHERE active = 1 ORDER BY sort_order ASC, duration_days ASC, name ASC');
    tl_json(['items' => array_map('tl_fmt_plan', $rows)]);
}
function h_subscription(): void {
    $auth = tl_authenticate();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $out = tl_tx(function (PDO $pdo) use ($auth) {
        $user = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        tl_expire_subscriptions($pdo, $user['id']);
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$user['id']]);
        $current = tl_current_subscription($pdo, $user['id']);
        $history = qAll($pdo, 'SELECT * FROM user_subscriptions WHERE user_id = ? ORDER BY created_at DESC, expires_at DESC', [$user['id']]);
        $wallet = tl_wallet($pdo, $user['id']);
        return [
            'current' => $current === null ? null : tl_fmt_subscription($current),
            'history' => array_map('tl_fmt_subscription', $history),
            'balance' => $wallet['demo_credit_balance'],
            'demo_credit_balance' => $wallet['demo_credit_balance'],
            'wallet' => $wallet,
            'subscription_tier' => tl_effective_tier($user),
            'subscription_expires_at' => $user['subscription_expires_at'] === null
                ? null : tl_iso((int)$user['subscription_expires_at']),
        ];
    });
    tl_json($out);
}
/** Buy/extend Pro with credits. Atomic: balance check, ledger debit
    (subscription_purchase), optional bonus grant (subscription_bonus),
    subscription row stacking on remaining Pro, tier update, audit and
    notification all commit or all roll back. No payment is taken here:
    credits were bought earlier through the verified credit-request flow.
    Idempotency-Key is optional; when sent, replays return the stored
    response and key reuse for another plan is a 409. */
function h_subscription_purchase(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    $body = tl_body();
    $planId = trim((string)($body['plan_id'] ?? ''));
    if ($planId === '') throw errBad('plan_id is required');
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    tl_maintenance_block(tl_db(), $user);
    tl_rate_or_fail(['subscription-purchase:' . $user['id'] => 20]);
    $key = tl_header('idempotency-key');
    if ($key !== null && strlen($key) > 128) throw errBad('Idempotency-Key header is too long');
    $fingerprint = hash('sha256', "subscription_purchase:$planId");
    $response = tl_tx(function (PDO $pdo) use ($auth, $user, $planId, $key, $fingerprint) {
        $user = tl_revalidate($pdo, $user, (string)$auth['claims']['sid'], null);
        if ($key !== null) {
            $replay = tl_idempotent_replay($pdo, 'subscription_purchase', $key, $user['id'], $fingerprint);
            if ($replay !== null) return $replay;
        }
        tl_expire_subscriptions($pdo, $user['id']);
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$user['id']]);
        $plan = q1($pdo, 'SELECT * FROM plans WHERE id = ? AND active = 1', [$planId]);
        if ($plan === null) throw errNotFound('active plan');
        $price = (int)($plan['price_credits'] ?? 0);
        $walletRow = q1($pdo, 'SELECT * FROM wallets WHERE user_id = ?' . tl_for_update(), [$user['id']]);
        $balance = $walletRow === null ? 0 : (int)$walletRow['demo_credit_balance'];
        if ($balance < $price) {
            throw new ApiError(402, 'insufficient_credits',
                "insufficient credits: balance $balance, required $price");
        }
        $sub = tl_create_subscription($pdo, $user, $plan, 'credits', $price);
        tl_apply_credit_delta($pdo, $user['id'], -$price, 'subscription_purchase',
            "Subscription purchase: {$plan['name']} ({$plan['duration_days']} days)", $sub['id'], $user['id']);
        $bonus = (int)($plan['credits_included'] ?? 0);
        if ($bonus > 0) {
            tl_apply_credit_delta($pdo, $user['id'], $bonus, 'subscription_bonus',
                "Credits included with {$plan['name']}", $sub['id'], $user['id']);
        }
        tl_audit($pdo, $user, 'subscription.purchase', 'subscription', $sub['id'],
            "{$plan['name']} {$plan['duration_days']} days for $price credits"
            . ($bonus > 0 ? ", $bonus bonus credits" : '')
            . '; expires ' . gmdate('Y-m-d', $sub['expires_at']));
        tl_notify($pdo, $user['id'], 'Subscription active',
            "{$plan['name']} is active until " . gmdate('Y-m-d', $sub['expires_at']) . '.'
            . ($bonus > 0 ? " $bonus bonus credits were added to your balance." : ''), 'success');
        $wallet = tl_wallet($pdo, $user['id']);
        $response = [
            'subscription' => tl_fmt_subscription($sub),
            'balance' => $wallet['demo_credit_balance'],
            'demo_credit_balance' => $wallet['demo_credit_balance'],
            'wallet' => $wallet,
        ];
        if ($key !== null) {
            tl_record_idempotency($pdo, 'subscription_purchase', $key, $user['id'], $fingerprint, $response);
        }
        return $response;
    });
    tl_json($response);
}
function tl_validate_message_body(array $body): string {
    $text = trim((string)($body['body'] ?? ''));
    $len = function_exists('mb_strlen') ? mb_strlen($text) : strlen($text);
    if ($len < 1 || $len > 2000) throw errBad('message body must be 1-2000 characters');
    return $text;
}
/* Timestamps are epoch seconds; keep a thread strictly ordered even for
   same-second sends by nudging created_at past the previous message. */
function tl_next_message_time(PDO $pdo, string $userId): int {
    $row = q1($pdo, 'SELECT MAX(created_at) AS m FROM messages WHERE user_id = ?', [$userId]);
    $now = tl_now();
    return ($row !== null && $row['m'] !== null && (int)$row['m'] >= $now) ? (int)$row['m'] + 1 : $now;
}
function h_messages(): void {
    $auth = tl_authenticate();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $pdo = tl_db();
    $rows = qAll($pdo, 'SELECT * FROM messages WHERE user_id = ? ORDER BY created_at ASC, id ASC', [$auth['user']['id']]);
    $unread = qCount($pdo, "SELECT COUNT(*) FROM messages WHERE user_id = ? AND sender = 'admin' AND read_by_user = 0",
        [$auth['user']['id']]);
    tl_json(['items' => array_map('tl_fmt_message', $rows), 'unread' => $unread, 'unread_count' => $unread]);
}
function h_create_message(): void {
    $auth = tl_authenticate();
    $text = tl_validate_message_body(tl_body());
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    tl_rate_or_fail(['message:' . $auth['user']['id'] => 20, 'message-ip:' . tl_client_ip() => 60]);
    $message = tl_tx(function (PDO $pdo) use ($auth, $text) {
        $user = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        $message = [
            'id' => tl_uuid(), 'user_id' => $user['id'], 'sender' => 'user',
            'sender_id' => $user['id'], 'body' => $text,
            'read_by_user' => 1, 'read_by_admin' => 0, 'created_at' => tl_next_message_time($pdo, $user['id']),
        ];
        qExec($pdo, 'INSERT INTO messages (id, user_id, sender, sender_id, body, read_by_user, read_by_admin, created_at)
                     VALUES (?, ?, ?, ?, ?, 1, 0, ?)',
            [$message['id'], $user['id'], 'user', $user['id'], $text, $message['created_at']]);
        return $message;
    });
    tl_json(['message' => tl_fmt_message($message)]);
}
function h_messages_read(): void {
    $auth = tl_authenticate();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    tl_tx(function (PDO $pdo) use ($auth) {
        tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], null);
        qExec($pdo, "UPDATE messages SET read_by_user = 1 WHERE user_id = ? AND sender = 'admin'",
            [$auth['user']['id']]);
    });
    tl_json(['ok' => true, 'unread' => 0, 'unread_count' => 0]);
}

/* ---------------- payments ---------------- */
function h_plans(): void {
    tl_authenticate();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $rows = qAll(tl_db(), 'SELECT * FROM plans WHERE active = 1 ORDER BY sort_order ASC, duration_days ASC, name ASC');
    tl_json(['items' => array_map('tl_fmt_plan', $rows)]);
}
function h_invoices(): void {
    $auth = tl_authenticate();
    $items = tl_tx(function (PDO $pdo) use ($auth) {
        tl_expire_invoices($pdo);
        $where = ['user_id = ?'];
        $params = [$auth['user']['id']];
        if (!empty($_GET['status'])) { $where[] = 'status = ?'; $params[] = (string)$_GET['status']; }
        $search = tl_search();
        if ($search !== null) { $where[] = "(reference LIKE ? ESCAPE '!' OR plan_name LIKE ? ESCAPE '!')"; array_push($params, $search, $search); }
        $whereSql = ' WHERE ' . implode(' AND ', $where);
        $total = qCount($pdo, "SELECT COUNT(*) FROM invoices$whereSql", $params);
        [$limit, $offset] = tl_page_params();
        $rows = qAll($pdo, "SELECT * FROM invoices$whereSql ORDER BY created_at DESC LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
        return tl_paginate(array_map('tl_fmt_invoice', $rows), $total);
    });
    tl_json($items);
}
function h_create_invoice(): void {
    $auth = tl_authenticate();
    $user = $auth['user'];
    $body = tl_body();
    tl_maintenance_block(tl_db(), $user);
    $key = tl_idempotency_key_required();
    $planId = (string)($body['plan_id'] ?? '');
    $network = (string)($body['network'] ?? '');
    if (!in_array($network, ['trc20', 'erc20', 'bep20'], true)) throw errBad('network must be trc20, erc20 or bep20');
    $fingerprint = hash('sha256', "invoice:$planId:$network");
    $provider = (string)tl_cfg('payment_provider', 'local_test_double');
    $response = tl_tx(function (PDO $pdo) use ($auth, $user, $key, $planId, $network, $fingerprint, $provider) {
        $user = tl_revalidate($pdo, $user, (string)$auth['claims']['sid'], null);
        $replay = tl_idempotent_replay($pdo, 'invoice', $key, $user['id'], $fingerprint);
        if ($replay !== null) return $replay;
        $settings = tl_settings($pdo);
        if (empty($settings['feature_flags']['crypto_payments_enabled']) && !in_array($user['role'], ['admin', 'super_admin'], true)) {
            throw errForbidden('crypto payments are currently disabled');
        }
        $plan = q1($pdo, 'SELECT * FROM plans WHERE id = ? AND active = 1', [$planId]);
        if ($plan === null) throw errNotFound('active plan');
        // Only the labelled test double exists: never invent a payment address.
        $invoice = [
            'id' => tl_uuid(), 'reference' => tl_reference('INV'), 'user_id' => $user['id'],
            'plan_id' => $plan['id'], 'plan_name' => $plan['name'], 'network' => $network,
            'currency' => $plan['price_currency'], 'amount' => (string)$plan['price_amount'],
            'status' => 'awaiting_payment', 'provider' => $provider,
            'provider_is_test_double' => 1, 'payment_address' => null,
            'provider_invoice_id' => null, 'verification' => 'unverified',
            'created_at' => tl_now(), 'expires_at' => tl_now() + 1800, 'paid_at' => null,
        ];
        qExec($pdo, 'INSERT INTO invoices (id, reference, user_id, plan_id, plan_name, network, currency, amount, status, provider, provider_is_test_double, payment_address, provider_invoice_id, verification, created_at, expires_at, paid_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, ?, ?, NULL)',
            [$invoice['id'], $invoice['reference'], $user['id'], $plan['id'], $plan['name'], $network,
             $invoice['currency'], $invoice['amount'], 'awaiting_payment', $provider, 1, 'unverified',
             $invoice['created_at'], $invoice['expires_at']]);
        tl_audit($pdo, $user, 'payment.invoice_created', 'payment_invoice', $invoice['id'],
            "{$invoice['amount']} {$invoice['currency']} via $provider (test_double=true)");
        $response = ['invoice' => tl_fmt_invoice($invoice)];
        tl_record_idempotency($pdo, 'invoice', $key, $user['id'], $fingerprint, $response);
        return $response;
    });
    tl_json($response);
}
/** Verified-webhook path (only way an invoice becomes verified_paid).
    HMAC-SHA256 hex of the raw body in x-tetherlab-signature, secret from
    config; unconfigured secret fails closed (503), as Rust. */
function h_payment_webhook(string $provider): void {
    if ($provider !== (string)tl_cfg('payment_provider', 'local_test_double')) throw errNotFound('payment provider');
    $secret = (string)tl_cfg('webhook_secret', '');
    if (trim($secret) === '') {
        throw new ApiError(503, 'payments_not_configured', 'payment webhook verification is not configured');
    }
    $raw = tl_raw_body();
    $signature = strtolower(trim((string)tl_header('x-tetherlab-signature')));
    $expected = hash_hmac('sha256', $raw, $secret);
    if ($signature === '' || !hash_equals($expected, $signature)) {
        throw errUnauth('webhook signature verification failed');
    }
    $payload = json_decode($raw, true);
    if (!is_array($payload) || !isset($payload['reference'], $payload['status'], $payload['amount'], $payload['currency'])) {
        throw errBad('malformed webhook payload');
    }
    $outcome = tl_tx(fn(PDO $pdo) => tl_process_verified_payment($pdo, $provider, $payload));
    match ($outcome['kind']) {
        'ok' => tl_json($outcome['body']),
        'mismatch' => throw errBad('webhook amount/currency does not match invoice'),
        'closed' => throw errConflict('invoice_closed', "invoice is {$outcome['status']}; payment requires manual refund handling"),
        default => throw errConflict('invoice_state_conflict', $outcome['message']),
    };
}
function tl_plan_duration(PDO $pdo, array $invoice): int {
    $plan = q1($pdo, 'SELECT duration_days FROM plans WHERE id = ?', [$invoice['plan_id']]);
    return $plan === null ? 30 : (int)$plan['duration_days'];
}
/** Refund: revoke exactly this purchase's Pro duration (strict, v0.1.2). */
function tl_refund_paid_invoice(PDO $pdo, array $invoice): array {
    qExec($pdo, "UPDATE invoices SET status = 'refunded' WHERE id = ?", [$invoice['id']]);
    $invoice['status'] = 'refunded';
    $days = tl_plan_duration($pdo, $invoice);
    $remaining = null;
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$invoice['user_id']]);
    if ($user !== null) {
        $reduced = $user['subscription_expires_at'] === null ? null : (int)$user['subscription_expires_at'] - $days * 86400;
        if ($reduced !== null && $reduced > tl_now()) {
            qExec($pdo, 'UPDATE users SET subscription_expires_at = ? WHERE id = ?', [$reduced, $user['id']]);
            $remaining = $reduced;
        } else {
            qExec($pdo, "UPDATE users SET subscription_tier = 'free', subscription_expires_at = NULL WHERE id = ?", [$user['id']]);
        }
    }
    $body = $remaining !== null
        ? "Payment for {$invoice['plan_name']} was refunded. Pro access revoked for that purchase; your remaining Pro access runs until " . gmdate('Y-m-d', $remaining) . '.'
        : "Payment for {$invoice['plan_name']} was refunded. Pro access revoked; your account is back on the free tier.";
    tl_notify($pdo, $invoice['user_id'], 'Payment refunded', $body, 'warning');
    return $invoice;
}
function tl_process_verified_payment(PDO $pdo, string $provider, array $payload): array {
    tl_expire_invoices($pdo);
    $invoice = q1($pdo, 'SELECT * FROM invoices WHERE reference = ?' . tl_for_update(), [(string)$payload['reference']]);
    if ($invoice === null) throw errNotFound('invoice');
    if ($payload['status'] === 'paid' && in_array($invoice['status'], ['refunded', 'rejected', 'expired'], true)) {
        return ['kind' => 'closed', 'status' => $invoice['status']];
    }
    if ((string)$invoice['amount'] !== (string)$payload['amount'] || $invoice['currency'] !== (string)$payload['currency']) {
        tl_audit($pdo, null, 'payment.webhook_mismatch', 'payment_invoice', $invoice['id'],
            "amount/currency mismatch: invoice {$invoice['amount']} {$invoice['currency']}, webhook {$payload['amount']} {$payload['currency']}");
        return ['kind' => 'mismatch'];
    }
    $fingerprint = hash('sha256', implode(':', [$provider, $payload['reference'], $payload['status'], $payload['amount'], $payload['currency']]));
    $already = q1($pdo, 'SELECT id FROM payment_events WHERE event_fingerprint = ?', [$fingerprint]) !== null;
    if ($payload['status'] === 'refunded') {
        if ($invoice['status'] === 'refunded' || $already) return ['kind' => 'ok', 'body' => ['ok' => true, 'already_processed' => true]];
        if ($invoice['status'] !== 'verified_paid') {
            return ['kind' => 'conflict', 'message' => "invoice is {$invoice['status']}; a refund applies only to a verified paid invoice"];
        }
        tl_record_payment_event($pdo, $provider, $invoice, $fingerprint, 'refunded');
        tl_refund_paid_invoice($pdo, $invoice);
        tl_audit($pdo, null, 'payment.refunded', 'payment_invoice', $invoice['id'],
            "webhook-verified refund {$invoice['amount']} {$invoice['currency']} (provider {$invoice['provider']}, test_double=true); entitlement revoked");
        return ['kind' => 'ok', 'body' => ['ok' => true, 'refunded' => true]];
    }
    if ($payload['status'] !== 'paid') {
        return ['kind' => 'ok', 'body' => ['ok' => true, 'ignored_status' => $payload['status']]];
    }
    if ($invoice['status'] === 'verified_paid' || $already) {
        return ['kind' => 'ok', 'body' => ['ok' => true, 'already_processed' => true]];
    }
    tl_record_payment_event($pdo, $provider, $invoice, $fingerprint, 'paid');
    qExec($pdo, "UPDATE invoices SET status = 'verified_paid', verification = 'webhook_verified', paid_at = ? WHERE id = ?",
        [tl_now(), $invoice['id']]);
    $days = tl_plan_duration($pdo, $invoice);
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$invoice['user_id']]);
    if ($user !== null) {
        $base = ($user['subscription_expires_at'] !== null && (int)$user['subscription_expires_at'] > tl_now())
            ? (int)$user['subscription_expires_at'] : tl_now();
        qExec($pdo, "UPDATE users SET subscription_tier = 'pro', subscription_expires_at = ? WHERE id = ?",
            [$base + $days * 86400, $user['id']]);
    }
    tl_notify($pdo, $invoice['user_id'], 'Subscription activated',
        "Payment for {$invoice['plan_name']} was independently verified; Pro access is active. This bought software access only — no tokens or credits.",
        'success');
    tl_audit($pdo, null, 'payment.verified_paid', 'payment_invoice', $invoice['id'],
        "webhook-verified payment {$invoice['amount']} {$invoice['currency']} (provider {$invoice['provider']}, test_double=true)");
    return ['kind' => 'ok', 'body' => ['ok' => true]];
}
function tl_record_payment_event(PDO $pdo, string $provider, array $invoice, string $fingerprint, string $status): void {
    qExec($pdo, 'INSERT INTO payment_events (id, provider, invoice_id, invoice_reference, event_fingerprint, status, amount, currency, verification, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
        [tl_uuid(), $provider, $invoice['id'], $invoice['reference'], $fingerprint, $status,
         (string)$invoice['amount'], $invoice['currency'], 'webhook_verified', tl_now()]);
}
