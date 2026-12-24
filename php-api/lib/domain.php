<?php
declare(strict_types=1);
/* Wire formatters (exact shared/types.ts shapes) + network/settings config.
   No demo data: products/plans start empty, admin creates real ones. */

function tl_effective_tier(array $u): string {
    if ($u['subscription_tier'] === 'pro'
        && $u['subscription_expires_at'] !== null
        && (int)$u['subscription_expires_at'] <= tl_now()) {
        return 'free';
    }
    return (string)$u['subscription_tier'];
}
function tl_public_user(array $u): array {
    return [
        'id' => $u['id'], 'email' => $u['email'], 'full_name' => $u['full_name'],
        'role' => $u['role'], 'status' => $u['status'],
        'email_verified' => (bool)(int)$u['email_verified'],
        'auth_provider' => $u['auth_provider'],
        'subscription_tier' => tl_effective_tier($u),
        'subscription_expires_at' => $u['subscription_expires_at'] === null ? null : tl_iso((int)$u['subscription_expires_at']),
        'created_at' => tl_iso((int)$u['created_at']),
        'last_login_at' => $u['last_login_at'] === null ? null : tl_iso((int)$u['last_login_at']),
        // Own Google profile photo for app/software avatars (v0.1.41).
        'avatar_url' => $u['avatar_url'] ?? null,
    ];
}
/** Admin-only user view: IPs, approximate geo, last device. Never used
    on self/public responses. Unknown values stay null (shown as —). */
function tl_admin_user(array $u): array {
    $out = tl_public_user($u);
    $device = null;
    if (!empty($u['last_device_json'])) {
        $decoded = json_decode((string)$u['last_device_json'], true);
        if (is_array($decoded)) $device = $decoded;
    }
    $out['registration_ip'] = $u['registration_ip'] ?? null;
    $out['last_login_ip'] = $u['last_login_ip'] ?? null;
    $out['last_seen_ip'] = $u['last_seen_ip'] ?? null;
    $out['last_seen_at'] = empty($u['last_seen_at']) ? null : tl_iso((int)$u['last_seen_at']);
    $out['last_device'] = $device;
    $out['last_device_at'] = empty($u['last_device_at']) ? null : tl_iso((int)$u['last_device_at']);
    $out['geo_country'] = $u['geo_country'] ?? null;
    $out['geo_region'] = $u['geo_region'] ?? null;
    $out['geo_city'] = $u['geo_city'] ?? null;
    $out['geo_ip'] = $u['geo_ip'] ?? null;
    // Google account info (admin only). Google never provides the
    // user's password or tokens; nothing secret is stored or shown.
    $googleSubject = $u['google_subject'] ?? null;
    $identity = [];
    if (!empty($u['google_identity_json'])) {
        $decoded = json_decode((string)$u['google_identity_json'], true);
        if (is_array($decoded)) $identity = $decoded;
    }
    $out['google'] = $googleSubject === null ? null : [
        'provider' => 'google',
        'subject' => $googleSubject,
        'name' => $identity['name'] ?? $u['full_name'],
        'email' => $identity['email'] ?? $u['email'],
        'avatar_url' => $u['avatar_url'] ?? ($identity['picture'] ?? null),
        'email_verified' => (bool)(int)$u['email_verified'],
        'linked_at' => empty($u['google_linked_at']) ? null : tl_iso((int)$u['google_linked_at']),
        'last_google_login_at' => empty($u['last_google_login_at']) ? null : tl_iso((int)$u['last_google_login_at']),
        // Everything else Google/Supabase identity provides (v0.1.41);
        // null until the user's next Google login stores it.
        'given_name' => $identity['given_name'] ?? null,
        'family_name' => $identity['family_name'] ?? null,
        'locale' => $identity['locale'] ?? null,
        'hosted_domain' => $identity['hd'] ?? null,
        'supabase_user_id' => $identity['supabase_user_id'] ?? null,
        'providers' => $identity['providers'] ?? null,
        'identity_created_at' => $identity['identity_created_at'] ?? null,
        'last_sign_in_at' => $identity['last_sign_in_at'] ?? null,
        'login_count' => isset($u['google_login_count']) && $u['google_login_count'] !== null
            ? (int)$u['google_login_count'] : null,
    ];
    $out['avatar_url'] = $u['avatar_url'] ?? null;
    return $out;
}
/** 90-day price; pre-migration rows (missing/0) fall back to the legacy
    demo_credit_cost, which is the price they were sold at. */
function tl_product_price_90(array $p): int {
    $price = (int)($p['price_90_credits'] ?? 0);
    return $price > 0 ? $price : (int)($p['demo_credit_cost'] ?? 0);
}
/** 180-day price; missing/0 falls back to the 90-day price (the
    migration default — no invented markup until an admin edits it). */
function tl_product_price_180(array $p): int {
    $price = (int)($p['price_180_credits'] ?? 0);
    return $price > 0 ? $price : tl_product_price_90($p);
}
function tl_product_price_for_duration(array $p, int $durationDays): int {
    return $durationDays === 180 ? tl_product_price_180($p) : tl_product_price_90($p);
}
function tl_fmt_product(array $p): array {
    $price90 = tl_product_price_90($p);
    return [
        'id' => $p['id'], 'name' => $p['name'], 'network' => $p['network'],
        'simulated_usdt_amount' => (float)$p['simulated_usdt_amount'],
        // Legacy field kept = 90-day price for old software.
        'demo_credit_cost' => $price90,
        'price_90_credits' => $price90,
        'price_180_credits' => tl_product_price_180($p),
        'description' => $p['description'], 'icon' => $p['icon'],
        'active' => (bool)(int)$p['active'], 'sort_order' => (int)$p['sort_order'],
        'created_at' => tl_iso((int)$p['created_at']), 'updated_at' => tl_iso((int)$p['updated_at']),
    ];
}
function tl_fmt_network(array $n): array {
    return [
        'id' => $n['id'], 'label' => $n['label'], 'standard' => $n['standard'],
        'testnet_name' => $n['testnet_name'],
        'chain_id' => $n['chain_id'] === null ? null : (int)$n['chain_id'],
        'explorer_url' => $n['explorer_url'], 'faucet_url' => $n['faucet_url'],
        'official_test_token_contract' => $n['official_test_token_contract'],
        'official_test_token_note' => $n['official_test_token_note'],
        'broadcast_available' => false, // always false in this build, as Rust
        'enabled' => (bool)(int)$n['enabled'],
    ];
}
function tl_fmt_ledger(array $e): array {
    return [
        'id' => $e['id'], 'user_id' => $e['user_id'], 'entry_type' => $e['entry_type'],
        'amount' => (int)$e['amount'], 'balance_after' => (int)$e['balance_after'],
        'reason' => $e['reason'], 'reference_id' => $e['reference_id'],
        'actor_id' => $e['actor_id'], 'created_at' => tl_iso((int)$e['created_at']),
    ];
}
function tl_fmt_credit_request(array $r, ?array $requester = null): array {
    $out = [
        'id' => $r['id'], 'user_id' => $r['user_id'], 'amount' => (int)$r['amount'],
        // 1 USDT = 1 credit; rows predating the purchase columns fall back
        // to the credit amount. Screenshot filename/path are NEVER exposed:
        // only has_screenshot, served via the admin-only endpoint.
        'usdt_amount' => isset($r['usdt_amount']) && $r['usdt_amount'] !== null
            ? (float)$r['usdt_amount'] : (float)(int)$r['amount'],
        'tx_hash' => $r['tx_hash'] ?? null,
        // Snapshot of the payment destination shown when the request was
        // submitted (settings may change later; review uses the snapshot).
        'wallet_address_shown' => $r['wallet_address_shown'] ?? null,
        'payment_network' => $r['payment_network'] ?? null,
        // True when another request carries the same tx_hash (legacy rows
        // predating the duplicate block); computed by the admin listing.
        'tx_hash_duplicate' => isset($r['tx_dup_count']) ? (int)$r['tx_dup_count'] > 1 : false,
        'has_screenshot' => !empty($r['screenshot_file']),
        'reason' => $r['reason'], 'status' => $r['status'],
        'reviewed_by' => $r['reviewed_by'], 'review_note' => $r['review_note'],
        'created_at' => tl_iso((int)$r['created_at']),
        'reviewed_at' => $r['reviewed_at'] === null ? null : tl_iso((int)$r['reviewed_at']),
    ];
    if ($requester !== null) {
        $out['requester_name'] = $requester['full_name'] ?? null;
        $out['requester_email'] = $requester['email'] ?? null;
    }
    return $out;
}
function tl_fmt_run(array $r): array {
    return [
        'id' => $r['id'], 'reference' => $r['reference'], 'user_id' => $r['user_id'],
        'product_id' => $r['product_id'], 'product_name' => $r['product_name'],
        'network' => $r['network'], 'mode' => 'local_simulation',
        'simulated_usdt_amount' => (float)$r['simulated_usdt_amount'],
        'demo_credits_spent' => (int)$r['demo_credits_spent'],
        // Orders predating duration pricing are 90-day orders.
        'duration_days' => (int)($r['duration_days'] ?? 90) ?: 90,
        'status' => $r['status'],
        'steps' => json_decode($r['steps_json'], true) ?: [],
        'created_at' => tl_iso((int)$r['created_at']),
    ];
}
/** Trimmed 2dp amount for user-facing text ("1000", "12.5"). */
function tl_amount_str(float $amount): string {
    return rtrim(rtrim(number_format($amount, 2, '.', ''), '0'), '.');
}
/** Derived per-network F USDT holdings (v0.1.45): SUM(simulated_usdt_amount)
    of completed orders grouped by network, minus sent holding transfers
    plus received holding transfers per network; orders = completed count
    per network. Networks with amount > 0 or orders > 0 are included (a
    fully-sent holding still shows amount 0 with its order count), in
    canonical trc20/erc20/bep20 order then A-Z. Amounts are rounded to
    cents (transfer amounts are max 2dp). A missing transfers table
    (pre-migration install reached via an endpoint that does not ensure
    it, e.g. inside a buy transaction) reads as zero transfers — correct,
    because no transfer can exist before the table does. */
function tl_network_holdings(PDO $pdo, string $userId): array {
    $byNetwork = [];
    $runs = qAll($pdo,
        "SELECT network, COALESCE(SUM(simulated_usdt_amount), 0) AS total, COUNT(*) AS orders
           FROM runs WHERE user_id = ? AND status = 'completed' GROUP BY network",
        [$userId]);
    foreach ($runs as $row) {
        $network = strtolower((string)$row['network']);
        $byNetwork[$network] = [
            'cents' => (int)round((float)$row['total'] * 100),
            'orders' => (int)$row['orders'],
        ];
    }
    try {
        $sent = qAll($pdo,
            "SELECT network, COALESCE(SUM(amount), 0) AS total FROM transfers
              WHERE sender_id = ? AND source = 'holding' AND status = 'completed'
                AND network IS NOT NULL GROUP BY network",
            [$userId]);
        foreach ($sent as $row) {
            $network = strtolower((string)$row['network']);
            $byNetwork[$network] ??= ['cents' => 0, 'orders' => 0];
            $byNetwork[$network]['cents'] -= (int)round((float)$row['total'] * 100);
        }
        $received = qAll($pdo,
            "SELECT network, COALESCE(SUM(amount), 0) AS total FROM transfers
              WHERE receiver_id = ? AND source = 'holding' AND status = 'completed'
                AND network IS NOT NULL GROUP BY network",
            [$userId]);
        foreach ($received as $row) {
            $network = strtolower((string)$row['network']);
            $byNetwork[$network] ??= ['cents' => 0, 'orders' => 0];
            $byNetwork[$network]['cents'] += (int)round((float)$row['total'] * 100);
        }
    } catch (Throwable $e) {
        // Transfers table not created yet on this install: no transfers
        // can exist, so holdings are completed orders only.
    }
    $order = ['trc20' => 0, 'erc20' => 1, 'bep20' => 2];
    $networks = array_keys(array_filter($byNetwork,
        fn($h) => $h['cents'] > 0 || $h['orders'] > 0));
    usort($networks, function ($a, $b) use ($order) {
        $rank = ($order[$a] ?? 3) <=> ($order[$b] ?? 3);
        return $rank !== 0 ? $rank : strcmp($a, $b);
    });
    return array_map(fn($network) => [
        'network' => $network,
        'amount' => (float)($byNetwork[$network]['cents'] / 100),
        'orders' => $byNetwork[$network]['orders'],
    ], $networks);
}
/** Transfer list item relative to $meId. $row carries sender/receiver
    name+email from LEFT JOINs (null when that account was deleted;
    transfer rows are retained so holdings stay correct). */
function tl_fmt_transfer(array $row, string $meId): array {
    $sent = $row['sender_id'] === $meId;
    return [
        'id' => $row['id'], 'reference' => $row['reference'],
        'direction' => $sent ? 'sent' : 'received',
        'counterparty_name' => $sent ? ($row['receiver_name'] ?? null) : ($row['sender_name'] ?? null),
        'counterparty_email' => $sent ? ($row['receiver_email'] ?? null) : ($row['sender_email'] ?? null),
        'amount' => (float)$row['amount'], 'source' => $row['source'],
        'network' => $row['network'], 'status' => $row['status'],
        'created_at' => tl_iso((int)$row['created_at']),
    ];
}
function tl_fmt_testnet(array $r): array {
    return [
        'id' => $r['id'], 'user_id' => $r['user_id'], 'network' => $r['network'],
        'mode' => 'testnet', 'status' => $r['status'],
        'tx_hash' => $r['tx_hash'],
        'confirmations' => $r['confirmations'] === null ? null : (int)$r['confirmations'],
        'note' => $r['note'], 'created_at' => tl_iso((int)$r['created_at']),
    ];
}
function tl_plan_features_list($raw): array {
    if (is_array($raw)) $lines = $raw;
    else $lines = preg_split('/\r\n|\r|\n/', (string)($raw ?? ''));
    $out = [];
    foreach ($lines as $line) {
        $line = trim((string)$line);
        if ($line !== '') $out[] = $line;
    }
    return $out;
}
function tl_fmt_plan(array $p): array {
    $features = tl_plan_features_list($p['features'] ?? '');
    return [
        'id' => $p['id'], 'name' => $p['name'], 'tier' => 'pro',
        'duration_days' => (int)$p['duration_days'],
        'price_amount' => (string)$p['price_amount'], 'price_currency' => $p['price_currency'],
        // Numeric USDT price (= price_amount) and the credit price actually
        // charged by POST /subscription/purchase (1 USDT = 1 credit).
        'price_usdt' => (float)$p['price_amount'],
        'price_credits' => (int)($p['price_credits'] ?? 0),
        'credits_included' => (int)($p['credits_included'] ?? 0),
        'features' => $features,
        'features_text' => implode("\n", $features),
        'popular' => (bool)(int)($p['popular'] ?? 0),
        'sort_order' => (int)($p['sort_order'] ?? 0),
        'description' => $p['description'], 'active' => (bool)(int)$p['active'],
    ];
}
/** Computed status: an active row past expires_at reads as expired even
    before the lazy-expiry write lands. */
function tl_subscription_status(array $s): string {
    if ($s['status'] === 'active' && (int)$s['expires_at'] <= tl_now()) return 'expired';
    return (string)$s['status'];
}
function tl_fmt_subscription(array $s, ?array $user = null): array {
    $out = [
        'id' => $s['id'], 'user_id' => $s['user_id'], 'plan_id' => $s['plan_id'],
        'plan_name' => $s['plan_name'], 'status' => tl_subscription_status($s),
        'source' => $s['source'], 'credits_paid' => (int)$s['credits_paid'],
        'started_at' => tl_iso((int)$s['started_at']),
        'expires_at' => tl_iso((int)$s['expires_at']),
        'created_at' => tl_iso((int)$s['created_at']),
        'updated_at' => tl_iso((int)$s['updated_at']),
    ];
    if ($user !== null) {
        $out['user_name'] = $user['full_name'] ?? null;
        $out['user_email'] = $user['email'] ?? null;
    }
    return $out;
}
function tl_fmt_message(array $m): array {
    return [
        'id' => $m['id'], 'user_id' => $m['user_id'], 'sender' => $m['sender'],
        'sender_id' => $m['sender_id'], 'body' => $m['body'],
        'read_by_user' => (bool)(int)$m['read_by_user'],
        'read_by_admin' => (bool)(int)$m['read_by_admin'],
        'created_at' => tl_iso((int)$m['created_at']),
    ];
}
function tl_bool_input($value, string $field): int {
    if (is_bool($value)) return $value ? 1 : 0;
    if (is_int($value) && ($value === 0 || $value === 1)) return $value;
    if (is_string($value) && in_array(strtolower(trim($value)), ['1', 'true', 'yes'], true)) return 1;
    if (is_string($value) && in_array(strtolower(trim($value)), ['0', 'false', 'no'], true)) return 0;
    throw errBad("$field must be a boolean");
}
function tl_int_input($value, string $field): int {
    if (is_int($value)) return $value;
    if (is_float($value) && floor($value) === $value) return (int)$value;
    if (is_string($value) && preg_match('/^-?\d+$/', trim($value))) return (int)trim($value);
    throw errBad("$field must be an integer");
}
/** Apply plan fields from an admin body onto a candidate row (create or
    patch) and validate. Accepts price_amount (string|number), price_usdt
    (number) and features (array of strings or newline text). On create,
    when only one of price_credits / price_amount is given the other is
    mirrored 1:1 (1 USDT = 1 credit); on patch fields change only when sent. */
function tl_apply_plan_body(array $candidate, array $body, bool $isCreate): array {
    if (isset($body['name'])) $candidate['name'] = trim((string)$body['name']);
    if (isset($body['duration_days'])) $candidate['duration_days'] = tl_int_input($body['duration_days'], 'duration_days');
    $priceSent = false;
    if (isset($body['price_usdt'])) {
        if (!is_numeric($body['price_usdt'])) throw errBad('price_usdt must be a number');
        $candidate['price_amount'] = rtrim(rtrim(number_format((float)$body['price_usdt'], 6, '.', ''), '0'), '.');
        if ($candidate['price_amount'] === '' || $candidate['price_amount'] === '-0') $candidate['price_amount'] = '0';
        $priceSent = true;
    }
    if (isset($body['price_amount'])) {
        if (!is_numeric($body['price_amount'])) throw errBad('price amount must be a number');
        $candidate['price_amount'] = trim((string)$body['price_amount']);
        $priceSent = true;
    }
    if (isset($body['price_currency'])) $candidate['price_currency'] = strtoupper(trim((string)$body['price_currency']));
    if (isset($body['description'])) $candidate['description'] = (string)$body['description'];
    if (isset($body['active'])) $candidate['active'] = tl_bool_input($body['active'], 'active');
    if (isset($body['price_credits'])) $candidate['price_credits'] = tl_int_input($body['price_credits'], 'price_credits');
    if (isset($body['credits_included'])) $candidate['credits_included'] = tl_int_input($body['credits_included'], 'credits_included');
    if (isset($body['popular'])) $candidate['popular'] = tl_bool_input($body['popular'], 'popular');
    if (isset($body['sort_order'])) $candidate['sort_order'] = tl_int_input($body['sort_order'], 'sort_order');
    if (array_key_exists('features', $body) || array_key_exists('features_text', $body)) {
        $raw = $body['features'] ?? $body['features_text'];
        if (!is_array($raw) && !is_string($raw)) throw errBad('features must be a list or newline text');
        $features = tl_plan_features_list($raw);
        if (count($features) > 20 || array_filter($features, fn($f) => strlen($f) > 100)) {
            throw errBad('features must be at most 20 items of 1-100 characters');
        }
        $candidate['features'] = implode("\n", $features);
    }
    if ($isCreate) {
        if ($priceSent && !isset($body['price_credits'])) {
            $candidate['price_credits'] = (int)round((float)$candidate['price_amount']);
        } elseif (!$priceSent && isset($body['price_credits'])) {
            $candidate['price_amount'] = (string)(int)$candidate['price_credits'];
        }
    }
    if (trim((string)$candidate['name']) === '' || strlen((string)$candidate['name']) > 120) throw errBad('plan name must be 1-120 characters');
    if (!is_numeric($candidate['price_amount'])) throw errBad('price amount must be a number');
    $price = (float)$candidate['price_amount'];
    if (!is_finite($price) || $price < 0 || $price > 1000000) throw errBad('price amount must be between 0 and 1,000,000');
    if (!preg_match('/^[A-Z]{3,5}$/', (string)$candidate['price_currency'])) throw errBad('price currency must be a 3-5 letter code');
    if ((int)$candidate['duration_days'] < 1 || (int)$candidate['duration_days'] > 3650) throw errBad('duration must be 1-3650 days');
    if (strlen((string)$candidate['description']) > 2000) throw errBad('description is too long');
    if ((int)$candidate['price_credits'] < 0 || (int)$candidate['price_credits'] > 1000000) throw errBad('price_credits must be between 0 and 1,000,000');
    if ((int)$candidate['credits_included'] < 0 || (int)$candidate['credits_included'] > 1000000) throw errBad('credits_included must be between 0 and 1,000,000');
    if ((int)$candidate['sort_order'] < -100000 || (int)$candidate['sort_order'] > 100000) throw errBad('sort_order out of range');
    $candidate['tier'] = 'pro';
    return $candidate;
}
function tl_insert_plan(PDO $pdo, array $p): void {
    qExec($pdo, 'INSERT INTO plans (id, name, tier, duration_days, price_amount, price_currency, description, active, price_credits, credits_included, features, popular, sort_order)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
        [$p['id'], $p['name'], 'pro', (int)$p['duration_days'], (string)$p['price_amount'],
         $p['price_currency'], $p['description'], (int)$p['active'], (int)$p['price_credits'],
         (int)$p['credits_included'], $p['features'] ?? '', (int)$p['popular'], (int)$p['sort_order']]);
}
function tl_update_plan_row(PDO $pdo, array $p): void {
    qExec($pdo, 'UPDATE plans SET name = ?, tier = ?, duration_days = ?, price_amount = ?, price_currency = ?,
                 description = ?, active = ?, price_credits = ?, credits_included = ?, features = ?,
                 popular = ?, sort_order = ? WHERE id = ?',
        [$p['name'], 'pro', (int)$p['duration_days'], (string)$p['price_amount'], $p['price_currency'],
         $p['description'], (int)$p['active'], (int)$p['price_credits'], (int)$p['credits_included'],
         $p['features'] ?? '', (int)$p['popular'], (int)$p['sort_order'], $p['id']]);
}
/* ---- subscription state helpers (call inside tl_tx) ---- */
/** Lazily mark a user's (or, when $userId is null, every) active-but-past-
    expiry subscription expired; drop the user to free when no active
    subscription and no later non-subscription expiry remains. */
function tl_expire_subscriptions(PDO $pdo, ?string $userId): void {
    $now = tl_now();
    $where = "status = 'active' AND expires_at <= ?";
    $params = [$now];
    if ($userId !== null) { $where .= ' AND user_id = ?'; $params[] = $userId; }
    $stale = qAll($pdo, "SELECT DISTINCT user_id FROM user_subscriptions WHERE $where", $params);
    if (!$stale) return;
    qExec($pdo, "UPDATE user_subscriptions SET status = 'expired', updated_at = ? WHERE $where",
        array_merge([$now], $params));
    foreach ($stale as $row) tl_sync_user_tier($pdo, $row['user_id']);
}
/** Recompute users.subscription_tier/expires from active subscriptions.
    A future expiry later than every subscription (e.g. verified-invoice
    Pro) is preserved; otherwise free/null when nothing is active. */
function tl_sync_user_tier(PDO $pdo, string $userId): void {
    $now = tl_now();
    $best = q1($pdo, "SELECT MAX(expires_at) AS m FROM user_subscriptions
                      WHERE user_id = ? AND status = 'active' AND expires_at > ?", [$userId, $now]);
    $user = q1($pdo, 'SELECT subscription_tier, subscription_expires_at FROM users WHERE id = ?', [$userId]);
    if ($user === null) return;
    $userExpiry = $user['subscription_expires_at'] === null ? null : (int)$user['subscription_expires_at'];
    if ($best !== null && $best['m'] !== null) {
        $expiry = max((int)$best['m'], ($userExpiry !== null && $userExpiry > $now) ? $userExpiry : 0);
        qExec($pdo, "UPDATE users SET subscription_tier = 'pro', subscription_expires_at = ? WHERE id = ?",
            [$expiry, $userId]);
    } elseif ($userExpiry !== null && $userExpiry > $now && $user['subscription_tier'] === 'pro'
        && qCount($pdo, 'SELECT COUNT(*) FROM user_subscriptions WHERE user_id = ? AND expires_at = ?',
            [$userId, $userExpiry]) === 0) {
        // Pro from another source (verified invoice) with no matching
        // subscription row: leave it alone.
        return;
    } else {
        qExec($pdo, "UPDATE users SET subscription_tier = 'free', subscription_expires_at = NULL WHERE id = ?",
            [$userId]);
    }
}
/** Current (active, unexpired) subscription row for a user, latest expiry. */
function tl_current_subscription(PDO $pdo, string $userId): ?array {
    return q1($pdo, "SELECT * FROM user_subscriptions
                     WHERE user_id = ? AND status = 'active' AND expires_at > ?
                     ORDER BY expires_at DESC, created_at DESC LIMIT 1", [$userId, tl_now()]);
}
/** Expiry base for a new/assigned subscription: stacks on remaining Pro. */
function tl_subscription_base(PDO $pdo, array $user): int {
    $base = tl_now();
    $current = tl_current_subscription($pdo, $user['id']);
    if ($current !== null) $base = max($base, (int)$current['expires_at']);
    if (($user['subscription_tier'] ?? '') === 'pro' && !empty($user['subscription_expires_at'])) {
        $base = max($base, (int)$user['subscription_expires_at']);
    }
    return $base;
}
function tl_create_subscription(PDO $pdo, array $user, array $plan, string $source, int $creditsPaid): array {
    $now = tl_now();
    $expires = tl_subscription_base($pdo, $user) + (int)$plan['duration_days'] * 86400;
    $sub = [
        'id' => tl_uuid(), 'user_id' => $user['id'], 'plan_id' => $plan['id'],
        'plan_name' => $plan['name'], 'status' => 'active', 'source' => $source,
        'credits_paid' => $creditsPaid, 'started_at' => $now, 'expires_at' => $expires,
        'created_at' => $now, 'updated_at' => $now,
    ];
    qExec($pdo, 'INSERT INTO user_subscriptions (id, user_id, plan_id, plan_name, status, source, credits_paid, started_at, expires_at, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
        [$sub['id'], $sub['user_id'], $sub['plan_id'], $sub['plan_name'], 'active', $source,
         $creditsPaid, $now, $expires, $now, $now]);
    qExec($pdo, "UPDATE users SET subscription_tier = 'pro', subscription_expires_at = ? WHERE id = ?",
        [$expires, $user['id']]);
    return $sub;
}
function tl_fmt_invoice(array $i): array {
    return [
        'id' => $i['id'], 'reference' => $i['reference'], 'user_id' => $i['user_id'],
        'plan_id' => $i['plan_id'], 'plan_name' => $i['plan_name'],
        'network' => $i['network'], 'currency' => $i['currency'],
        'amount' => (string)$i['amount'], 'status' => $i['status'],
        'provider' => $i['provider'],
        'provider_is_test_double' => (bool)(int)$i['provider_is_test_double'],
        'payment_address' => $i['payment_address'],
        'provider_invoice_id' => $i['provider_invoice_id'],
        'verification' => $i['verification'],
        'created_at' => tl_iso((int)$i['created_at']),
        'expires_at' => tl_iso((int)$i['expires_at']),
        'paid_at' => $i['paid_at'] === null ? null : tl_iso((int)$i['paid_at']),
    ];
}
function tl_fmt_notification(array $n): array {
    return [
        'id' => $n['id'], 'user_id' => $n['user_id'], 'title' => $n['title'],
        'body' => $n['body'], 'kind' => $n['kind'],
        'read' => (bool)(int)$n['is_read'], 'created_at' => tl_iso((int)$n['created_at']),
    ];
}
function tl_fmt_announcement(array $a): array {
    return [
        'id' => $a['id'], 'title' => $a['title'], 'body' => $a['body'],
        'active' => (bool)(int)$a['active'],
        'starts_at' => isset($a['starts_at']) && $a['starts_at'] !== null ? tl_iso((int)$a['starts_at']) : null,
        'ends_at' => isset($a['ends_at']) && $a['ends_at'] !== null ? tl_iso((int)$a['ends_at']) : null,
        'created_at' => tl_iso((int)$a['created_at']), 'updated_at' => tl_iso((int)$a['updated_at']),
    ];
}
/** Live = active and inside the schedule window (NULL bound = open).
    Window is [starts_at, ends_at): live at the start instant, expired
    at the end instant. Mirrors announcement_is_live in the Rust API. */
function tl_announcement_is_live(array $a, int $now): bool {
    if (!(bool)(int)$a['active']) return false;
    if (isset($a['starts_at']) && $a['starts_at'] !== null && (int)$a['starts_at'] > $now) return false;
    if (isset($a['ends_at']) && $a['ends_at'] !== null && (int)$a['ends_at'] <= $now) return false;
    return true;
}
function tl_fmt_audit(array $a): array {
    return [
        'id' => $a['id'], 'actor_id' => $a['actor_id'], 'actor_email' => $a['actor_email'],
        'action' => $a['action'], 'target_type' => $a['target_type'],
        'target_id' => $a['target_id'], 'detail' => $a['detail'],
        'created_at' => tl_iso((int)$a['created_at']),
    ];
}
function tl_fmt_settings(array $s): array {
    return [
        'app_name' => (string)($s['app_name'] ?? 'TETHERLAB'),
        'maintenance_mode' => (bool)($s['maintenance_mode'] ?? false),
        'maintenance_message' => (string)($s['maintenance_message'] ?? ''),
        'announcement_banner' => (string)($s['announcement_banner'] ?? ''),
        'feature_flags' => [
            'simulator_enabled' => (bool)($s['feature_flags']['simulator_enabled'] ?? true),
            'testnet_mode_visible' => (bool)($s['feature_flags']['testnet_mode_visible'] ?? true),
            'crypto_payments_enabled' => (bool)($s['feature_flags']['crypto_payments_enabled'] ?? true),
            'credit_requests_enabled' => (bool)($s['feature_flags']['credit_requests_enabled'] ?? true),
            'registrations_open' => (bool)($s['feature_flags']['registrations_open'] ?? true),
        ],
        // Credit-purchase destination shown to users by the software.
        // Admin-configured only, empty until set — never hardcoded.
        // Exposed in public config on purpose: users must see where to pay.
        'payment_wallet_address' => (string)($s['payment_wallet_address'] ?? ''),
        'payment_wallet_network' => (string)($s['payment_wallet_network'] ?? ''),
        'version' => (string)($s['version'] ?? TL_VERSION),
        'updated_at' => tl_iso((int)($s['updated_at'] ?? tl_now())),
    ];
}
/** Validate + normalize the credit-purchase wallet settings.
    @return array{0:string,1:string} [address, network] (both '' = unset) */
function tl_validate_payment_wallet(string $address, string $network): array {
    $address = trim($address);
    $network = strtoupper(trim($network));
    if (strlen($address) > 128) throw errBad('payment wallet address is too long');
    if ($address !== '' && !preg_match('/^[A-Za-z0-9]+$/', $address)) {
        throw errBad('payment wallet address must contain only letters and numbers (no spaces)');
    }
    if ($network !== '' && !in_array($network, ['TRC20', 'ERC20', 'BEP20'], true)) {
        throw errBad('payment wallet network must be TRC20, ERC20 or BEP20');
    }
    return [$address, $network];
}
/** Validate a user-supplied payment tx hash for the configured network and
    normalize it (lowercase; 0x-prefixed on ERC20/BEP20) so duplicate checks
    and explorer links are canonical. Format only — existence/value on-chain
    is verified by the admin in their wallet before approving. */
function tl_normalize_tx_hash(string $network, string $txHash): string {
    $txHash = trim($txHash);
    if ($txHash === '') throw errBad('tx_hash is required');
    if ($network === 'TRC20') {
        if (!preg_match('/^[0-9a-fA-F]{64}$/', $txHash)) {
            throw errBad('tx_hash must be a 64-character hex TRON transaction hash');
        }
        return strtolower($txHash);
    }
    // ERC20 / BEP20
    if (!preg_match('/^(?:0x)?[0-9a-fA-F]{64}$/', $txHash)) {
        throw errBad("tx_hash must be a 0x-prefixed 64-character hex $network transaction hash");
    }
    return '0x' . strtolower(substr($txHash, -64));
}
/** Order step logs, same content as services/api/src/simulator.rs.
   Buying creates a PENDING order: credits are held (already debited)
   until an administrator completes or rejects it. Fictional, in-app
   only — nothing is ever sent to any external wallet. */
function tl_pending_order_steps(int $credits, int $durationDays = 90): array {
    return [
        ['label' => 'Pending admin review',
         'detail' => "$credits fictional credits are held for this $durationDays-day order while an administrator reviews it. Fictional and in-app only — nothing is sent to any external wallet.",
         'at_offset_ms' => 0],
    ];
}
function tl_completed_order_steps(float $amount, int $durationDays = 90): array {
    $amountStr = rtrim(rtrim(number_format($amount, 2, '.', ''), '0'), '.');
    return [
        ['label' => 'Completed',
         'detail' => "Administrator completed this $durationDays-day order. $amountStr USDT is fictional and in-app only — nothing was sent to any external wallet and there is no transaction hash.",
         'at_offset_ms' => 0],
    ];
}
function tl_rejected_order_steps(int $credits, int $durationDays = 90): array {
    return [
        ['label' => 'Rejected — credits refunded',
         'detail' => "$credits fictional credits were refunded to the in-app balance for this $durationDays-day order. Fictional and in-app only — nothing was sent to any external wallet.",
         'at_offset_ms' => 0],
    ];
}
/* ---------------- config only: networks + settings, no demo data ---------------- */
function tl_seed_networks(): array {
    return [
        ['trc20', 'TRC20 · TRON', 'TRC-20', 'TRON Shasta testnet', 2494104990,
         'https://shasta.tronscan.org', 'https://shasta.tronex.io/join/getJoinPage',
         'TG3XXyExBkPp9nzdajDZsozEu4BkaSJozs',
         'TRON-provided test token used in official TRON docs (Shasta). Not a Tether-issued contract; testnet only, no value.'],
        ['erc20', 'ERC20 · Ethereum', 'ERC-20', 'Ethereum Sepolia testnet', 11155111,
         'https://sepolia.etherscan.io', null, null,
         "No official Tether USDT contract exists on Sepolia. Any Sepolia 'USDT' is a third-party mock; TETHERLAB does not present one as USDT."],
        ['bep20', 'BEP20 · BNB Chain', 'BEP-20', 'BNB Smart Chain testnet', 97,
         'https://testnet.bscscan.com', 'https://testnet.bnbchain.org/faucet-smart', null,
         "No official USDT testnet contract on BSC testnet. BSC 'USDT' is a bridged Binance-Peg token, not Tether-issued."],
    ];
}
function tl_seed_settings(): array {
    return [
        'app_name' => 'TETHERLAB',
        'maintenance_mode' => false,
        'maintenance_message' => 'Scheduled maintenance. Runs are temporarily unavailable.',
        'announcement_banner' => '',
        'feature_flags' => [
            'simulator_enabled' => true, 'testnet_mode_visible' => true,
            'crypto_payments_enabled' => true, 'credit_requests_enabled' => true,
            'registrations_open' => true,
        ],
        'payment_wallet_address' => '',
        'payment_wallet_network' => '',
        'version' => TL_VERSION,
        'updated_at' => tl_now(),
    ];
}
/** Insert network/settings config if empty. Never creates users, products, plans or any demo data. */
function tl_seed_catalogue(PDO $pdo): void {
    $now = tl_now();
    if (qCount($pdo, 'SELECT COUNT(*) FROM networks') === 0) {
        foreach (tl_seed_networks() as $n) {
            qExec($pdo, 'INSERT INTO networks (id, label, standard, testnet_name, chain_id, explorer_url, faucet_url, official_test_token_contract, official_test_token_note, enabled)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1)', $n);
        }
    }
    if (q1($pdo, 'SELECT id FROM settings WHERE id = 1') === null) {
        qExec($pdo, 'INSERT INTO settings (id, data) VALUES (1, ?)', [json_encode(tl_seed_settings())]);
    }
}
