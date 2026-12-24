<?php
declare(strict_types=1);
/* Admin handlers. RBAC matrix (same as Rust routes.rs):
   - admin + super_admin: stats, products CRUD/reorder, announcements,
     users list/simulations, credit-request list/review (not own),
     order review complete/reject (not own; reject refunds credits),
     payments list/review-reject (not own), audit logs, settings/networks/
     plans read.
   - super_admin only: settings/networks/plans PATCH, credit adjust (never
     own), payment mark_refunded, admin password reset, role changes and
     status changes touching admin/super_admin accounts.
   - Nobody demotes/suspends themselves; last super_admin is protected.
   - User deletion (admin + super_admin): plain `user` accounts only;
     admin/super_admin targets and self-delete are always rejected.
   Manual payment review can NEVER approve/grant: reject + mark_refunded
   only; access requires a verified webhook (handlers.php). */

function h_admin_stats(): void {
    tl_require_admin();
    $pdo = tl_db();
    $settings = tl_settings($pdo);
    tl_json([
        'total_users' => qCount($pdo, 'SELECT COUNT(*) FROM users'),
        'active_users' => qCount($pdo, "SELECT COUNT(*) FROM users WHERE status = 'active'"),
        'suspended_users' => qCount($pdo, "SELECT COUNT(*) FROM users WHERE status = 'suspended'"),
        'total_simulation_runs' => qCount($pdo, 'SELECT COUNT(*) FROM runs'),
        'total_invoices' => qCount($pdo, 'SELECT COUNT(*) FROM invoices'),
        'pending_payment_reviews' => qCount($pdo, "SELECT COUNT(*) FROM invoices WHERE status = 'confirming'"),
        'pending_credit_requests' => qCount($pdo, "SELECT COUNT(*) FROM credit_requests WHERE status = 'pending'"),
        'product_count' => qCount($pdo, 'SELECT COUNT(*) FROM products'),
        'active_product_count' => qCount($pdo, 'SELECT COUNT(*) FROM products WHERE active = 1'),
        'system_health' => !empty($settings['maintenance_mode']) ? 'maintenance' : 'ok',
        'auth_mode' => 'local',
        'store_backend' => tl_driver() === 'sqlite' ? 'sqlite' : 'mysql',
        'database_ready' => true,
        'payment_provider' => (string)tl_cfg('payment_provider', 'local_test_double'),
        'payment_provider_is_test_double' => true,
        'test_payments_enabled' => false,
    ]);
}

/* ---------------- products ---------------- */
function tl_validate_product(array $p): void {
    if (strlen(trim($p['name'])) < 3 || strlen($p['name']) > 120) throw errBad('product name must be 3-120 characters');
    if (!in_array($p['network'], ['trc20', 'erc20', 'bep20'], true)) throw errBad('network must be trc20, erc20 or bep20');
    if (!is_finite((float)$p['simulated_usdt_amount']) || (float)$p['simulated_usdt_amount'] <= 0 || (float)$p['simulated_usdt_amount'] > 1000000000) {
        throw errBad('simulated amount must be between 0 and 1,000,000,000');
    }
    if ((int)$p['demo_credit_cost'] < 1 || (int)$p['demo_credit_cost'] > 1000000) throw errBad('credit cost must be between 1 and 1,000,000');
    // Raw fields, not the formatter fallbacks: an explicitly sent 0 is
    // invalid even though a stored 0 reads back as the fallback price.
    // Create/update always normalize both fields before validating.
    if ((int)($p['price_90_credits'] ?? 0) < 1 || (int)($p['price_90_credits'] ?? 0) > 1000000) throw errBad('price_90_credits must be between 1 and 1,000,000');
    if ((int)($p['price_180_credits'] ?? 0) < 1 || (int)($p['price_180_credits'] ?? 0) > 1000000) throw errBad('price_180_credits must be between 1 and 1,000,000');
    if (strlen($p['description']) > 2000) throw errBad('description is too long');
    if ($p['icon'] === '' || strlen($p['icon']) > 64) throw errBad('icon must be 1-64 characters');
    if ((int)$p['sort_order'] < -100000 || (int)$p['sort_order'] > 100000) throw errBad('sort_order out of range');
}
function h_admin_products(): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_product_duration_schema($pdo, tl_driver());
    $where = [];
    $params = [];
    if (!empty($_GET['network'])) { $where[] = 'network = ?'; $params[] = (string)$_GET['network']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(name LIKE ? ESCAPE '!' OR network LIKE ? ESCAPE '!' OR description LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search); }
    $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
    $total = qCount($pdo, "SELECT COUNT(*) FROM products$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM products$whereSql ORDER BY " . tl_product_order_sql() . ' LIMIT ? OFFSET ?', [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_fmt_product', $rows), $total));
}
function h_admin_create_product(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    $product = tl_tx(function (PDO $pdo) use ($auth, $body) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $maxSort = q1($pdo, 'SELECT MAX(sort_order) AS m FROM products');
        $now = tl_now();
        // Duration pricing: legacy demo_credit_cost is the 90-day price
        // when price_90_credits is not sent; an unsent 180-day price
        // defaults to the 90-day price (no invented markup).
        $price90 = isset($body['price_90_credits'])
            ? tl_int_input($body['price_90_credits'], 'price_90_credits')
            : (int)($body['demo_credit_cost'] ?? 60);
        $price180 = isset($body['price_180_credits'])
            ? tl_int_input($body['price_180_credits'], 'price_180_credits')
            : $price90;
        $candidate = [
            'id' => tl_uuid(),
            'name' => trim((string)($body['name'] ?? '')),
            'network' => (string)($body['network'] ?? 'trc20'),
            'simulated_usdt_amount' => (float)($body['simulated_usdt_amount'] ?? 1000),
            // Kept synced to the 90-day price for old software.
            'demo_credit_cost' => $price90,
            'price_90_credits' => $price90,
            'price_180_credits' => $price180,
            'description' => (string)($body['description'] ?? ''),
            'icon' => (string)($body['icon'] ?? 'zap'),
            'active' => !isset($body['active']) || $body['active'] ? 1 : 0,
            'sort_order' => isset($body['sort_order']) ? (int)$body['sort_order'] : (int)($maxSort['m'] ?? 0) + 1,
            'created_at' => $now, 'updated_at' => $now,
        ];
        tl_validate_product($candidate);
        qExec($pdo, 'INSERT INTO products (id, name, network, simulated_usdt_amount, demo_credit_cost, price_90_credits, price_180_credits, description, icon, active, sort_order, created_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
            [$candidate['id'], $candidate['name'], $candidate['network'], $candidate['simulated_usdt_amount'],
             $candidate['demo_credit_cost'], $candidate['price_90_credits'], $candidate['price_180_credits'],
             $candidate['description'], $candidate['icon'], $candidate['active'],
             $candidate['sort_order'], $now, $now]);
        tl_audit($pdo, $admin, 'admin.product_create', 'product', $candidate['id'],
            "{$candidate['name']} price_90_credits={$candidate['price_90_credits']} price_180_credits={$candidate['price_180_credits']}");
        return $candidate;
    });
    tl_json(['product' => tl_fmt_product($product)]);
}
function h_admin_update_product(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    $updated = tl_tx(function (PDO $pdo) use ($auth, $body, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $candidate = q1($pdo, 'SELECT * FROM products WHERE id = ?', [$id]);
        if ($candidate === null) throw errNotFound('product');
        if (isset($body['name'])) $candidate['name'] = trim((string)$body['name']);
        if (isset($body['network'])) $candidate['network'] = (string)$body['network'];
        if (isset($body['simulated_usdt_amount'])) $candidate['simulated_usdt_amount'] = (float)$body['simulated_usdt_amount'];
        // Duration pricing: start from the effective stored prices (heals
        // a stored 0 via the fallbacks), apply only what was sent — an
        // unsent price keeps its existing value. Legacy demo_credit_cost
        // sets the 90-day price when price_90_credits is not sent.
        $candidate['price_90_credits'] = tl_product_price_90($candidate);
        $candidate['price_180_credits'] = tl_product_price_180($candidate);
        if (isset($body['price_90_credits'])) {
            $candidate['price_90_credits'] = tl_int_input($body['price_90_credits'], 'price_90_credits');
        } elseif (isset($body['demo_credit_cost'])) {
            $candidate['price_90_credits'] = (int)$body['demo_credit_cost'];
        }
        if (isset($body['price_180_credits'])) {
            $candidate['price_180_credits'] = tl_int_input($body['price_180_credits'], 'price_180_credits');
        }
        // Kept synced to the 90-day price for old software.
        $candidate['demo_credit_cost'] = $candidate['price_90_credits'];
        if (isset($body['description'])) $candidate['description'] = (string)$body['description'];
        if (isset($body['icon'])) $candidate['icon'] = (string)$body['icon'];
        if (isset($body['active'])) $candidate['active'] = $body['active'] ? 1 : 0;
        if (isset($body['sort_order'])) $candidate['sort_order'] = (int)$body['sort_order'];
        tl_validate_product($candidate);
        $candidate['updated_at'] = tl_now();
        qExec($pdo, 'UPDATE products SET name = ?, network = ?, simulated_usdt_amount = ?, demo_credit_cost = ?, price_90_credits = ?, price_180_credits = ?, description = ?, icon = ?, active = ?, sort_order = ?, updated_at = ? WHERE id = ?',
            [$candidate['name'], $candidate['network'], $candidate['simulated_usdt_amount'], $candidate['demo_credit_cost'],
             $candidate['price_90_credits'], $candidate['price_180_credits'],
             $candidate['description'], $candidate['icon'], $candidate['active'], $candidate['sort_order'],
             $candidate['updated_at'], $id]);
        tl_audit($pdo, $admin, 'admin.product_update', 'product', $id,
            "{$candidate['name']} active=" . ($candidate['active'] ? 'true' : 'false') . " cost={$candidate['demo_credit_cost']}"
            . " price_90_credits={$candidate['price_90_credits']} price_180_credits={$candidate['price_180_credits']}");
        return $candidate;
    });
    tl_json(['product' => tl_fmt_product($updated)]);
}
function h_admin_delete_product(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    tl_tx(function (PDO $pdo) use ($auth, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        if (qExec($pdo, 'DELETE FROM products WHERE id = ?', [$id]) === 0) throw errNotFound('product');
        tl_audit($pdo, $admin, 'admin.product_delete', 'product', $id, 'product removed from catalogue');
    });
    tl_json(['ok' => true]);
}
function h_admin_reorder_products(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $ids = $body['ids'] ?? null;
    if (!is_array($ids)) throw errBad('invalid request body');
    if (count($ids) > 1000) throw errBad('too many ids');
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    tl_tx(function (PDO $pdo) use ($auth, $ids) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        foreach ($ids as $id) {
            if (q1($pdo, 'SELECT id FROM products WHERE id = ?', [(string)$id]) === null) {
                throw errBad("unknown product id: $id");
            }
        }
        foreach ($ids as $i => $id) {
            qExec($pdo, 'UPDATE products SET sort_order = ?, updated_at = ? WHERE id = ?', [$i + 1, tl_now(), (string)$id]);
        }
        tl_audit($pdo, $admin, 'admin.product_reorder', 'product', null, count($ids) . ' products reordered');
    });
    tl_json(['ok' => true]);
}

/* ---------------- users ---------------- */
function h_admin_users(): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_user_device_schema($pdo, tl_driver());
    $where = [];
    $params = [];
    if (!empty($_GET['status'])) { $where[] = 'status = ?'; $params[] = (string)$_GET['status']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(full_name LIKE ? ESCAPE '!' OR email LIKE ? ESCAPE '!' OR role LIKE ? ESCAPE '!' OR registration_ip LIKE ? ESCAPE '!' OR last_login_ip LIKE ? ESCAPE '!' OR last_seen_ip LIKE ? ESCAPE '!' OR geo_country LIKE ? ESCAPE '!' OR geo_region LIKE ? ESCAPE '!' OR geo_city LIKE ? ESCAPE '!' OR last_device_json LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search, $search, $search, $search, $search, $search, $search, $search); }
    $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
    $dir = ($_GET['dir'] ?? '') === 'asc' ? 'ASC' : 'DESC';
    $order = match ($_GET['sort'] ?? '') {
        'name' => "full_name $dir", 'email' => "email $dir", default => "created_at $dir",
    };
    $total = qCount($pdo, "SELECT COUNT(*) FROM users$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM users$whereSql ORDER BY $order LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_admin_user', $rows), $total));
}
function h_admin_update_user(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $newRole = null;
    if (isset($body['role'])) {
        if (!in_array($body['role'], ['user', 'admin', 'super_admin'], true)) throw errBad('role must be user, admin or super_admin');
        $newRole = (string)$body['role'];
    }
    $newStatus = null;
    if (isset($body['status'])) {
        if (!in_array($body['status'], ['active', 'suspended'], true)) throw errBad('status must be active or suspended');
        $newStatus = (string)$body['status'];
    }
    $updated = tl_tx(function (PDO $pdo) use ($auth, $id, $newRole, $newStatus) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $target = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$id]);
        if ($target === null) throw errNotFound('user');
        $roleChange = $newRole !== null && $newRole !== $target['role'];
        $statusChange = $newStatus !== null && $newStatus !== $target['status'];
        if ($admin['id'] === $target['id'] && ($roleChange || $statusChange)) {
            throw errForbidden('you cannot change your own role or status');
        }
        if ($admin['role'] !== 'super_admin') {
            if ($roleChange) throw errForbidden('only a super administrator can change roles');
            if ($statusChange && $target['role'] !== 'user') {
                throw errForbidden("only a super administrator can change an administrator's status");
            }
        }
        if ($target['role'] === 'super_admin') {
            $superCount = qCount($pdo, "SELECT COUNT(*) FROM users WHERE role = 'super_admin'");
            if ($superCount <= 1 && (($roleChange && $newRole !== 'super_admin')
                || ($statusChange && $newStatus === 'suspended'))) {
                throw errBad('the last super administrator cannot be demoted or suspended');
            }
        }
        if ($roleChange || $statusChange) {
            qExec($pdo, 'UPDATE users SET role = ?, status = ?, auth_version = auth_version + 1 WHERE id = ?',
                [$newRole ?? $target['role'], $newStatus ?? $target['status'], $id]);
            tl_revoke_user_sessions($pdo, $id);
            $target['role'] = $newRole ?? $target['role'];
            $target['status'] = $newStatus ?? $target['status'];
            tl_audit($pdo, $admin, 'admin.user_update', 'user', $id, "status={$target['status']} role={$target['role']}");
        }
        return $target;
    });
    tl_json(['user' => tl_admin_user($updated)]);
}
/* Full user info for admin detail view. NEVER returns password_hash,
   tokens or any secret — tl_public_user is an explicit allowlist. */
function h_admin_user_detail(string $id): void {
    tl_require_admin();
    $pdo = tl_db();
    // Orders (recent.runs) carry duration_days via tl_fmt_run.
    tl_ensure_product_duration_schema($pdo, tl_driver());
    tl_ensure_transfer_schema($pdo, tl_driver());
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$id]);
    if ($user === null) throw errNotFound('user');
    $wallet = q1($pdo, 'SELECT demo_credit_balance FROM wallets WHERE user_id = ?', [$id]);
    $count = fn(string $sql): int => qCount($pdo, $sql, [$id]);
    $lastActivity = $user['last_login_at'] === null ? null : (int)$user['last_login_at'];
    foreach (['runs', 'ledger', 'notifications', 'invoices', 'credit_requests'] as $table) {
        $row = q1($pdo, "SELECT MAX(created_at) AS m FROM $table WHERE user_id = ?", [$id]);
        if ($row !== null && $row['m'] !== null) {
            $lastActivity = max($lastActivity ?? 0, (int)$row['m']);
        }
    }
    tl_ensure_user_device_schema($pdo, tl_driver());
    $deviceHistory = array_map(fn($r) => [
        'id' => $r['id'], 'event' => $r['event'], 'ip' => $r['ip'],
        'device' => $r['device_json'] ? json_decode((string)$r['device_json'], true) : null,
        'created_at' => tl_iso((int)$r['created_at']),
    ], qAll($pdo, 'SELECT * FROM device_history WHERE user_id = ? ORDER BY created_at DESC LIMIT 50', [$id]));
    $sessions = array_map(fn($r) => [
        'id' => $r['id'], 'client_type' => $r['client_type'],
        'created_at' => tl_iso((int)$r['created_at']),
        'last_used_at' => tl_iso((int)$r['last_used_at']),
        'expires_at' => tl_iso((int)$r['expires_at']),
        'revoked_at' => $r['revoked_at'] === null ? null : tl_iso((int)$r['revoked_at']),
    ], qAll($pdo, 'SELECT id, client_type, created_at, last_used_at, expires_at, revoked_at FROM sessions WHERE user_id = ? ORDER BY created_at DESC LIMIT 50', [$id]));
    // In-app F USDT transfers (latest 20, both directions) + derived
    // network holdings; amounts are USDT (credits), in-app only.
    $transfers = array_map(fn($r) => tl_fmt_transfer($r, $id), qAll($pdo,
        'SELECT t.*, su.full_name AS sender_name, su.email AS sender_email,
                ru.full_name AS receiver_name, ru.email AS receiver_email
           FROM transfers t
           LEFT JOIN users su ON su.id = t.sender_id
           LEFT JOIN users ru ON ru.id = t.receiver_id
          WHERE t.sender_id = ? OR t.receiver_id = ?
          ORDER BY t.created_at DESC, t.id DESC LIMIT 20', [$id, $id]));
    tl_json([
        'user' => tl_admin_user($user),
        'network_holdings' => tl_network_holdings($pdo, $id),
        'transfers' => $transfers,
        'device_history' => $deviceHistory,
        'sessions' => $sessions,
        'demo_credit_balance' => $wallet === null ? 0 : (int)$wallet['demo_credit_balance'],
        'last_activity_at' => $lastActivity === null ? null : tl_iso($lastActivity),
        'counts' => [
            'runs' => $count('SELECT COUNT(*) FROM runs WHERE user_id = ?'),
            'ledger_entries' => $count('SELECT COUNT(*) FROM ledger WHERE user_id = ?'),
            'credit_requests' => $count('SELECT COUNT(*) FROM credit_requests WHERE user_id = ?'),
            'pending_credit_requests' => $count("SELECT COUNT(*) FROM credit_requests WHERE user_id = ? AND status = 'pending'"),
            'invoices' => $count('SELECT COUNT(*) FROM invoices WHERE user_id = ?'),
            'paid_invoices' => $count("SELECT COUNT(*) FROM invoices WHERE user_id = ? AND status = 'verified_paid'"),
            'notifications' => $count('SELECT COUNT(*) FROM notifications WHERE user_id = ?'),
            'unread_notifications' => $count('SELECT COUNT(*) FROM notifications WHERE user_id = ? AND is_read = 0'),
            'testnet_records' => $count('SELECT COUNT(*) FROM testnet_records WHERE user_id = ?'),
            'transfers' => qCount($pdo,
                'SELECT COUNT(*) FROM transfers WHERE sender_id = ? OR receiver_id = ?',
                [$id, $id]),
            'active_sessions' => qCount($pdo,
                'SELECT COUNT(*) FROM sessions WHERE user_id = ? AND revoked_at IS NULL AND expires_at > ?',
                [$id, tl_now()]),
        ],
        // Comprehensive activity (stored data only; no support/docs
        // activity is stored anywhere). Each list capped at 20, newest
        // first; counts above give totals.
        'recent' => [
            // Pending orders first so they never fall off the 20 cap.
            'runs' => array_map('tl_fmt_run', qAll($pdo,
                "SELECT * FROM runs WHERE user_id = ? ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, created_at DESC LIMIT 20", [$id])),
            'ledger' => array_map('tl_fmt_ledger', qAll($pdo,
                'SELECT * FROM ledger WHERE user_id = ? ORDER BY created_at DESC LIMIT 20', [$id])),
            'invoices' => array_map('tl_fmt_invoice', qAll($pdo,
                'SELECT * FROM invoices WHERE user_id = ? ORDER BY created_at DESC LIMIT 20', [$id])),
            'credit_requests' => array_map(fn($r) => tl_fmt_credit_request($r), qAll($pdo,
                'SELECT * FROM credit_requests WHERE user_id = ? ORDER BY created_at DESC LIMIT 20', [$id])),
            'notifications' => array_map('tl_fmt_notification', qAll($pdo,
                'SELECT * FROM notifications WHERE user_id = ? ORDER BY created_at DESC LIMIT 20', [$id])),
            'testnet_records' => array_map('tl_fmt_testnet', qAll($pdo,
                'SELECT * FROM testnet_records WHERE user_id = ? ORDER BY created_at DESC LIMIT 20', [$id])),
        ],
    ]);
}
/* Delete a plain user account only (owner rule 2026-12-20): admin and
   super_admin accounts can NEVER be deleted here, and nobody can delete
   themselves. Hard delete, transaction-wrapped: all user-owned rows go
   (sessions + previous hashes, password resets, wallet, ledger, runs,
   testnet records, credit requests, notifications, invoices + payment
   events, idempotency keys); references from other users' rows are
   nullified (credit_requests.reviewed_by, ledger.actor_id,
   audit_logs.actor_id — actor_email kept). The audit entry survives with
   the deleted email + row counts. Bearer-token auth (not cookie), so no
   ambient-credential CSRF surface; rate-limited like other admin writes. */
function h_admin_delete_user(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $hasScreenshotCol = in_array('screenshot_file',
        tl_credit_request_column_names(tl_db(), tl_driver()), true);
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $screenshotFiles = [];
    $deleted = tl_tx(function (PDO $pdo) use ($auth, $id, $hasScreenshotCol, &$screenshotFiles) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $target = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$id]);
        if ($target === null) throw errNotFound('user');
        if ($admin['id'] === $target['id']) {
            throw errForbidden('you cannot delete your own account');
        }
        if ($target['role'] !== 'user') {
            throw errForbidden('only plain user accounts can be deleted; admin and super-admin accounts cannot be deleted');
        }
        $counts = [];
        $del = function (string $label, string $sql, array $params) use ($pdo, &$counts): void {
            $counts[$label] = qExec($pdo, $sql, $params);
        };
        $del('payment_events', 'DELETE FROM payment_events WHERE invoice_id IN (SELECT id FROM invoices WHERE user_id = ?)', [$id]);
        $del('invoices', 'DELETE FROM invoices WHERE user_id = ?', [$id]);
        $del('notifications', 'DELETE FROM notifications WHERE user_id = ?', [$id]);
        $del('user_subscriptions', 'DELETE FROM user_subscriptions WHERE user_id = ?', [$id]);
        $del('messages', 'DELETE FROM messages WHERE user_id = ?', [$id]);
        try { $del('device_history', 'DELETE FROM device_history WHERE user_id = ?', [$id]); } catch (Throwable $e) {}
        if ($hasScreenshotCol) {
            $screenshotFiles = array_map(fn($r) => $r['screenshot_file'],
                qAll($pdo, 'SELECT screenshot_file FROM credit_requests
                            WHERE user_id = ? AND screenshot_file IS NOT NULL', [$id]));
        }
        // transfers rows are intentionally retained (sender/receiver ids
        // may dangle): deleting them would corrupt the counterparty's
        // derived network holdings and transfer history.
        $del('credit_requests', 'DELETE FROM credit_requests WHERE user_id = ?', [$id]);
        $del('testnet_records', 'DELETE FROM testnet_records WHERE user_id = ?', [$id]);
        $del('runs', 'DELETE FROM runs WHERE user_id = ?', [$id]);
        $del('ledger', 'DELETE FROM ledger WHERE user_id = ?', [$id]);
        $del('wallets', 'DELETE FROM wallets WHERE user_id = ?', [$id]);
        $del('password_resets', 'DELETE FROM password_resets WHERE user_id = ?', [$id]);
        $del('idempotency_keys', 'DELETE FROM idempotency_keys WHERE user_id = ?', [$id]);
        $del('session_previous_hashes', 'DELETE FROM session_previous_hashes WHERE session_id IN (SELECT id FROM sessions WHERE user_id = ?)', [$id]);
        $del('sessions', 'DELETE FROM sessions WHERE user_id = ?', [$id]);
        qExec($pdo, 'UPDATE credit_requests SET reviewed_by = NULL WHERE reviewed_by = ?', [$id]);
        qExec($pdo, 'UPDATE ledger SET actor_id = NULL WHERE actor_id = ?', [$id]);
        qExec($pdo, 'UPDATE audit_logs SET actor_id = NULL WHERE actor_id = ?', [$id]);
        qExec($pdo, 'UPDATE messages SET sender_id = NULL WHERE sender_id = ?', [$id]);
        if (qExec($pdo, 'DELETE FROM users WHERE id = ?', [$id]) === 0) throw errNotFound('user');
        $summary = implode(' ', array_map(fn($k, $v) => "$k=$v", array_keys($counts), $counts));
        tl_audit($pdo, $admin, 'admin.user_delete', 'user', $id,
            "deleted plain user {$target['email']} ({$target['full_name']}); rows removed: $summary");
        return ['id' => $id, 'email' => $target['email'], 'full_name' => $target['full_name']];
    });
    foreach ($screenshotFiles as $file) tl_delete_screenshot($file);
    tl_json(['ok' => true, 'deleted_user' => $deleted]);
}
function h_admin_reset_user_password(string $id): void {
    $auth = tl_require_super();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $newPassword = (string)($body['new_password'] ?? '');
    $issues = tl_password_issues($newPassword);
    if ($issues) throw errBad('password needs ' . implode(', ', $issues));
    $newHash = tl_hash_password($newPassword);
    tl_tx(function (PDO $pdo) use ($auth, $id, $newHash) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'super');
        $target = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$id]);
        if ($target === null) throw errNotFound('user');
        if ($target['auth_provider'] !== 'local') throw errBad('password reset applies to local accounts only');
        qExec($pdo, 'UPDATE users SET password_hash = ?, auth_version = auth_version + 1 WHERE id = ?', [$newHash, $id]);
        tl_revoke_user_sessions($pdo, $id);
        tl_audit($pdo, $admin, 'admin.password_reset', 'user', $id, 'password reset by super administrator; all sessions revoked');
    });
    tl_json(['ok' => true]);
}
function h_admin_user_simulations(string $id): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_product_duration_schema($pdo, tl_driver());
    if (q1($pdo, 'SELECT id FROM users WHERE id = ?', [$id]) === null) throw errNotFound('user');
    tl_json(tl_runs_query($pdo, $id));
}

/* ---------------- credits ---------------- */
function h_admin_adjust_credits(): void {
    $auth = tl_require_super();
    $admin = $auth['user'];
    tl_admin_rate($admin);
    $body = tl_body();
    $userId = (string)($body['user_id'] ?? '');
    $amount = (int)($body['amount'] ?? 0);
    $reason = trim((string)($body['reason'] ?? ''));
    if ($userId === $admin['id']) throw errForbidden('you cannot adjust your own credits');
    $key = tl_idempotency_key_required();
    if ($amount === 0 || abs($amount) > 1000000) throw errBad('amount must be non-zero and within ±1,000,000 credits');
    if (strlen($reason) < 4 || strlen($reason) > 500) throw errBad('an adjustment reason is required for the audit log');
    $fingerprint = hash('sha256', "admin_credit_adjust:$userId:$amount:$reason");
    $response = tl_tx(function (PDO $pdo) use ($auth, $key, $userId, $amount, $reason, $fingerprint) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'super');
        $replay = tl_idempotent_replay($pdo, 'admin_credit_adjust', $key, $admin['id'], $fingerprint);
        if ($replay !== null) return $replay;
        if (q1($pdo, 'SELECT id FROM users WHERE id = ?', [$userId]) === null) throw errNotFound('user');
        $entry = tl_apply_credit_delta($pdo, $userId, $amount,
            $amount > 0 ? 'admin_grant' : 'admin_deduct', $reason, null, $admin['id']);
        tl_notify($pdo, $userId, 'Credits adjusted',
            'An administrator ' . ($amount > 0 ? 'granted' : 'deducted') . ' ' . abs($amount) . " fictional credits. Reason: $reason", 'info');
        tl_audit($pdo, $admin, 'admin.credit_adjust', 'demo_wallet', $userId, "$amount credits: $reason");
        $response = ['wallet' => tl_wallet($pdo, $userId), 'entry' => tl_fmt_ledger($entry)];
        tl_record_idempotency($pdo, 'admin_credit_adjust', $key, $admin['id'], $fingerprint, $response);
        return $response;
    });
    tl_json($response);
}
function h_admin_credit_requests(): void {
    tl_require_admin();
    $pdo = tl_db();
    $where = [];
    $params = [];
    if (!empty($_GET['status'])) { $where[] = 'r.status = ?'; $params[] = (string)$_GET['status']; }
    $search = tl_search();
    if ($search !== null) { $where[] = "(r.reason LIKE ? ESCAPE '!' OR u.full_name LIKE ? ESCAPE '!' OR u.email LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search); }
    $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
    $from = "FROM credit_requests r LEFT JOIN users u ON u.id = r.user_id$whereSql";
    $total = qCount($pdo, "SELECT COUNT(*) $from", $params);
    [$limit, $offset] = tl_page_params();
    // tx_dup_count flags legacy duplicate hashes (new duplicates are
    // blocked at submit). Guarded for pre-migration databases.
    $dupSelect = in_array('tx_hash', tl_credit_request_column_names($pdo, tl_driver()), true)
        ? ", (SELECT COUNT(*) FROM credit_requests d
              WHERE d.tx_hash IS NOT NULL AND r.tx_hash IS NOT NULL
                AND LOWER(d.tx_hash) = LOWER(r.tx_hash)) AS tx_dup_count"
        : ', 0 AS tx_dup_count';
    $rows = qAll($pdo, "SELECT r.*, u.full_name AS req_name, u.email AS req_email$dupSelect $from ORDER BY r.created_at DESC LIMIT ? OFFSET ?",
        [...$params, $limit, $offset]);
    $items = array_map(fn($r) => tl_fmt_credit_request($r, ['full_name' => $r['req_name'], 'email' => $r['req_email']]), $rows);
    tl_json(tl_paginate($items, $total));
}
function h_admin_review_credit_request(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $approve = !empty($body['approve']);
    $note = isset($body['note']) ? trim((string)$body['note']) : null;
    if ($note === '') $note = null;
    if ($note !== null && strlen($note) > 500) throw errBad('review note is too long');
    if (!$approve && $note === null) {
        throw errBad('give a reason when rejecting a credit request');
    }
    $updated = tl_tx(function (PDO $pdo) use ($auth, $id, $approve, $note) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $request = q1($pdo, 'SELECT * FROM credit_requests WHERE id = ?' . tl_for_update(), [$id]);
        if ($request === null) throw errNotFound('credit request');
        if ($request['user_id'] === $admin['id']) throw errForbidden('you cannot review your own credit request');
        if ($request['status'] !== 'pending') throw errConflict('already_reviewed', 'this request was already reviewed');
        if ($approve) {
            try {
                tl_apply_credit_delta($pdo, $request['user_id'], (int)$request['amount'], 'credit_request_approved',
                    "Approved credit request: {$request['reason']}", $request['id'], $admin['id']);
            } catch (ApiError $e) {
                throw errBad($e->getMessage());
            }
        }
        $status = $approve ? 'approved' : 'rejected';
        qExec($pdo, 'UPDATE credit_requests SET status = ?, reviewed_by = ?, review_note = ?, reviewed_at = ? WHERE id = ?',
            [$status, $admin['id'], $note, tl_now(), $id]);
        $request = q1($pdo, 'SELECT * FROM credit_requests WHERE id = ?', [$id]);
        tl_notify($pdo, $request['user_id'],
            $approve ? 'Credit request approved' : 'Credit request rejected',
            "{$request['amount']} fictional credits — " . ($note ?? 'reviewed by administrator'),
            $approve ? 'success' : 'warning');
        tl_audit($pdo, $admin, 'admin.credit_request_review', 'credit_request', $id, "$status {$request['amount']} credits");
        return $request;
    });
    tl_json(['request' => tl_fmt_credit_request($updated)]);
}
/* ---------------- orders (pending buys) ---------------- */
/** Review a pending order: POST /admin/orders/{id}/review
   {action: "complete"|"reject"}. Same pattern as credit-request review:
   admin + super_admin, never your own order, non-pending => 409.
   Complete: pending -> completed. Reject: pending -> refunded and the
   held credits are refunded atomically via the ledger
   (entry_type refund_simulation). Fictional, in-app only — completing
   an order sends nothing to any external wallet. */
function h_admin_review_order(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $action = (string)($body['action'] ?? '');
    if (!in_array($action, ['complete', 'reject'], true)) {
        throw errBad('action must be complete or reject');
    }
    tl_ensure_product_duration_schema(tl_db(), tl_driver());
    $response = tl_tx(function (PDO $pdo) use ($auth, $id, $action) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $run = q1($pdo, 'SELECT * FROM runs WHERE id = ?' . tl_for_update(), [$id]);
        if ($run === null) throw errNotFound('order');
        if ($run['user_id'] === $admin['id']) throw errForbidden('you cannot review your own order');
        if ($run['status'] !== 'pending') throw errConflict('already_reviewed', 'this order was already reviewed');
        // Refund/completion always use the demo_credits_spent snapshot
        // taken at buy time, never the product's current duration price.
        $credits = (int)$run['demo_credits_spent'];
        $durationDays = (int)($run['duration_days'] ?? 90) ?: 90;
        $amountStr = rtrim(rtrim(number_format((float)$run['simulated_usdt_amount'], 2, '.', ''), '0'), '.');
        if ($action === 'complete') {
            $status = 'completed';
            $steps = tl_completed_order_steps((float)$run['simulated_usdt_amount'], $durationDays);
        } else {
            $status = 'refunded';
            $steps = tl_rejected_order_steps($credits, $durationDays);
            // Refund the held credits in the same transaction.
            tl_apply_credit_delta($pdo, $run['user_id'], $credits, 'refund_simulation',
                "Refund for rejected order {$run['reference']}: {$run['product_name']} ($durationDays days, fictional credits)",
                $run['id'], $admin['id']);
        }
        qExec($pdo, "UPDATE runs SET status = ?, steps_json = ? WHERE id = ? AND status = 'pending'",
            [$status, json_encode($steps), $id]);
        $run = q1($pdo, 'SELECT * FROM runs WHERE id = ?', [$id]);
        if ($action === 'complete') {
            tl_notify($pdo, $run['user_id'], 'Order completed',
                "{$run['product_name']} — $amountStr USDT, $durationDays days (fictional, in-app only). Reference {$run['reference']}. Nothing was sent to any external wallet.",
                'success');
            tl_audit($pdo, $admin, 'admin.order_review', 'order', $id,
                "completed {$run['reference']} ($credits credits held, $durationDays days)");
        } else {
            tl_notify($pdo, $run['user_id'], 'Order rejected — credits refunded',
                "{$run['product_name']} order {$run['reference']} ($durationDays days) was rejected by an administrator. $credits fictional credits were refunded to your in-app balance. Fictional and in-app only — nothing was sent to any external wallet.",
                'warning');
            tl_audit($pdo, $admin, 'admin.order_review', 'order', $id,
                "rejected {$run['reference']}; refunded $credits credits ($durationDays days)");
        }
        return ['run' => tl_fmt_run($run), 'wallet' => tl_wallet($pdo, $run['user_id'])];
    });
    tl_json($response);
}
/** Serve a credit-request payment screenshot to admins only. There is no
    public URL for screenshots; the stored random filename is never sent. */
function h_admin_credit_request_screenshot(string $id): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_credit_purchase_schema($pdo, tl_driver());
    $request = q1($pdo, 'SELECT screenshot_file, screenshot_mime FROM credit_requests WHERE id = ?', [$id]);
    if ($request === null) throw errNotFound('credit request');
    $mime = (string)($request['screenshot_mime'] ?? '');
    $path = tl_screenshot_path($request['screenshot_file'] ?? null);
    if ($path === null || !isset(tl_screenshot_mime_ext()[$mime])) {
        throw errNotFound('screenshot');
    }
    $ext = tl_screenshot_mime_ext()[$mime];
    http_response_code(200);
    header('Content-Type: ' . $mime);
    header('Content-Length: ' . filesize($path));
    header('Content-Disposition: inline; filename="payment-screenshot.' . $ext . '"');
    header('Cache-Control: private, no-store');
    readfile($path);
}

/* ---------------- payments ---------------- */
function h_admin_payments(): void {
    tl_require_admin();
    $result = tl_tx(function (PDO $pdo) {
        tl_expire_invoices($pdo);
        $where = [];
        $params = [];
        if (!empty($_GET['status'])) { $where[] = 'status = ?'; $params[] = (string)$_GET['status']; }
        $search = tl_search();
        if ($search !== null) { $where[] = "(reference LIKE ? ESCAPE '!' OR plan_name LIKE ? ESCAPE '!' OR user_id LIKE ? ESCAPE '!')"; array_push($params, $search, $search, $search); }
        $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
        $total = qCount($pdo, "SELECT COUNT(*) FROM invoices$whereSql", $params);
        [$limit, $offset] = tl_page_params();
        $rows = qAll($pdo, "SELECT * FROM invoices$whereSql ORDER BY created_at DESC LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
        return tl_paginate(array_map('tl_fmt_invoice', $rows), $total);
    });
    tl_json($result);
}
function h_admin_review_payment(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $action = (string)($body['action'] ?? '');
    $note = isset($body['note']) ? (string)$body['note'] : null;
    if (!in_array($action, ['reject', 'mark_refunded'], true)) {
        throw errBad('manual review cannot approve payments or grant access; only reject / mark_refunded are allowed. Access requires independently verified payment.');
    }
    if ($action === 'mark_refunded' && $auth['user']['role'] !== 'super_admin') {
        throw errForbidden('only a super administrator can mark an invoice refunded');
    }
    if ($note !== null && strlen($note) > 500) throw errBad('review note is too long');
    $updated = tl_tx(function (PDO $pdo) use ($auth, $id, $action, $note) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], $action === 'mark_refunded' ? 'super' : 'admin');
        tl_expire_invoices($pdo);
        $invoice = q1($pdo, 'SELECT * FROM invoices WHERE id = ?' . tl_for_update(), [$id]);
        if ($invoice === null) throw errNotFound('invoice');
        if ($invoice['user_id'] === $admin['id']) throw errForbidden('you cannot review your own payment');
        if ($action === 'reject') {
            if ($invoice['status'] !== 'awaiting_payment') {
                throw errConflict('invoice_state_conflict', "cannot reject an invoice in status {$invoice['status']}");
            }
            qExec($pdo, "UPDATE invoices SET status = 'rejected' WHERE id = ?", [$id]);
            $invoice['status'] = 'rejected';
        } else { // mark_refunded: verified_paid only; refunded is closed
            if ($invoice['status'] !== 'verified_paid') {
                throw errConflict('invoice_state_conflict', "cannot mark refunded an invoice in status {$invoice['status']}");
            }
            $invoice = tl_refund_paid_invoice($pdo, $invoice);
        }
        tl_audit($pdo, $admin, 'admin.payment_review', 'payment_invoice', $id, "$action: " . ($note ?? ''));
        return $invoice;
    });
    tl_json(['invoice' => tl_fmt_invoice($updated)]);
}

/* ---------------- settings / announcements / networks / plans / audit ---------------- */
function h_admin_settings(): void {
    tl_require_admin();
    tl_json(['settings' => tl_fmt_settings(tl_settings(tl_db()))]);
}
function h_admin_update_settings(): void {
    $auth = tl_require_super();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $updated = tl_tx(function (PDO $pdo) use ($auth, $body) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'super');
        $candidate = tl_settings($pdo);
        if (isset($body['app_name'])) $candidate['app_name'] = (string)$body['app_name'];
        if (isset($body['maintenance_mode'])) $candidate['maintenance_mode'] = (bool)$body['maintenance_mode'];
        if (isset($body['maintenance_message'])) $candidate['maintenance_message'] = (string)$body['maintenance_message'];
        if (isset($body['announcement_banner'])) $candidate['announcement_banner'] = (string)$body['announcement_banner'];
        if (isset($body['feature_flags']) && is_array($body['feature_flags'])) {
            foreach (['simulator_enabled', 'testnet_mode_visible', 'crypto_payments_enabled', 'credit_requests_enabled', 'registrations_open'] as $flag) {
                if (isset($body['feature_flags'][$flag])) $candidate['feature_flags'][$flag] = (bool)$body['feature_flags'][$flag];
            }
        }
        if (array_key_exists('payment_wallet_address', $body) || array_key_exists('payment_wallet_network', $body)) {
            $address = array_key_exists('payment_wallet_address', $body)
                ? $body['payment_wallet_address'] : ($candidate['payment_wallet_address'] ?? '');
            $network = array_key_exists('payment_wallet_network', $body)
                ? $body['payment_wallet_network'] : ($candidate['payment_wallet_network'] ?? '');
            if (!is_string($address) || !is_string($network)) {
                throw errBad('payment wallet address and network must be strings');
            }
            [$candidate['payment_wallet_address'], $candidate['payment_wallet_network']]
                = tl_validate_payment_wallet($address, $network);
        }
        if (trim($candidate['app_name']) === '' || strlen($candidate['app_name']) > 80) throw errBad('app name must be 1-80 characters');
        if (strlen($candidate['maintenance_message']) > 500) throw errBad('maintenance message is too long');
        if (strlen($candidate['announcement_banner']) > 500) throw errBad('announcement banner is too long');
        $candidate['updated_at'] = tl_now();
        qExec($pdo, 'UPDATE settings SET data = ? WHERE id = 1', [json_encode($candidate)]);
        tl_audit($pdo, $admin, 'admin.settings_update', 'settings', null,
            'maintenance=' . ($candidate['maintenance_mode'] ? 'true' : 'false')
            . ' payment_wallet=' . (($candidate['payment_wallet_network'] ?? '') !== ''
                ? $candidate['payment_wallet_network'] . ' '
                    . ((($candidate['payment_wallet_address'] ?? '') !== '') ? 'set' : 'cleared')
                : 'unset'));
        return $candidate;
    });
    tl_json(['settings' => tl_fmt_settings($updated)]);
}
function tl_validate_announcement(array $a): void {
    if (strlen(trim($a['title'])) < 3 || strlen($a['title']) > 200) throw errBad('announcement title must be 3-200 characters');
    if (strlen(trim($a['body'])) < 3 || strlen($a['body']) > 5000) throw errBad('announcement body must be 3-5000 characters');
    $starts = $a['starts_at'] ?? null;
    $ends = $a['ends_at'] ?? null;
    if ($starts !== null && $ends !== null && (int)$ends <= (int)$starts) {
        throw errBad('announcement ends_at must be after starts_at');
    }
}
/** Schedule bound from a request body: absent key => keep $current
    (null on create); explicit null/'' => clear; ISO-8601 string with a
    timezone designator (the tl_iso output format) => epoch. Anything
    else is a 400, mirroring the Rust API. */
function tl_announcement_schedule_bound(array $body, string $key, mixed $current): ?int {
    if (!array_key_exists($key, $body)) {
        return $current === null ? null : (int)$current;
    }
    $value = $body[$key];
    if ($value === null || $value === '') return null;
    if (!is_string($value)
        || !preg_match('/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})$/', trim($value))) {
        throw errBad("announcement $key must be an ISO-8601 timestamp or null");
    }
    $epoch = strtotime(trim($value));
    if ($epoch === false) throw errBad("announcement $key must be an ISO-8601 timestamp or null");
    return $epoch;
}
function h_admin_notify_users(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $ids = $body['user_ids'] ?? null;
    $title = trim((string)($body['title'] ?? ''));
    $text = trim((string)($body['body'] ?? ''));
    if (!is_array($ids) || count($ids) < 1 || count($ids) > 500) throw errBad('user_ids must contain 1-500 ids');
    if (strlen($title) < 3 || strlen($title) > 200) throw errBad('title must be 3-200 characters');
    if (strlen($text) < 3 || strlen($text) > 5000) throw errBad('body must be 3-5000 characters');
    $ids = array_values(array_unique(array_map(fn($v) => (string)$v, $ids)));
    $notified = tl_tx(function (PDO $pdo) use ($auth, $ids, $title, $text) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $n = 0;
        foreach ($ids as $id) {
            if (q1($pdo, 'SELECT id FROM users WHERE id = ?', [$id]) === null) throw errBad('unknown user id');
            tl_notify($pdo, $id, $title, $text, 'admin');
            $n++;
        }
        tl_audit($pdo, $admin, 'admin.users_notify', 'user', null, $title . ' -> ' . $n . ' users');
        return $n;
    });
    tl_json(['ok' => true, 'notified' => $notified]);
}
function h_admin_announcements(): void {
    tl_require_admin();
    tl_ensure_announcement_schema(tl_db(), tl_driver());
    $rows = qAll(tl_db(), 'SELECT * FROM announcements ORDER BY created_at DESC');
    tl_json(['items' => array_map('tl_fmt_announcement', $rows)]);
}
function h_admin_create_announcement(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_ensure_announcement_schema(tl_db(), tl_driver());
    $body = tl_body();
    $announcement = tl_tx(function (PDO $pdo) use ($auth, $body) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $now = tl_now();
        $candidate = [
            'id' => tl_uuid(), 'title' => trim((string)($body['title'] ?? '')),
            'body' => trim((string)($body['body'] ?? '')),
            'active' => !isset($body['active']) || $body['active'] ? 1 : 0,
            'starts_at' => tl_announcement_schedule_bound($body, 'starts_at', null),
            'ends_at' => tl_announcement_schedule_bound($body, 'ends_at', null),
            'created_at' => $now, 'updated_at' => $now,
        ];
        tl_validate_announcement($candidate);
        qExec($pdo, 'INSERT INTO announcements (id, title, body, active, starts_at, ends_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
            [$candidate['id'], $candidate['title'], $candidate['body'], $candidate['active'],
             $candidate['starts_at'], $candidate['ends_at'], $now, $now]);
        // Notify only when live right now; a scheduled/expired/disabled
        // announcement notifies nobody (it still shows when its window opens).
        if (tl_announcement_is_live($candidate, $now)) {
            foreach (qAll($pdo, 'SELECT id FROM users') as $u) {
                tl_notify($pdo, $u['id'], $candidate['title'], $candidate['body'], 'announcement');
            }
        }
        tl_audit($pdo, $admin, 'admin.announcement_create', 'announcement', $candidate['id'], $candidate['title']);
        return $candidate;
    });
    tl_json(['announcement' => tl_fmt_announcement($announcement)]);
}
function h_admin_update_announcement(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_ensure_announcement_schema(tl_db(), tl_driver());
    $body = tl_body();
    $updated = tl_tx(function (PDO $pdo) use ($auth, $body, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $candidate = q1($pdo, 'SELECT * FROM announcements WHERE id = ?', [$id]);
        if ($candidate === null) throw errNotFound('announcement');
        if (isset($body['title'])) $candidate['title'] = trim((string)$body['title']);
        if (isset($body['body'])) $candidate['body'] = trim((string)$body['body']);
        if (isset($body['active'])) $candidate['active'] = $body['active'] ? 1 : 0;
        // Explicit null clears a bound; an absent key keeps the stored one.
        $candidate['starts_at'] = tl_announcement_schedule_bound($body, 'starts_at', $candidate['starts_at'] ?? null);
        $candidate['ends_at'] = tl_announcement_schedule_bound($body, 'ends_at', $candidate['ends_at'] ?? null);
        tl_validate_announcement($candidate);
        $candidate['updated_at'] = tl_now();
        qExec($pdo, 'UPDATE announcements SET title = ?, body = ?, active = ?, starts_at = ?, ends_at = ?, updated_at = ? WHERE id = ?',
            [$candidate['title'], $candidate['body'], $candidate['active'],
             $candidate['starts_at'], $candidate['ends_at'], $candidate['updated_at'], $id]);
        tl_audit($pdo, $admin, 'admin.announcement_update', 'announcement', $id, $candidate['title']);
        return $candidate;
    });
    tl_json(['announcement' => tl_fmt_announcement($updated)]);
}
function h_admin_delete_announcement(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_tx(function (PDO $pdo) use ($auth, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        if (qExec($pdo, 'DELETE FROM announcements WHERE id = ?', [$id]) === 0) throw errNotFound('announcement');
        tl_audit($pdo, $admin, 'admin.announcement_delete', 'announcement', $id, 'announcement deleted');
    });
    tl_json(['ok' => true]);
}
function h_admin_networks(): void {
    tl_require_admin();
    h_networks_body();
}
function h_networks_body(): void {
    $rows = qAll(tl_db(), 'SELECT * FROM networks');
    $order = ['trc20' => 0, 'erc20' => 1, 'bep20' => 2];
    usort($rows, fn($a, $b) => ($order[$a['id']] ?? 9) <=> ($order[$b['id']] ?? 9));
    tl_json(['items' => array_map('tl_fmt_network', $rows)]);
}
function h_admin_update_network(string $id): void {
    $auth = tl_require_super();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    // Only `enabled` may be patched; unknown fields rejected, as Rust.
    foreach (array_keys($body) as $field) {
        if ($field !== 'enabled') throw errBad("unknown field '$field'");
    }
    if (!isset($body['enabled']) || !is_bool($body['enabled'])) throw errBad('enabled must be a boolean');
    $updated = tl_tx(function (PDO $pdo) use ($auth, $id, $body) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'super');
        $network = q1($pdo, 'SELECT * FROM networks WHERE id = ?', [$id]);
        if ($network === null) throw errNotFound('network');
        qExec($pdo, 'UPDATE networks SET enabled = ? WHERE id = ?', [$body['enabled'] ? 1 : 0, $id]);
        $network['enabled'] = $body['enabled'] ? 1 : 0;
        tl_audit($pdo, $admin, 'admin.network_update', 'network', $id, 'enabled=' . ($body['enabled'] ? 'true' : 'false'));
        return $network;
    });
    tl_json(['network' => tl_fmt_network($updated)]);
}
function h_admin_plans(): void {
    tl_require_admin();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $rows = qAll(tl_db(), 'SELECT * FROM plans ORDER BY sort_order ASC, duration_days ASC, name ASC');
    tl_json(['items' => array_map('tl_fmt_plan', $rows)]);
}
/** Legacy super-admin-only plan PATCH; now also stores the v0.1.20 fields
    (price_credits/credits_included/features/popular/sort_order). */
function h_admin_update_plan(string $id): void {
    $auth = tl_require_super();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $updated = tl_tx(function (PDO $pdo) use ($auth, $body, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'super');
        $candidate = q1($pdo, 'SELECT * FROM plans WHERE id = ?', [$id]);
        if ($candidate === null) throw errNotFound('plan');
        $candidate = tl_apply_plan_body($candidate, $body, false);
        tl_update_plan_row($pdo, $candidate);
        tl_audit($pdo, $admin, 'admin.plan_update', 'plan', $id,
            "{$candidate['name']} {$candidate['price_amount']} {$candidate['price_currency']} {$candidate['price_credits']} credits");
        return $candidate;
    });
    tl_json(['plan' => tl_fmt_plan($updated)]);
}

/* ---------------- subscription plans / subscriptions / messages ----------------
   Admin + super_admin (admin RBAC). Every mutation is audited. */
function h_admin_subscription_plans(): void {
    tl_require_admin();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $rows = qAll(tl_db(), 'SELECT * FROM plans ORDER BY sort_order ASC, duration_days ASC, name ASC');
    tl_json(['items' => array_map('tl_fmt_plan', $rows)]);
}
function h_admin_create_subscription_plan(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $plan = tl_tx(function (PDO $pdo) use ($auth, $body) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $maxSort = q1($pdo, 'SELECT MAX(sort_order) AS m FROM plans');
        $candidate = tl_apply_plan_body([
            'id' => tl_uuid(), 'name' => '', 'tier' => 'pro', 'duration_days' => 30,
            'price_amount' => '0', 'price_currency' => 'USDT', 'description' => '',
            'active' => 1, 'price_credits' => 0, 'credits_included' => 0,
            'features' => '', 'popular' => 0,
            'sort_order' => (int)($maxSort['m'] ?? 0) + 1,
        ], $body, true);
        tl_insert_plan($pdo, $candidate);
        tl_audit($pdo, $admin, 'admin.subscription_plan_create', 'subscription_plan', $candidate['id'],
            "{$candidate['name']} {$candidate['duration_days']} days {$candidate['price_credits']} credits");
        return $candidate;
    });
    tl_json(['plan' => tl_fmt_plan($plan)]);
}
function h_admin_update_subscription_plan(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $updated = tl_tx(function (PDO $pdo) use ($auth, $body, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $candidate = q1($pdo, 'SELECT * FROM plans WHERE id = ?', [$id]);
        if ($candidate === null) throw errNotFound('plan');
        $candidate = tl_apply_plan_body($candidate, $body, false);
        tl_update_plan_row($pdo, $candidate);
        tl_audit($pdo, $admin, 'admin.subscription_plan_update', 'subscription_plan', $id,
            "{$candidate['name']} {$candidate['duration_days']} days {$candidate['price_credits']} credits active="
            . ($candidate['active'] ? 'true' : 'false'));
        return $candidate;
    });
    tl_json(['plan' => tl_fmt_plan($updated)]);
}
/** Hard-delete a plan with no subscriptions; a plan with subscription
    history is disabled instead so history stays meaningful. */
function h_admin_delete_subscription_plan(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $result = tl_tx(function (PDO $pdo) use ($auth, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $plan = q1($pdo, 'SELECT * FROM plans WHERE id = ?', [$id]);
        if ($plan === null) throw errNotFound('plan');
        $subs = qCount($pdo, 'SELECT COUNT(*) FROM user_subscriptions WHERE plan_id = ?', [$id]);
        if ($subs > 0) {
            qExec($pdo, 'UPDATE plans SET active = 0 WHERE id = ?', [$id]);
            $plan['active'] = 0;
            tl_audit($pdo, $admin, 'admin.subscription_plan_delete', 'subscription_plan', $id,
                "{$plan['name']} disabled (has $subs subscriptions)");
            return ['ok' => true, 'deleted' => false, 'disabled' => true, 'plan' => tl_fmt_plan($plan)];
        }
        qExec($pdo, 'DELETE FROM plans WHERE id = ?', [$id]);
        tl_audit($pdo, $admin, 'admin.subscription_plan_delete', 'subscription_plan', $id,
            "{$plan['name']} deleted");
        return ['ok' => true, 'deleted' => true, 'disabled' => false];
    });
    tl_json($result);
}
function h_admin_subscriptions(): void {
    tl_require_admin();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $result = tl_tx(function (PDO $pdo) {
        tl_expire_subscriptions($pdo, null);
        $where = [];
        $params = [];
        if (!empty($_GET['status'])) { $where[] = 's.status = ?'; $params[] = (string)$_GET['status']; }
        if (!empty($_GET['user_id'])) { $where[] = 's.user_id = ?'; $params[] = (string)$_GET['user_id']; }
        $search = tl_search();
        if ($search !== null) {
            $where[] = "(s.plan_name LIKE ? ESCAPE '!' OR u.full_name LIKE ? ESCAPE '!' OR u.email LIKE ? ESCAPE '!')";
            array_push($params, $search, $search, $search);
        }
        $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
        $from = "FROM user_subscriptions s LEFT JOIN users u ON u.id = s.user_id$whereSql";
        $total = qCount($pdo, "SELECT COUNT(*) $from", $params);
        [$limit, $offset] = tl_page_params();
        $rows = qAll($pdo, "SELECT s.*, u.full_name AS u_name, u.email AS u_email $from
                            ORDER BY s.created_at DESC, s.expires_at DESC LIMIT ? OFFSET ?",
            [...$params, $limit, $offset]);
        $items = array_map(fn($r) => tl_fmt_subscription($r, ['full_name' => $r['u_name'], 'email' => $r['u_email']]), $rows);
        return tl_paginate($items, $total);
    });
    tl_json($result);
}
/** Assign (or stack/extend) a plan for a user with no credit deduction. */
function h_admin_assign_subscription(): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    $userId = trim((string)($body['user_id'] ?? ''));
    $planId = trim((string)($body['plan_id'] ?? ''));
    if ($userId === '' || $planId === '') throw errBad('user_id and plan_id are required');
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $sub = tl_tx(function (PDO $pdo) use ($auth, $userId, $planId) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        tl_expire_subscriptions($pdo, $userId);
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?' . tl_for_update(), [$userId]);
        if ($user === null) throw errNotFound('user');
        // Admin assignment may use an inactive plan (comp/manual grant).
        $plan = q1($pdo, 'SELECT * FROM plans WHERE id = ?', [$planId]);
        if ($plan === null) throw errNotFound('plan');
        $sub = tl_create_subscription($pdo, $user, $plan, 'admin', 0);
        tl_audit($pdo, $admin, 'admin.subscription_assign', 'subscription', $sub['id'],
            "{$plan['name']} assigned to {$user['email']}; expires " . gmdate('Y-m-d', $sub['expires_at']));
        tl_notify($pdo, $user['id'], 'Subscription active',
            "{$plan['name']} is active until " . gmdate('Y-m-d', $sub['expires_at']) . '.', 'success');
        return tl_fmt_subscription($sub, $user);
    });
    tl_json(['subscription' => $sub]);
}
function h_admin_extend_subscription(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $body = tl_body();
    if (!isset($body['days'])) throw errBad('days is required');
    $days = tl_int_input($body['days'], 'days');
    if ($days < 1 || $days > 3650) throw errBad('days must be 1-3650');
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $sub = tl_tx(function (PDO $pdo) use ($auth, $id, $days) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $sub = q1($pdo, 'SELECT * FROM user_subscriptions WHERE id = ?' . tl_for_update(), [$id]);
        if ($sub === null) throw errNotFound('subscription');
        if ($sub['status'] === 'cancelled') {
            throw errConflict('subscription_cancelled', 'a cancelled subscription cannot be extended; assign a new one');
        }
        $expires = max(tl_now(), (int)$sub['expires_at']) + $days * 86400;
        qExec($pdo, "UPDATE user_subscriptions SET status = 'active', expires_at = ?, updated_at = ? WHERE id = ?",
            [$expires, tl_now(), $id]);
        $sub['status'] = 'active';
        $sub['expires_at'] = $expires;
        $sub['updated_at'] = tl_now();
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$sub['user_id']]);
        if ($user !== null) {
            $userExpiry = max($expires, (int)($user['subscription_expires_at'] ?? 0));
            qExec($pdo, "UPDATE users SET subscription_tier = 'pro', subscription_expires_at = ? WHERE id = ?",
                [$userExpiry, $user['id']]);
            tl_notify($pdo, $user['id'], 'Subscription extended',
                "{$sub['plan_name']} now runs until " . gmdate('Y-m-d', $expires) . '.', 'success');
        }
        tl_audit($pdo, $admin, 'admin.subscription_extend', 'subscription', $id,
            "+$days days; expires " . gmdate('Y-m-d', $expires));
        return tl_fmt_subscription($sub, $user);
    });
    tl_json(['subscription' => $sub]);
}
function h_admin_cancel_subscription(string $id): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $sub = tl_tx(function (PDO $pdo) use ($auth, $id) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $sub = q1($pdo, 'SELECT * FROM user_subscriptions WHERE id = ?' . tl_for_update(), [$id]);
        if ($sub === null) throw errNotFound('subscription');
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$sub['user_id']]);
        if ($sub['status'] === 'active' && (int)$sub['expires_at'] > tl_now()) {
            qExec($pdo, "UPDATE user_subscriptions SET status = 'cancelled', updated_at = ? WHERE id = ?",
                [tl_now(), $id]);
            $sub['status'] = 'cancelled';
            $sub['updated_at'] = tl_now();
            // Tier falls back to any remaining active subscription, else
            // free (a later non-subscription expiry is preserved).
            tl_sync_user_tier($pdo, $sub['user_id']);
            if ($user !== null) {
                tl_notify($pdo, $user['id'], 'Subscription cancelled',
                    "{$sub['plan_name']} was cancelled by an administrator.", 'warning');
            }
            tl_audit($pdo, $admin, 'admin.subscription_cancel', 'subscription', $id,
                "{$sub['plan_name']} cancelled for " . ($user['email'] ?? $sub['user_id']));
        } elseif ($sub['status'] === 'active') {
            qExec($pdo, "UPDATE user_subscriptions SET status = 'expired', updated_at = ? WHERE id = ?",
                [tl_now(), $id]);
            $sub['status'] = 'expired';
            $sub['updated_at'] = tl_now();
            tl_sync_user_tier($pdo, $sub['user_id']);
            tl_audit($pdo, $admin, 'admin.subscription_cancel', 'subscription', $id,
                "{$sub['plan_name']} already expired");
        }
        return tl_fmt_subscription($sub, $user);
    });
    tl_json(['subscription' => $sub]);
}
function tl_admin_message_user_summary(array $u): array {
    $device = null;
    if (!empty($u['last_device_json'])) {
        $decoded = json_decode((string)$u['last_device_json'], true);
        if (is_array($decoded)) $device = $decoded;
    }
    return [
        'ip' => $u['last_seen_ip'] ?? $u['last_login_ip'] ?? $u['registration_ip'] ?? null,
        'last_seen_ip' => $u['last_seen_ip'] ?? null,
        'last_login_ip' => $u['last_login_ip'] ?? null,
        'registration_ip' => $u['registration_ip'] ?? null,
        'geo_country' => $u['geo_country'] ?? null,
        'geo_region' => $u['geo_region'] ?? null,
        'geo_city' => $u['geo_city'] ?? null,
        'device' => $device,
        'last_device' => $device,
    ];
}
function h_admin_messages(): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_subscription_schema($pdo, tl_driver());
    tl_ensure_user_device_schema($pdo, tl_driver());
    $threads = qAll($pdo, "SELECT m.user_id,
            COUNT(*) AS total_messages,
            SUM(CASE WHEN m.sender = 'user' AND m.read_by_admin = 0 THEN 1 ELSE 0 END) AS unread_admin,
            MAX(m.created_at) AS last_at
        FROM messages m GROUP BY m.user_id ORDER BY last_at DESC");
    $items = [];
    foreach ($threads as $t) {
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$t['user_id']]);
        if ($user === null) continue;
        $last = q1($pdo, 'SELECT * FROM messages WHERE user_id = ? ORDER BY created_at DESC, id DESC LIMIT 1',
            [$t['user_id']]);
        $items[] = array_merge([
            'user_id' => $user['id'],
            'user_name' => $user['full_name'], 'user_email' => $user['email'],
            'full_name' => $user['full_name'], 'email' => $user['email'],
            'subscription_tier' => tl_effective_tier($user),
            'last_message' => $last['body'] ?? null, 'last_body' => $last['body'] ?? null,
            'last_sender' => $last['sender'] ?? null,
            'last_message_at' => tl_iso((int)$t['last_at']), 'last_at' => tl_iso((int)$t['last_at']),
            'unread_admin' => (int)$t['unread_admin'], 'unread' => (int)$t['unread_admin'],
            'total_messages' => (int)$t['total_messages'],
        ], tl_admin_message_user_summary($user));
    }
    tl_json(['items' => $items, 'total' => count($items)]);
}
function h_admin_message_thread(string $userId): void {
    tl_require_admin();
    $pdo = tl_db();
    tl_ensure_subscription_schema($pdo, tl_driver());
    tl_ensure_user_device_schema($pdo, tl_driver());
    $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$userId]);
    if ($user === null) throw errNotFound('user');
    $rows = qAll($pdo, 'SELECT * FROM messages WHERE user_id = ? ORDER BY created_at ASC, id ASC', [$userId]);
    $unread = qCount($pdo, "SELECT COUNT(*) FROM messages WHERE user_id = ? AND sender = 'user' AND read_by_admin = 0",
        [$userId]);
    tl_json([
        'user' => array_merge(tl_admin_user($user), tl_admin_message_user_summary($user)),
        'items' => array_map('tl_fmt_message', $rows),
        'unread_admin' => $unread, 'unread' => $unread,
    ]);
}
function h_admin_reply_message(string $userId): void {
    $auth = tl_require_admin();
    tl_admin_rate($auth['user']);
    $text = tl_validate_message_body(tl_body());
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    $message = tl_tx(function (PDO $pdo) use ($auth, $userId, $text) {
        $admin = tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        $user = q1($pdo, 'SELECT * FROM users WHERE id = ?', [$userId]);
        if ($user === null) throw errNotFound('user');
        $message = [
            'id' => tl_uuid(), 'user_id' => $userId, 'sender' => 'admin',
            'sender_id' => $admin['id'], 'body' => $text,
            'read_by_user' => 0, 'read_by_admin' => 1,
            'created_at' => tl_next_message_time($pdo, $userId),
        ];
        qExec($pdo, 'INSERT INTO messages (id, user_id, sender, sender_id, body, read_by_user, read_by_admin, created_at)
                     VALUES (?, ?, ?, ?, ?, 0, 1, ?)',
            [$message['id'], $userId, 'admin', $admin['id'], $text, $message['created_at']]);
        tl_notify($pdo, $userId, 'New message from support', $text, 'info');
        tl_audit($pdo, $admin, 'admin.message_reply', 'message', $message['id'],
            "support reply to {$user['email']}");
        return $message;
    });
    tl_json(['message' => tl_fmt_message($message)]);
}
function h_admin_messages_read(string $userId): void {
    $auth = tl_require_admin();
    tl_ensure_subscription_schema(tl_db(), tl_driver());
    tl_tx(function (PDO $pdo) use ($auth, $userId) {
        tl_revalidate($pdo, $auth['user'], (string)$auth['claims']['sid'], 'admin');
        if (q1($pdo, 'SELECT id FROM users WHERE id = ?', [$userId]) === null) throw errNotFound('user');
        qExec($pdo, "UPDATE messages SET read_by_admin = 1 WHERE user_id = ? AND sender = 'user'", [$userId]);
    });
    tl_json(['ok' => true, 'unread_admin' => 0, 'unread' => 0]);
}

function h_admin_audit_logs(): void {
    tl_require_admin();
    $pdo = tl_db();
    $where = [];
    $params = [];
    $search = tl_search();
    if ($search !== null) {
        $where[] = "(action LIKE ? ESCAPE '!' OR target_type LIKE ? ESCAPE '!' OR detail LIKE ? ESCAPE '!' OR actor_email LIKE ? ESCAPE '!')";
        array_push($params, $search, $search, $search, $search);
    }
    $whereSql = $where ? ' WHERE ' . implode(' AND ', $where) : '';
    $total = qCount($pdo, "SELECT COUNT(*) FROM audit_logs$whereSql", $params);
    [$limit, $offset] = tl_page_params();
    $rows = qAll($pdo, "SELECT * FROM audit_logs$whereSql ORDER BY created_at DESC LIMIT ? OFFSET ?", [...$params, $limit, $offset]);
    tl_json(tl_paginate(array_map('tl_fmt_audit', $rows), $total));
}
