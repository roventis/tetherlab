<?php
declare(strict_types=1);
/* Wire formatters (exact shared/types.ts shapes) + catalogue seed values
   copied from services/api/src/seed.rs. Seed = config only, no user data. */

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
    return $out;
}
function tl_fmt_product(array $p): array {
    return [
        'id' => $p['id'], 'name' => $p['name'], 'network' => $p['network'],
        'simulated_usdt_amount' => (float)$p['simulated_usdt_amount'],
        'demo_credit_cost' => (int)$p['demo_credit_cost'],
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
        'status' => $r['status'],
        'steps' => json_decode($r['steps_json'], true) ?: [],
        'created_at' => tl_iso((int)$r['created_at']),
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
function tl_fmt_plan(array $p): array {
    return [
        'id' => $p['id'], 'name' => $p['name'], 'tier' => 'pro',
        'duration_days' => (int)$p['duration_days'],
        'price_amount' => (string)$p['price_amount'], 'price_currency' => $p['price_currency'],
        'description' => $p['description'], 'active' => (bool)(int)$p['active'],
    ];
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
        'created_at' => tl_iso((int)$a['created_at']), 'updated_at' => tl_iso((int)$a['updated_at']),
    ];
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
/** F step log, same content as services/api/src/simulator.rs. */
function tl_F_steps(array $product): array {
    [$feeNote, $confirmNote] = match ($product['network']) {
        'trc20' => [
            'On TRON, transfers consume bandwidth/energy instead of a gas auction; TRC-20 USDT moves on mainnet would need TRX for fees. This charges fictional credits only.',
            'A real TRC-20 transfer is typically confirmed by solidified blocks in about a minute. No block exists here — this is a local step log, not a confirmation.',
        ],
        'erc20' => [
            'On Ethereum, an ERC-20 transfer pays gas priced in gwei; the sender needs ETH, not USDT, for fees. This charges fictional credits only.',
            'A real ERC-20 transfer finalizes after block confirmations on-chain. No block exists here — this is a local step log, not a confirmation.',
        ],
        default => [
            'On BNB Smart Chain, a BEP-20 transfer pays gas in BNB. This charges fictional credits only.',
            'A real BEP-20 transfer confirms within seconds on-chain. No block exists here — this is a local step log, not a confirmation.',
        ],
    };
    $amount = (float)$product['simulated_usdt_amount'];
    $amountStr = rtrim(rtrim(number_format($amount, 2, '.', ''), '0'), '.');
    return [
        ['label' => 'Created (local only)',
         'detail' => "$amountStr USDT on " . strtoupper($product['network']) . ' — fictional F value, not real USDT and not redeemable.',
         'at_offset_ms' => 0],
        ['label' => 'Credits debited',
         'detail' => ((int)$product['demo_credit_cost']) . ' fictional credits were debited atomically by the server. credits have no cash value.',
         'at_offset_ms' => 120],
        ['label' => 'Fee model explained', 'detail' => $feeNote, 'at_offset_ms' => 450],
        ['label' => 'Confirmation model explained', 'detail' => $confirmNote, 'at_offset_ms' => 900],
        ['label' => 'Completed',
         'detail' => 'Local run finished. Nothing was broadcast to any network; there is no transaction hash.',
         'at_offset_ms' => 1400],
    ];
}

/* ---------------- seed (config only; values from seed.rs) ---------------- */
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
function tl_seed_products(): array {
    // name, network, simulated amount, credit cost, icon, sort, description
    return [
        ['TRC20 Starter', 'trc20', 1000, 60, 'zap', 1, 'A 1,000 USDT TRC20 transfer flow. Fictional values, no blockchain interaction.'],
        ['TRC20 Volume', 'trc20', 5000, 250, 'layers', 2, 'A 5,000 USDT TRC20 transfer flow with fee and confirmation-step education.'],
        ['ERC20 Starter', 'erc20', 1000, 75, 'hexagon', 3, 'A 1,000 USDT ERC20 transfer flow, including gas-estimation education.'],
        ['ERC20 Volume', 'erc20', 5000, 320, 'boxes', 4, 'A 5,000 USDT ERC20 transfer flow with approval-step education.'],
        ['BEP20 Starter', 'bep20', 1000, 55, 'diamond', 5, 'A 1,000 USDT BEP20 transfer flow. Fictional values, no blockchain interaction.'],
        ['BEP20 Volume', 'bep20', 5000, 230, 'gem', 6, 'A 5,000 USDT BEP20 transfer flow with confirmation-step education.'],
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
/** Insert catalogue config if tables are empty. Never creates users/data. */
function tl_seed_catalogue(PDO $pdo): void {
    $now = tl_now();
    if (qCount($pdo, 'SELECT COUNT(*) FROM networks') === 0) {
        foreach (tl_seed_networks() as $n) {
            qExec($pdo, 'INSERT INTO networks (id, label, standard, testnet_name, chain_id, explorer_url, faucet_url, official_test_token_contract, official_test_token_note, enabled)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1)', $n);
        }
    }
    if (qCount($pdo, 'SELECT COUNT(*) FROM products') === 0) {
        foreach (tl_seed_products() as $p) {
            qExec($pdo, 'INSERT INTO products (id, name, network, simulated_usdt_amount, demo_credit_cost, description, icon, active, sort_order, created_at, updated_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?)',
                [tl_uuid(), $p[0], $p[1], $p[2], $p[3], $p[6], $p[4], $p[5], $now, $now]);
        }
    }
    if (qCount($pdo, 'SELECT COUNT(*) FROM plans') === 0) {
        qExec($pdo, 'INSERT INTO plans (id, name, tier, duration_days, price_amount, price_currency, description, active)
                     VALUES (?, ?, ?, ?, ?, ?, ?, 1)',
            [tl_uuid(), 'TETHERLAB Pro — 30 days', 'pro', 30, '10', 'USDT',
             'Software subscription access only. Payment never buys tokens or credits. Price is admin-configurable pricing until a real payment provider is connected.']);
    }
    if (q1($pdo, 'SELECT id FROM settings WHERE id = 1') === null) {
        qExec($pdo, 'INSERT INTO settings (id, data) VALUES (1, ?)', [json_encode(tl_seed_settings())]);
    }
}
