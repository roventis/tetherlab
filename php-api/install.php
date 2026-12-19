<?php
declare(strict_types=1);
/* TETHERLAB one-time installer.
   Creates tables, seeds ONLY catalogue config (6 packages, 3 networks,
   1 plan, settings — no demo users/data), creates the first super_admin
   with owner-chosen credentials, writes config.php with generated secrets,
   then locks itself (install.lock). Refuses to run when locked or when any
   user already exists. DELETE this file after installing. */

require __DIR__ . '/lib/core.php';
require __DIR__ . '/lib/domain.php';
require __DIR__ . '/lib/schema.php';


/* Self-contained same-host check so this single file can be re-uploaded
   over an older deployment: port-insensitive (SSL proxy may set
   HTTP_HOST=example.com:443 while Origin host has no port), IPv6-safe,
   hostless/"null" values skipped (null return). */
function install_normalize_host(?string $host): ?string {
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
function install_same_host_value(?string $value, ?string $httpHost): ?bool {
    if ($value === null) return null;
    $value = trim($value);
    if ($value === '' || $value === 'null') return null;
    $valueHost = install_normalize_host(parse_url($value, PHP_URL_HOST));
    if ($valueHost === null) return null;
    $host = install_normalize_host($httpHost);
    return $host !== null && $valueHost === $host;
}

$lockFile = __DIR__ . '/install.lock';
$configFile = __DIR__ . '/config.php';
$errors = [];
$done = false;

function install_page(array $errors, bool $done, bool $locked): void {
    header('Content-Type: text/html; charset=utf-8');
    header('X-Content-Type-Options: nosniff');
    header("Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'");
    $e = fn($s) => htmlspecialchars((string)$s, ENT_QUOTES, 'UTF-8');
    echo '<!doctype html><html><head><meta charset="utf-8"><title>TETHERLAB installer</title>'
        . '<style>body{font-family:system-ui,sans-serif;max-width:560px;margin:40px auto;padding:0 16px}'
        . 'label{display:block;margin:12px 0 4px}input{width:100%;padding:8px;box-sizing:border-box}'
        . '.err{background:#fee;border:1px solid #c00;padding:10px}.ok{background:#efe;border:1px solid #090;padding:10px}'
        . 'button{margin-top:16px;padding:10px 20px}</style></head><body><h1>TETHERLAB installer</h1>';
    if ($locked) {
        echo '<p class="err">Installer is locked (install.lock exists). Delete install.php from the server.</p>';
    } elseif ($done) {
        echo '<p class="ok">Installed. Catalogue config seeded and super administrator created.<br>'
            . '<strong>Now delete install.php from the server.</strong> '
            . 'Check <code>/api/health</code>, then sign in with the admin account you just created.</p>';
    } else {
        foreach ($errors as $err) echo '<p class="err">' . $e($err) . '</p>';
        echo '<p>Creates the database tables, seeds catalogue configuration only '
            . '(no demo accounts or data), and creates your super administrator.</p>'
            . '<form method="post">'
            . '<h2>Database (InfinityFree MySQL)</h2>'
            . '<label>MySQL host<input name="host" required placeholder="sqlXXX.infinityfree.com"></label>'
            . '<label>Database name<input name="dbname" required></label>'
            . '<label>Database username<input name="username" required></label>'
            . '<label>Database password<input name="db_password" type="password" required></label>'
            . '<h2>Super administrator (your choice)</h2>'
            . '<label>Full name<input name="admin_name" required></label>'
            . '<label>Email<input name="admin_email" type="email" required></label>'
            . '<label>Password (10+ chars, upper, lower, number)<input name="admin_password" type="password" required></label>'
            . '<label>Confirm password<input name="admin_password2" type="password" required></label>'
            . '<h2>Options</h2>'
            . '<label>Cookie path<input name="cookie_path" value="/api"></label>'
            . '<label>Allowed CORS origins (comma separated, blank = same host only)<input name="cors_origins"></label>'
            . '<button type="submit">Install TETHERLAB</button></form>';
    }
    echo '</body></html>';
}

if (is_file($lockFile)) {
    install_page([], false, true);
    exit;
}

if (($_SERVER['REQUEST_METHOD'] ?? 'GET') === 'POST') {
    // Same-host check when a browser sends Origin/Referer.
    $host = $_SERVER['HTTP_HOST'] ?? '';
    foreach (['HTTP_ORIGIN', 'HTTP_REFERER'] as $h) {
        // Port-insensitive same-host check (SSL proxy may add :443 to
        // HTTP_HOST); hostless/"null" values are skipped.
        if (install_same_host_value($_SERVER[$h] ?? null, $host) === false) {
            $errors[] = 'origin not allowed';
            break;
        }
    }
    $driver = ($_POST['driver'] ?? 'mysql') === 'sqlite' ? 'sqlite' : 'mysql';
    $adminName = trim((string)($_POST['admin_name'] ?? ''));
    $adminEmail = strtolower(trim((string)($_POST['admin_email'] ?? '')));
    $adminPassword = (string)($_POST['admin_password'] ?? '');
    if (strlen($adminName) < 2 || strlen($adminName) > 120) $errors[] = 'admin full name is required';
    if (!tl_valid_email($adminEmail)) $errors[] = 'enter a valid admin email address';
    $issues = tl_password_issues($adminPassword);
    if ($issues) $errors[] = 'admin password needs ' . implode(', ', $issues);
    if ($adminPassword !== (string)($_POST['admin_password2'] ?? '')) $errors[] = 'admin passwords do not match';

    if (!$errors) {
        try {
            if ($driver === 'sqlite') {
                $sqlitePath = (string)($_POST['sqlite_path'] ?? (__DIR__ . '/tetherlab.sqlite'));
                $pdo = new PDO('sqlite:' . $sqlitePath, null, null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
                $pdo->exec('PRAGMA journal_mode=WAL');
                $config = ['driver' => 'sqlite', 'sqlite_path' => $sqlitePath];
            } else {
                $dsn = sprintf('mysql:host=%s;port=%d;dbname=%s;charset=utf8mb4',
                    trim((string)($_POST['host'] ?? '')), (int)($_POST['port'] ?? 3306), trim((string)($_POST['dbname'] ?? '')));
                $pdo = new PDO($dsn, trim((string)($_POST['username'] ?? '')), (string)($_POST['db_password'] ?? ''), [
                    PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_EMULATE_PREPARES => false,
                ]);
                $config = [
                    'driver' => 'mysql', 'host' => trim((string)$_POST['host']),
                    'port' => (int)($_POST['port'] ?? 3306), 'dbname' => trim((string)$_POST['dbname']),
                    'username' => trim((string)$_POST['username']), 'password' => (string)$_POST['db_password'],
                ];
            }
            $pdo->setAttribute(PDO::ATTR_DEFAULT_FETCH_MODE, PDO::FETCH_ASSOC);
            tl_create_schema($pdo, $driver);
            if (qCount($pdo, 'SELECT COUNT(*) FROM users') > 0) {
                $errors[] = 'users already exist; installer refused (delete install.php)';
            } else {
                $now = tl_now();
                $adminId = tl_uuid();
                // Transaction: seed config + first super admin, or nothing.
                if ($driver === 'sqlite') $pdo->exec('BEGIN IMMEDIATE'); else $pdo->beginTransaction();
                try {
                    tl_seed_catalogue($pdo);
                    qExec($pdo, 'INSERT INTO users (id, email, full_name, role, status, email_verified, auth_provider, password_hash, auth_version, subscription_tier, subscription_expires_at, created_at, last_login_at)
                                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, NULL)',
                        [$adminId, $adminEmail, $adminName, 'super_admin', 'active', 1, 'local',
                         tl_hash_password($adminPassword), 0, 'pro', $now]);
                    qExec($pdo, 'INSERT INTO wallets (user_id, demo_credit_balance, updated_at) VALUES (?, 0, ?)', [$adminId, $now]);
                    tl_audit($pdo, ['id' => $adminId, 'email' => $adminEmail], 'auth.bootstrap_admin', 'user', $adminId,
                        'first administrator created via installer');
                    if ($driver === 'sqlite') $pdo->exec('COMMIT'); else $pdo->commit();
                } catch (Throwable $ex) {
                    try { if ($driver === 'sqlite') $pdo->exec('ROLLBACK'); elseif ($pdo->inTransaction()) $pdo->rollBack(); } catch (Throwable) {}
                    throw $ex;
                }
                $cors = array_values(array_filter(array_map('trim', explode(',', (string)($_POST['cors_origins'] ?? '')))));
                $config += [
                    'jwt_secret' => bin2hex(random_bytes(32)),
                    // Generated, known only from config.php. Webhook grants
                    // require an HMAC with this secret; rotate by editing config.
                    'webhook_secret' => bin2hex(random_bytes(32)),
                    'cookie_path' => trim((string)($_POST['cookie_path'] ?? '/api')) ?: '/api',
                    'cookie_secure' => null, // null = Secure when HTTPS
                    'cors_origins' => $cors,
                    'trusted_proxy' => false,
                    'payment_provider' => 'local_test_double',
                    'base_path' => '',
                ];
                $php = "<?php\n// TETHERLAB config — generated by install.php. Never commit or share.\n"
                    . "if (!defined('TL_CONFIG_ACCESS')) { http_response_code(403); exit; }\n"
                    . 'return ' . var_export($config, true) . ";\n";
                if (file_put_contents($configFile, $php, LOCK_EX) === false) {
                    $errors[] = 'could not write config.php (check directory permissions)';
                } else {
                    @chmod($configFile, 0600);
                    file_put_contents($lockFile, gmdate('c') . "\n", LOCK_EX);
                    @chmod($lockFile, 0600);
                    $done = true;
                }
            }
        } catch (Throwable $ex) {
            error_log('tetherlab installer: ' . $ex->getMessage());
            $errors[] = 'installation failed: check database credentials and that the database exists, then retry';
        }
    }
}

install_page($errors, $done, false);
