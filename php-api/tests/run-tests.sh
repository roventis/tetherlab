#!/usr/bin/env bash
# TETHERLAB php-api endpoint tests: fresh installer (SQLite) + built-in
# server + curl. Usage: PHP=/path/to/php bash tests/run-tests.sh
set -u
PHP="${PHP:-php}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d)"
PORT="${PORT:-18099}"
BASE="http://127.0.0.1:$PORT/api"
PASS=0; FAIL=0
cleanup() { kill "$SERVER_PID" 2>/dev/null; rm -rf "$TMP"; }
trap cleanup EXIT

mkdir -p "$TMP/api"
cp -r "$ROOT"/index.php "$ROOT"/install.php "$ROOT"/lib "$TMP/api/"
cat > "$TMP/router.php" <<'ROUTER'
<?php
$path = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);
$file = $_SERVER['DOCUMENT_ROOT'] . $path;
if ($path !== '/' && is_file($file)) return false; // real file (install.php)
require $_SERVER['DOCUMENT_ROOT'] . '/api/index.php';
ROUTER
"$PHP" -S "127.0.0.1:$PORT" -t "$TMP" "$TMP/router.php" >"$TMP/server.log" 2>&1 &
SERVER_PID=$!
for i in $(seq 1 50); do curl -s -o /dev/null "$BASE/health" && break; sleep 0.2; done

# req METHOD PATH [JSON] [extra curl args...] -> sets STATUS, BODY, HEADERS
req() {
  local method="$1" path="$2" json="${3:-}"; shift 3 || shift $#
  local args=(-s -D "$TMP/headers" -o "$TMP/body" -w '%{http_code}' -X "$method")
  [ -n "$json" ] && args+=(-H 'content-type: application/json' -d "$json")
  STATUS="$(curl "${args[@]}" "$@" "$BASE$path")"
  BODY="$(cat "$TMP/body")"; HEADERS="$(cat "$TMP/headers")"
}
jget() { python3 -c "import json,sys; d=json.load(open('$TMP/body')); print(eval(sys.argv[1]))" "$1" 2>/dev/null; }
check() { # name expected actual
  if [ "$2" = "$3" ]; then PASS=$((PASS+1)); echo "ok   $1";
  else FAIL=$((FAIL+1)); echo "FAIL $1: expected [$2] got [$3] body=$BODY"; fi
}
check_contains() { # name needle haystack
  case "$3" in *"$2"*) PASS=$((PASS+1)); echo "ok   $1";;
    *) FAIL=$((FAIL+1)); echo "FAIL $1: [$2] not in [$3]";; esac
}

echo "== installer (fresh, sqlite) =="
# Preflight diagnostics visible before install.
curl -s "$BASE/install.php" > "$TMP/body"; BODY="$(cat "$TMP/body")"
check_contains "installer preflight shown" "Preflight checks" "$BODY"
check_contains "installer preflight pdo_mysql" "pdo_mysql extension" "$BODY"
check_contains "installer preflight writable" "api directory writable" "$BODY"
# Bad MySQL connect: exact stage/SQLSTATE shown, secret never leaked,
# non-secret fields repopulated for retry.
curl -s -X POST "$BASE/install.php" \
  --data-urlencode "host=127.0.0.1" --data-urlencode "port=1" \
  --data-urlencode "dbname=nope_db" --data-urlencode "username=nope_user" \
  --data-urlencode "db_password=WrongSecret123" \
  --data-urlencode "admin_name=Test Admin" --data-urlencode "admin_email=admin@example.com" \
  --data-urlencode "admin_password=AdminPass123" --data-urlencode "admin_password2=AdminPass123" \
  --data-urlencode "cookie_path=/api" > "$TMP/body"
BODY="$(cat "$TMP/body")"
check_contains "installer diag stage connect" "installation failed at stage: connect" "$BODY"
check_contains "installer diag SQLSTATE" "SQLSTATE" "$BODY"
case "$BODY" in *WrongSecret123*) check "installer diag no secret leak" no yes;; *) check "installer diag no secret leak" no no;; esac
check_contains "installer repopulates host" 'value="127.0.0.1"' "$BODY"
check_contains "installer repopulates dbname" 'value="nope_db"' "$BODY"

# Cross-origin installer POST must be rejected (same-host security kept).
STATUS="$(curl -s -o "$TMP/body" -w '%{http_code}' -X POST "$BASE/install.php" \
  -H 'Origin: https://evil.com' -H 'Referer: https://evil.com/install.php' \
  --data-urlencode "driver=sqlite" --data-urlencode "sqlite_path=$TMP/test.sqlite" \
  --data-urlencode "admin_name=Test Admin" --data-urlencode "admin_email=admin@example.com" \
  --data-urlencode "admin_password=AdminPass123" --data-urlencode "admin_password2=AdminPass123" \
  --data-urlencode "cookie_path=/api")"
BODY="$(cat "$TMP/body")"
check_contains "installer cross-origin rejected" "origin not allowed" "$BODY"
# InfinityFree SSL proxy: HTTP_HOST carries :443, Origin/Referer do not.
# Hostless "null" Origin is skipped. This install must succeed.
STATUS="$(curl -s -o "$TMP/body" -w '%{http_code}' -X POST "$BASE/install.php" \
  -H 'Host: tetherlab.gt.tc:443' -H 'Origin: https://tetherlab.gt.tc' \
  -H 'Referer: https://tetherlab.gt.tc/api/install.php' \
  --data-urlencode "driver=sqlite" --data-urlencode "sqlite_path=$TMP/test.sqlite" \
  --data-urlencode "admin_name=Test Admin" --data-urlencode "admin_email=admin@example.com" \
  --data-urlencode "admin_password=AdminPass123" --data-urlencode "admin_password2=AdminPass123" \
  --data-urlencode "cookie_path=/api")"
BODY="$(cat "$TMP/body")"
check "installer 200" 200 "$STATUS"
check_contains "installer success" "Installed" "$BODY"
[ -f "$TMP/api/config.php" ] && check "config.php written" yes yes || check "config.php written" yes no
[ -f "$TMP/api/install.lock" ] && check "install.lock written" yes yes || check "install.lock written" yes no
curl -s "$BASE/install.php" > "$TMP/body"; BODY="$(cat "$TMP/body")"
check_contains "installer locked on revisit" "locked" "$BODY"
STATUS="$(curl -s -o /dev/null -w '%{http_code}' "$BASE/config.php")"
check "config.php direct access 403" 403 "$STATUS"

echo "== public =="
req GET /health; check "health 200" 200 "$STATUS"
check "health database_ready" True "$(jget "d['database_ready']")"
req GET /config/public; check "public config 200" 200 "$STATUS"
check "auth_mode local" local "$(jget "d['auth_mode']")"
check "firebase null" None "$(jget "d['firebase']")"
check "3 networks" 3 "$(jget "len(d['networks'])")"
check "broadcast unavailable" False "$(jget "d['networks'][0]['broadcast_available']")"
req OPTIONS /health "" -H 'Origin: http://127.0.0.1'
check_contains "CORS same-host ignores port" "Access-Control-Allow-Origin: http://127.0.0.1" "$HEADERS"
req OPTIONS /health "" -H 'Origin: https://evil.com'
case "$HEADERS" in *"Access-Control-Allow-Origin"*) check "CORS evil origin rejected" no yes;; *) check "CORS evil origin rejected" no no;; esac
req GET /nope; check "unknown route 404" 404 "$STATUS"
check "error shape code" not_found "$(jget "d['error']['code']")"
req DELETE /health; check "wrong method 405" 405 "$STATUS"

echo "== register / login / session =="
req POST /auth/register '{"full_name":"Test User","email":"user@example.com","password":"UserPass123","client_type":"browser","device":{"os":"Windows","os_version":"11","device_name":"TEST-PC","app_version":"0.1.19","arch":"x86_64","ram_mb":16384,"screen":"1920x1080","timezone":"Asia/Kolkata","language":"en-IN","mac":"AA:BB","serial":"SECRET"}}' -c "$TMP/user.jar"
check "register 200" 200 "$STATUS"
USER_TOKEN="$(jget "d['token']")"; USER_ID="$(jget "d['user']['id']")"
check "register role user" user "$(jget "d['user']['role']")"
check "register free tier" free "$(jget "d['user']['subscription_tier']")"
check_contains "refresh cookie httponly" "tetherlab_refresh=" "$HEADERS"
check_contains "cookie HttpOnly" "HttpOnly" "$HEADERS"
check_contains "cookie SameSite=Lax" "SameSite=Lax" "$HEADERS"
check_contains "cookie Path=/api" "Path=/api" "$HEADERS"
req POST /auth/register '{"full_name":"Dup User","email":"user@example.com","password":"UserPass123","client_type":"browser"}'
check "duplicate register generic 400" 400 "$STATUS"
req POST /auth/register '{"full_name":"Weak User","email":"weak@example.com","password":"weak","client_type":"browser"}'
check "weak password 400" 400 "$STATUS"
req POST /auth/login '{"email":"user@example.com","password":"WrongPass123","client_type":"browser"}'
check "wrong password 401" 401 "$STATUS"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "me 200" 200 "$STATUS"; check "me email" user@example.com "$(jget "d['user']['email']")"
req GET /auth/me; check "me without token 401" 401 "$STATUS"
req PATCH /auth/me '{"full_name":"Renamed User"}' -H "authorization: Bearer $USER_TOKEN"
check "update me" "Renamed User" "$(jget "d['user']['full_name']")"

echo "== catalogue / run insufficient =="
req GET /catalogue/products "" -H "authorization: Bearer $USER_TOKEN"
check "no demo products seeded" 0 "$(jget "d['total']")"
req POST /auth/login '{"email":"admin@example.com","password":"AdminPass123","client_type":"admin-browser"}' -c "$TMP/admin.jar"
ADMIN_TOKEN="$(jget "d['token']")"
req POST /admin/products '{"name":"Test TRC20 Pack","network":"trc20","simulated_usdt_amount":1000,"demo_credit_cost":60,"description":"admin-created test product","icon":"zap"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin creates product" 200 "$STATUS"
PRODUCT_ID="$(jget "d['product']['id']")"; PRODUCT_COST=60
# Regression: Admin Products search 500'd on live MySQL (ESCAPE backslash
# swallowed placeholders; SQLite passed). Search must work + stay literal.
req POST /admin/products '{"name":"FLASH Starter Pack","network":"erc20","simulated_usdt_amount":500,"demo_credit_cost":30,"description":"search regression","icon":"zap"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin creates FLASH product" 200 "$STATUS"
req GET "/admin/products?search=Starter" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin products search Starter 200" 200 "$STATUS"
check "admin products search Starter hits" 1 "$(jget "d['total']")"
req GET "/admin/products?search=FLASH" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin products search FLASH hits" 1 "$(jget "d['total']")"
req GET "/admin/products?search=%25" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin products search literal percent" 0 "$(jget "d['total']")"
req GET "/admin/products?search=_" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin products search literal underscore" 0 "$(jget "d['total']")"
req GET "/catalogue/products?search=FLASH" "" -H "authorization: Bearer $USER_TOKEN"
check "catalogue search FLASH hits" 1 "$(jget "d['total']")"
if grep -rn "ESCAPE '\\\\'" "$ROOT/lib" >/dev/null; then check "no MySQL-breaking LIKE escape" no yes; else check "no MySQL-breaking LIKE escape" no no; fi
# MySQL DDL implicitly commits: schema ensures must never run inside the
# login/register transaction (tl_record_device is called inside it).
# SQLite DDL is transactional, so only this static guard + a MariaDB
# login run can catch a regression (v0.1.19-v0.1.25 live login 500).
if sed -n '/^function tl_record_device/,/^}/p' "$ROOT/lib/core.php" | grep -q "tl_ensure_"; then check "no schema DDL inside auth tx" no yes; else check "no schema DDL inside auth tx" no no; fi
check "login/register/google/admin-google ensure device schema pre-tx" 4 "$(grep -c 'tl_ensure_user_device_schema(tl_db()' "$ROOT/lib/handlers.php")"
req POST /simulations "{\"product_id\":\"$PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN"
check "run without idempotency key 400" 400 "$STATUS"
req POST /simulations "{\"product_id\":\"$PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: run-1"
check "run insufficient 402" 402 "$STATUS"
check "insufficient code" insufficient_demo_credits "$(jget "d['error']['code']")"
req GET /wallet "" -H "authorization: Bearer $USER_TOKEN"
check "new wallet 0" 0 "$(jget "d['wallet']['demo_credit_balance']")"

echo "== admin grant + run success + idempotency =="
req POST /auth/login '{"email":"admin@example.com","password":"AdminPass123","client_type":"admin-browser"}' -c "$TMP/admin.jar"
check "admin login 200" 200 "$STATUS"
ADMIN_TOKEN="$(jget "d['token']")"
check "admin is super_admin" super_admin "$(jget "d['user']['role']")"
check_contains "admin cookie separate" "tetherlab_admin_refresh=" "$HEADERS"
req POST /admin/credits/adjust "{\"user_id\":\"$USER_ID\",\"amount\":500,\"reason\":\"test grant\"}" \
  -H "authorization: Bearer $ADMIN_TOKEN" -H "idempotency-key: grant-1"
check "adjust 200" 200 "$STATUS"; check "balance 500" 500 "$(jget "d['wallet']['demo_credit_balance']")"
req POST /admin/credits/adjust "{\"user_id\":\"$USER_ID\",\"amount\":500,\"reason\":\"test grant\"}" \
  -H "authorization: Bearer $ADMIN_TOKEN" -H "idempotency-key: grant-1"
check "adjust replay no double grant" 500 "$(jget "d['wallet']['demo_credit_balance']")"
req POST /simulations "{\"product_id\":\"$PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: run-2"
check "run success 200" 200 "$STATUS"
check "run mode local" local_simulation "$(jget "d['run']['mode']")"
check_contains "run TL- reference" "TL-" "$(jget "d['run']['reference']")"
# Buying creates a PENDING order (credits held), single pending step.
check "buy creates pending order" pending "$(jget "d['run']['status']")"
check "pending order steps" 1 "$(jget "len(d['run']['steps'])")"
check "pending step label" "Pending admin review" "$(jget "d['run']['steps'][0]['label']")"
ORDER_ID="$(jget "d['run']['id']")"
BAL_AFTER_RUN="$(jget "d['wallet']['demo_credit_balance']")"
check "balance deducted" $((500 - PRODUCT_COST)) "$BAL_AFTER_RUN"
req POST /simulations "{\"product_id\":\"$PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: run-2"
check "run replay same balance" "$BAL_AFTER_RUN" "$(jget "d['wallet']['demo_credit_balance']")"
req GET /simulations "" -H "authorization: Bearer $USER_TOKEN"
check "1 simulation listed" 1 "$(jget "d['total']")"
req GET /wallet/ledger "" -H "authorization: Bearer $USER_TOKEN"
check "ledger has grant+spend" 2 "$(jget "d['total']")"
req GET /dashboard "" -H "authorization: Bearer $USER_TOKEN"
check "dashboard runs" 1 "$(jget "d['total_simulation_runs']")"
req GET /testnet/records "" -H "authorization: Bearer $USER_TOKEN"
check "testnet records empty" 0 "$(jget "len(d['items'])")"
req GET /notifications "" -H "authorization: Bearer $USER_TOKEN"
check "notifications exist" True "$(jget "d['total']>=2")"
req POST /notifications/read-all '{}' -H "authorization: Bearer $USER_TOKEN"
check "read-all ok" True "$(jget "d['ok']")"
req GET "/notifications?search=Order%20pending" "" -H "authorization: Bearer $USER_TOKEN"
check "order pending notification" True "$(jget "any(i['title']=='Order pending' and 'in-app only' in i['body'] and 'external wallet' in i['body'] for i in d['items'])")"

echo "== pending orders: admin complete / reject refunds =="
req POST "/admin/orders/$ORDER_ID/review" '{"action":"complete"}' -H "authorization: Bearer $USER_TOKEN"
check "non-admin order review 403" 403 "$STATUS"
# (Invalid-action / missing-order / own-order cases are covered by the
# Rust unit tests; admin mutations here are kept minimal because the
# suite shares the 60/min admin rate limit.)
req POST "/admin/orders/$ORDER_ID/review" '{"action":"complete"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin completes order" completed "$(jget "d['run']['status']")"
check "complete keeps held credits spent" "$BAL_AFTER_RUN" "$(jget "d['wallet']['demo_credit_balance']")"
req POST "/admin/orders/$ORDER_ID/review" '{"action":"reject"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "double review completed 409" 409 "$STATUS"
check "double review code" already_reviewed "$(jget "d['error']['code']")"
# Second buy -> pending again; reject refunds the held credits.
req POST /simulations "{\"product_id\":\"$PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: run-3"
check "second buy pending" pending "$(jget "d['run']['status']")"
ORDER2_ID="$(jget "d['run']['id']")"
check "second buy holds credits" $((BAL_AFTER_RUN - PRODUCT_COST)) "$(jget "d['wallet']['demo_credit_balance']")"
req GET "/admin/users/$USER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "detail pending order first" "$ORDER2_ID" "$(jget "d['recent']['runs'][0]['id']")"
check "detail pending order status" pending "$(jget "d['recent']['runs'][0]['status']")"
req POST "/admin/orders/$ORDER2_ID/review" '{"action":"reject"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin rejects order" refunded "$(jget "d['run']['status']")"
check "reject refunds held credits" "$BAL_AFTER_RUN" "$(jget "d['wallet']['demo_credit_balance']")"
req GET "/wallet/ledger?status=refund_simulation" "" -H "authorization: Bearer $USER_TOKEN"
check "refund ledger entry" 1 "$(jget "d['total']")"
check "refund ledger amount" "$PRODUCT_COST" "$(jget "d['items'][0]['amount']")"
req GET "/notifications?search=Order" "" -H "authorization: Bearer $USER_TOKEN"
check "order completed notification" True "$(jget "any(i['title']=='Order completed' for i in d['items'])")"
check "order rejected notification" True "$(jget "any(i['title'].startswith('Order rejected') and 'refunded' in i['body'] for i in d['items'])")"
req GET "/admin/audit-logs?search=order_review" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "order review audit logged" True "$(jget "d['total']>=2")"

echo "== credit purchase: wallet settings + evidence + review =="
PNG_B64="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII="
HASH1="$(printf 'a%.0s' $(seq 1 64))"
HASH2="$(printf 'b%.0s' $(seq 1 64))"
HASH3="$(printf 'c%.0s' $(seq 1 64))"
WALLET_ADDR="TTestWalletAddress1234567890abc"
req GET /config/public
check "payment wallet empty by default" "" "$(jget "d['settings']['payment_wallet_address']")"
check "payment network empty by default" "" "$(jget "d['settings']['payment_wallet_network']")"
# Purchase before wallet configured: clear 409, nothing created.
req POST /wallet/credit-requests "{\"amount\":100,\"reason\":\"need more credits\",\"tx_hash\":\"$HASH1\",\"screenshot_base64\":\"$PNG_B64\",\"screenshot_mime\":\"image/png\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-nowallet"
check "purchase without wallet 409" 409 "$STATUS"
check "purchase without wallet code" payment_wallet_not_configured "$(jget "d['error']['code']")"
# Admin sets wallet (super only, validated); public config exposes it.
req PATCH /admin/settings "{\"payment_wallet_address\":\"$WALLET_ADDR\",\"payment_wallet_network\":\"trc20\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "set payment wallet 200" 200 "$STATUS"
check "wallet network normalized" TRC20 "$(jget "d['settings']['payment_wallet_network']")"
req GET /config/public
check "public config wallet address" "$WALLET_ADDR" "$(jget "d['settings']['payment_wallet_address']")"
check "public config wallet network" TRC20 "$(jget "d['settings']['payment_wallet_network']")"
req PATCH /admin/settings '{"payment_wallet_network":"XXX20"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "invalid wallet network 400" 400 "$STATUS"
req PATCH /admin/settings '{"payment_wallet_address":"has spaces in it"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "invalid wallet address 400" 400 "$STATUS"
# Valid purchase: 100 credits = 100 USDT, snapshot + evidence stored.
req POST /wallet/credit-requests "{\"amount\":100,\"reason\":\"need more credits\",\"tx_hash\":\"$HASH1\",\"screenshot_base64\":\"$PNG_B64\",\"screenshot_mime\":\"image/png\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-1"
check "credit request 200" 200 "$STATUS"
CR_ID="$(jget "d['request']['id']")"
check "usdt_amount equals amount" 100 "$(jget "d['request']['usdt_amount']")"
check "tx_hash stored" "$HASH1" "$(jget "d['request']['tx_hash']")"
check "wallet snapshot stored" "$WALLET_ADDR" "$(jget "d['request']['wallet_address_shown']")"
check "network snapshot stored" TRC20 "$(jget "d['request']['payment_network']")"
check "has_screenshot true" True "$(jget "d['request']['has_screenshot']")"
case "$BODY" in *screenshot_file*|*private_uploads*) check "no screenshot path exposed" no yes;; *) check "no screenshot path exposed" no no;; esac
# Idempotent replay: same key + same evidence returns the same request.
req POST /wallet/credit-requests "{\"amount\":100,\"reason\":\"need more credits\",\"tx_hash\":\"$HASH1\",\"screenshot_base64\":\"$PNG_B64\",\"screenshot_mime\":\"image/png\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-1"
check "credit request replay same id" "$CR_ID" "$(jget "d['request']['id']")"
# Duplicate tx hash (new key, different case) blocked.
HASH1_UPPER="$(printf 'A%.0s' $(seq 1 64))"
req POST /wallet/credit-requests "{\"amount\":100,\"reason\":\"again\",\"tx_hash\":\"$HASH1_UPPER\",\"screenshot_base64\":\"$PNG_B64\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-dup"
check "duplicate tx_hash 409" 409 "$STATUS"
check "duplicate tx_hash code" duplicate_tx_hash "$(jget "d['error']['code']")"
# Required evidence + format validation.
req POST /wallet/credit-requests "{\"amount\":10,\"reason\":\"x\",\"tx_hash\":\"$HASH2\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-noshot"
check "missing screenshot 400" 400 "$STATUS"
req POST /wallet/credit-requests "{\"amount\":10,\"reason\":\"x\",\"screenshot_base64\":\"$PNG_B64\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-nohash"
check "missing tx_hash 400" 400 "$STATUS"
req POST /wallet/credit-requests "{\"amount\":10,\"reason\":\"x\",\"tx_hash\":\"not-a-hash\",\"screenshot_base64\":\"$PNG_B64\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-badhash"
check "bad tx_hash format 400" 400 "$STATUS"
NOTIMG_B64="$(printf 'hello not an image' | base64 | tr -d '\n')"
req POST /wallet/credit-requests "{\"amount\":10,\"reason\":\"x\",\"tx_hash\":\"$HASH2\",\"screenshot_base64\":\"$NOTIMG_B64\",\"screenshot_mime\":\"image/png\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-badmime"
check "invalid screenshot mime 400" 400 "$STATUS"
python3 -c "
import base64, json
big = base64.b64encode(b'\\x89PNG' + b'0' * (5*1024*1024)).decode()
open('$TMP/big.json','w').write(json.dumps({'amount':10,'reason':'x','tx_hash':'$HASH2','screenshot_base64':big}))
"
STATUS="$(curl -s -o "$TMP/body" -w '%{http_code}' -X POST "$BASE/wallet/credit-requests" \
  -H 'content-type: application/json' -H "authorization: Bearer $USER_TOKEN" \
  -H "idempotency-key: cr-big" --data-binary @"$TMP/big.json")"
BODY="$(cat "$TMP/body")"
check "oversize screenshot 413" 413 "$STATUS"
# Multipart variant also accepted.
printf '%s' "$PNG_B64" | base64 -d > "$TMP/shot.png"
STATUS="$(curl -s -o "$TMP/body" -w '%{http_code}' -X POST "$BASE/wallet/credit-requests" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: cr-multi" \
  -F amount=10 -F reason="multipart purchase" -F tx_hash="$HASH2" \
  -F screenshot=@"$TMP/shot.png;type=image/png")"
BODY="$(cat "$TMP/body")"
check "multipart purchase 200" 200 "$STATUS"
check "multipart has_screenshot" True "$(jget "d['request']['has_screenshot']")"
CR2_ID="$(jget "d['request']['id']")"
# Admin list + screenshot serving (admin only).
req GET /admin/credit-requests "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin sees requester" user@example.com "$(jget "[i for i in d['items'] if i['id']=='$CR_ID'][0]['requester_email']")"
check "admin sees usdt" 100 "$(jget "[i for i in d['items'] if i['id']=='$CR_ID'][0]['usdt_amount']")"
check "admin duplicate flag false" False "$(jget "[i for i in d['items'] if i['id']=='$CR_ID'][0]['tx_hash_duplicate']")"
STATUS="$(curl -s -D "$TMP/headers" -o "$TMP/shot-out.png" -w '%{http_code}' \
  -H "authorization: Bearer $ADMIN_TOKEN" "$BASE/admin/credit-requests/$CR_ID/screenshot")"
HEADERS="$(cat "$TMP/headers")"
check "admin screenshot 200" 200 "$STATUS"
check_contains "admin screenshot png type" "image/png" "$HEADERS"
cmp -s "$TMP/shot.png" "$TMP/shot-out.png" && check "admin screenshot bytes match" yes yes || check "admin screenshot bytes match" yes no
check_contains "private uploads deny-all htaccess" "Require all denied" "$(cat "$TMP/api/private_uploads/.htaccess" 2>/dev/null)"
req GET "/admin/credit-requests/$CR_ID/screenshot" "" -H "authorization: Bearer $USER_TOKEN"
check "non-admin screenshot 403" 403 "$STATUS"
req GET "/admin/credit-requests/$CR_ID/screenshot"
check "anonymous screenshot 401" 401 "$STATUS"
# Reject needs a reason; rejected request cannot be re-reviewed.
req POST "/admin/credit-requests/$CR2_ID/review" '{"approve":false,"note":""}' -H "authorization: Bearer $ADMIN_TOKEN"
check "reject without reason 400" 400 "$STATUS"
req POST "/admin/credit-requests/$CR2_ID/review" '{"approve":false,"note":"payment not received"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "reject with reason 200" rejected "$(jget "d['request']['status']")"
req POST "/admin/credit-requests/$CR2_ID/review" '{"approve":true,"note":"ok"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "re-review rejected 409" 409 "$STATUS"
# Approve grants exactly once.
req POST "/admin/credit-requests/$CR_ID/review" '{"approve":true,"note":"ok"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "review approved" approved "$(jget "d['request']['status']")"
req POST "/admin/credit-requests/$CR_ID/review" '{"approve":true,"note":"again"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "re-review 409" 409 "$STATUS"
req GET /wallet "" -H "authorization: Bearer $USER_TOKEN"
check "balance +100" $((BAL_AFTER_RUN + 100)) "$(jget "d['wallet']['demo_credit_balance']")"

echo "== RBAC =="
req GET /admin/stats "" -H "authorization: Bearer $USER_TOKEN"
check "user admin stats 403" 403 "$STATUS"
req POST /auth/register '{"full_name":"Second User","email":"second@example.com","password":"SecondPass123","client_type":"browser"}'
SECOND_ID="$(jget "d['user']['id']")"
req PATCH "/admin/users/$SECOND_ID" '{"role":"admin"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "promote to admin" admin "$(jget "d['user']['role']")"
req POST /auth/login '{"email":"second@example.com","password":"SecondPass123","client_type":"admin-browser"}'
PLAIN_ADMIN_TOKEN="$(jget "d['token']")"
req GET /admin/stats "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin stats 200" 200 "$STATUS"
req PATCH /admin/settings '{"announcement_banner":"hi"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin settings PATCH 403" 403 "$STATUS"
req POST /admin/credits/adjust "{\"user_id\":\"$USER_ID\",\"amount\":10,\"reason\":\"nope nope\"}" \
  -H "authorization: Bearer $PLAIN_ADMIN_TOKEN" -H "idempotency-key: grant-x"
check "plain admin adjust 403" 403 "$STATUS"
req PATCH "/admin/users/$USER_ID" '{"role":"admin"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin role change 403" 403 "$STATUS"
req PATCH "/admin/users/$USER_ID" '{"status":"suspended"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin suspend user 200" 200 "$STATUS"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "suspended session rejected" 401 "$STATUS"
req PATCH "/admin/users/$USER_ID" '{"status":"active"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "super reactivates" 200 "$STATUS"
req POST /auth/login '{"email":"user@example.com","password":"UserPass123","client_type":"browser"}' -c "$TMP/user.jar"
USER_TOKEN="$(jget "d['token']")"

echo "== admin CRUD =="
req POST /admin/products '{"name":"Test Pack","network":"bep20","simulated_usdt_amount":10,"demo_credit_cost":5,"description":"t","icon":"zap"}' \
  -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "create product" 200 "$STATUS"; NEW_PRODUCT="$(jget "d['product']['id']")"
req PATCH "/admin/products/$NEW_PRODUCT" '{"active":false}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "update product" False "$(jget "d['product']['active']")"
req GET /admin/products "" -H "authorization: Bearer $ADMIN_TOKEN"
IDS="$(python3 -c "import json; d=json.load(open('$TMP/body')); print(json.dumps({'ids':[i['id'] for i in d['items']]}))")"
req POST /admin/products/reorder "$IDS" -H "authorization: Bearer $ADMIN_TOKEN"
check "reorder ok" True "$(jget "d['ok']")"
req POST /admin/products/reorder '{"ids":["missing-id"]}' -H "authorization: Bearer $ADMIN_TOKEN"
check "reorder unknown id 400" 400 "$STATUS"
req DELETE "/admin/products/$NEW_PRODUCT" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "delete product" True "$(jget "d['ok']")"
req POST /admin/announcements '{"title":"Hello all","body":"Welcome to TETHERLAB"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "create announcement" 200 "$STATUS"; ANN_ID="$(jget "d['announcement']['id']")"
req GET /announcements "" -H "authorization: Bearer $USER_TOKEN"
check "user sees announcement" 1 "$(jget "len(d['items'])")"
req PATCH "/admin/announcements/$ANN_ID" '{"active":false}' -H "authorization: Bearer $ADMIN_TOKEN"
check "deactivate announcement" False "$(jget "d['announcement']['active']")"
req DELETE "/admin/announcements/$ANN_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete announcement" True "$(jget "d['ok']")"

echo "== duration pricing: migration backfill + 90/180 buy =="
# Plain-admin token on purpose: separate 60/min admin-mutation
# bucket from the super admin, whose bucket the suite nearly fills.
DUR_BAL=$((BAL_AFTER_RUN + 100))
# Simulate a pre-duration install: drop the new columns so only the
# legacy demo_credit_cost remains, then let the catalogue endpoint's
# lazy migration re-add + backfill them (both prices = legacy cost,
# old orders = 90 days). FLASH pack legacy cost is 30.
python3 -c "
import sqlite3
db = sqlite3.connect('$TMP/test.sqlite')
db.execute('ALTER TABLE products DROP COLUMN price_90_credits')
db.execute('ALTER TABLE products DROP COLUMN price_180_credits')
db.execute('ALTER TABLE runs DROP COLUMN duration_days')
db.commit()
"
req GET "/catalogue/products?search=FLASH" "" -H "authorization: Bearer $USER_TOKEN"
check "migration backfill price_90" 30 "$(jget "d['items'][0]['price_90_credits']")"
check "migration backfill price_180 same" 30 "$(jget "d['items'][0]['price_180_credits']")"
check "migration demo_credit_cost synced" 30 "$(jget "d['items'][0]['demo_credit_cost']")"
req GET /simulations "" -H "authorization: Bearer $USER_TOKEN"
check "old orders duration 90" True "$(jget "all(i['duration_days']==90 for i in d['items'])")"
# Admin creates a product with distinct 90/180 prices.
req POST /admin/products '{"name":"Duration Pack","network":"trc20","simulated_usdt_amount":2000,"price_90_credits":40,"price_180_credits":70,"description":"duration pricing","icon":"zap"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "create duration product 200" 200 "$STATUS"
check "create price_90" 40 "$(jget "d['product']['price_90_credits']")"
check "create price_180" 70 "$(jget "d['product']['price_180_credits']")"
check "create demo_credit_cost is price_90" 40 "$(jget "d['product']['demo_credit_cost']")"
DUR_PRODUCT_ID="$(jget "d['product']['id']")"
req GET "/admin/audit-logs?search=product_create" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "product create audit has both prices" True "$(jget "any('price_90_credits=40' in i['detail'] and 'price_180_credits=70' in i['detail'] for i in d['items'])")"
# Invalid duration rejected, nothing charged.
req POST /simulations "{\"product_id\":\"$DUR_PRODUCT_ID\",\"duration_days\":30}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: dur-bad"
check "buy invalid duration 400" 400 "$STATUS"
req GET /wallet "" -H "authorization: Bearer $USER_TOKEN"
check "invalid duration no charge" "$DUR_BAL" "$(jget "d['wallet']['demo_credit_balance']")"
# Buy 180: server-side 180 price charged (client-sent price ignored).
req POST /simulations "{\"product_id\":\"$DUR_PRODUCT_ID\",\"duration_days\":180,\"price_180_credits\":1,\"demo_credit_cost\":1}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: dur-180"
check "buy 180 200" 200 "$STATUS"
check "buy 180 duration stored" 180 "$(jget "d['run']['duration_days']")"
check "buy 180 charges 180 price" 70 "$(jget "d['run']['demo_credits_spent']")"
check "buy 180 balance" $((DUR_BAL - 70)) "$(jget "d['wallet']['demo_credit_balance']")"
check_contains "buy 180 step has duration" "180-day" "$(jget "d['run']['steps'][0]['detail']")"
DUR_ORDER_ID="$(jget "d['run']['id']")"
# Idempotency fingerprint includes duration: same key, other duration.
req POST /simulations "{\"product_id\":\"$DUR_PRODUCT_ID\",\"duration_days\":90}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: dur-180"
check "same key other duration 409" 409 "$STATUS"
check "same key other duration code" idempotency_conflict "$(jget "d['error']['code']")"
req GET "/wallet/ledger?status=simulation_spend" "" -H "authorization: Bearer $USER_TOKEN"
check "ledger 180 spend reason" True "$(jget "any(i['amount']==-70 and '180 days' in i['reason'] for i in d['items'])")"
req GET "/notifications?search=Order%20pending" "" -H "authorization: Bearer $USER_TOKEN"
check "notification has 180 days" True "$(jget "any('180 days' in i['body'] for i in d['items'])")"
# Admin user detail Orders carry the duration + snapshot.
req GET "/admin/users/$USER_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "detail order duration 180" 180 "$(jget "[i for i in d['recent']['runs'] if i['id']=='$DUR_ORDER_ID'][0]['duration_days']")"
check "detail order spent snapshot" 70 "$(jget "[i for i in d['recent']['runs'] if i['id']=='$DUR_ORDER_ID'][0]['demo_credits_spent']")"
# Reject refunds the 180 snapshot (70), not the 90 price.
req POST "/admin/orders/$DUR_ORDER_ID/review" '{"action":"reject"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "reject 180 order refunded" refunded "$(jget "d['run']['status']")"
check "reject 180 duration kept" 180 "$(jget "d['run']['duration_days']")"
check "reject refunds 180 snapshot" "$DUR_BAL" "$(jget "d['wallet']['demo_credit_balance']")"
# Buy with no duration_days defaults to 90 at the 90 price.
req POST /simulations "{\"product_id\":\"$DUR_PRODUCT_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: dur-default"
check "buy default 200" 200 "$STATUS"
check "buy default duration 90" 90 "$(jget "d['run']['duration_days']")"
check "buy default charges 90 price" 40 "$(jget "d['run']['demo_credits_spent']")"
check "buy default balance" $((DUR_BAL - 40)) "$(jget "d['wallet']['demo_credit_balance']")"
DUR_ORDER2_ID="$(jget "d['run']['id']")"
req POST "/admin/orders/$DUR_ORDER2_ID/review" '{"action":"reject"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "reject default refunds 90 snapshot" "$DUR_BAL" "$(jget "d['wallet']['demo_credit_balance']")"
# Update semantics: patching one price keeps the other; legacy
# demo_credit_cost sets price_90 and keeps price_180; 0 is invalid.
req PATCH "/admin/products/$DUR_PRODUCT_ID" '{"price_180_credits":80}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "patch price_180 only" 80 "$(jget "d['product']['price_180_credits']")"
check "patch keeps price_90" 40 "$(jget "d['product']['price_90_credits']")"
req PATCH "/admin/products/$DUR_PRODUCT_ID" '{"demo_credit_cost":45}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "legacy patch sets price_90" 45 "$(jget "d['product']['price_90_credits']")"
check "legacy patch syncs demo_credit_cost" 45 "$(jget "d['product']['demo_credit_cost']")"
check "legacy patch keeps price_180" 80 "$(jget "d['product']['price_180_credits']")"
req PATCH "/admin/products/$DUR_PRODUCT_ID" '{"price_90_credits":0}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "patch price_90 zero 400" 400 "$STATUS"

echo "== announcement schedule + public list =="
PAST_ISO="$(date -u -d '-1 day' +%Y-%m-%dT%H:%M:%S.000Z)"
FUTURE_ISO="$(date -u -d '+1 day' +%Y-%m-%dT%H:%M:%S.000Z)"
FUTURE2_ISO="$(date -u -d '+2 days' +%Y-%m-%dT%H:%M:%S.000Z)"
req GET /public/announcements ""
check "public announcements no auth empty" 0 "$(jget "len(d['items'])")"
# Scheduled (starts tomorrow): stored, but not public/user-visible, no notify.
req POST /admin/announcements "{\"title\":\"Scheduled hello\",\"body\":\"Starts tomorrow\",\"starts_at\":\"$FUTURE_ISO\"}" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "create scheduled announcement" 200 "$STATUS"; SCHED_ID="$(jget "d['announcement']['id']")"
check "scheduled starts_at echoed" "$FUTURE_ISO" "$(jget "d['announcement']['starts_at']")"
check "scheduled ends_at null" None "$(jget "d['announcement']['ends_at']")"
req GET /public/announcements ""
check "scheduled not public" 0 "$(jget "len(d['items'])")"
req GET /announcements "" -H "authorization: Bearer $USER_TOKEN"
check "scheduled not in user list" 0 "$(jget "len(d['items'])")"
req GET "/notifications?search=Scheduled%20hello" "" -H "authorization: Bearer $USER_TOKEN"
check "scheduled does not notify" 0 "$(jget "d['total']")"
# Expired (ended yesterday): same invisibility, no notify.
req POST /admin/announcements "{\"title\":\"Expired hello\",\"body\":\"Ended yesterday\",\"ends_at\":\"$PAST_ISO\"}" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "create expired announcement" 200 "$STATUS"; ANN_EXP_ID="$(jget "d['announcement']['id']")"
req GET /public/announcements ""
check "expired not public" 0 "$(jget "len(d['items'])")"
req GET "/notifications?search=Expired%20hello" "" -H "authorization: Bearer $USER_TOKEN"
check "expired does not notify" 0 "$(jget "d['total']")"
# Live window (started yesterday, ends tomorrow): public + user + notify.
req POST /admin/announcements "{\"title\":\"Live hello\",\"body\":\"Live right now\",\"starts_at\":\"$PAST_ISO\",\"ends_at\":\"$FUTURE_ISO\"}" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "create live announcement" 200 "$STATUS"; LIVE_ID="$(jget "d['announcement']['id']")"
req GET /public/announcements ""
check "live is public" 1 "$(jget "len(d['items'])")"
check "public newest is live" "Live hello" "$(jget "d['items'][0]['title']")"
req GET /announcements "" -H "authorization: Bearer $USER_TOKEN"
check "live in user list" 1 "$(jget "len(d['items'])")"
req GET "/notifications?search=Live%20hello" "" -H "authorization: Bearer $USER_TOKEN"
check "live notifies user" 1 "$(jget "d['total']")"
# Validation: ends <= starts and garbage timestamps are 400.
req POST /admin/announcements "{\"title\":\"Bad window\",\"body\":\"Ends before start\",\"starts_at\":\"$FUTURE_ISO\",\"ends_at\":\"$FUTURE_ISO\"}" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "ends<=starts rejected" 400 "$STATUS"
req POST /admin/announcements '{"title":"Bad stamp","body":"Not a timestamp","starts_at":"next week"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "garbage starts_at rejected" 400 "$STATUS"
req PATCH "/admin/announcements/$LIVE_ID" "{\"ends_at\":\"$PAST_ISO\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "update ends<=starts rejected" 400 "$STATUS"
# Clearing starts_at with explicit null makes the scheduled one live.
req PATCH "/admin/announcements/$SCHED_ID" '{"starts_at":null}' -H "authorization: Bearer $ADMIN_TOKEN"
check "clear starts_at" None "$(jget "d['announcement']['starts_at']")"
req GET /public/announcements ""
check "cleared announcement now public" 2 "$(jget "len(d['items'])")"
# Both were created within the same second, so created_at order between
# them is a tie; assert the set, not which one sorts first.
check "public contains live + cleared" "['Live hello', 'Scheduled hello']" "$(jget "sorted(i['title'] for i in d['items'])")"
# Absent key keeps the stored bound; setting a future end keeps it live.
req PATCH "/admin/announcements/$SCHED_ID" "{\"ends_at\":\"$FUTURE2_ISO\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "set ends_at on update" "$FUTURE2_ISO" "$(jget "d['announcement']['ends_at']")"
check "absent starts_at stays cleared" None "$(jget "d['announcement']['starts_at']")"
# Disabled announcements are never public even inside the window.
req PATCH "/admin/announcements/$LIVE_ID" '{"active":false}' -H "authorization: Bearer $ADMIN_TOKEN"
req GET /public/announcements ""
check "disabled not public" 1 "$(jget "len(d['items'])")"
req DELETE "/admin/announcements/$SCHED_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
req DELETE "/admin/announcements/$ANN_EXP_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
req DELETE "/admin/announcements/$LIVE_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
req GET /public/announcements ""
check "public empty after cleanup" 0 "$(jget "len(d['items'])")"
USER_ID="$(python3 -c "import json;d=json.load(open('$TMP/body'));print('')")"
req GET /admin/users "" -H "authorization: Bearer $ADMIN_TOKEN"
USER_ID="$(jget "[u['id'] for u in d['items'] if u['role']=='user'][0]")"
req POST /admin/users/notify "{\"user_ids\":[\"$USER_ID\"],\"title\":\"Bulk hello\",\"body\":\"Targeted note\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "bulk notify users" 1 "$(jget "d['notified']")"
req POST /admin/users/notify '{"user_ids":["missing"],"title":"Bulk hello","body":"Targeted note"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "bulk notify unknown 400" 400 "$STATUS"
req GET "/admin/users?search=TEST-PC" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin search by device" 1 "$(jget "d['total']")"
check "admin sees device name" TEST-PC "$(jget "d['items'][0]['last_device']['device_name']")"
check "device mac not stored" False "$(jget "'mac' in d['items'][0]['last_device']")"
req GET "/admin/users/$USER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "detail device history" True "$(jget "len(d['device_history'])>=1")"
check "detail sessions listed" True "$(jget "len(d['sessions'])>=1")"
check "detail no password hash" False "$(jget "'password_hash' in d['user']")"
req GET /admin/settings "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin read settings" 200 "$STATUS"
req PATCH /admin/settings '{"announcement_banner":"Banner"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "super update settings" Banner "$(jget "d['settings']['announcement_banner']")"
req PATCH /admin/networks/bep20 '{"enabled":false}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin network patch 403" 403 "$STATUS"
req PATCH /admin/networks/bep20 '{"enabled":false}' -H "authorization: Bearer $ADMIN_TOKEN"
check "super network patch" False "$(jget "d['network']['enabled']")"
req PATCH /admin/networks/bep20 '{"enabled":true,"label":"hack"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "network unknown field 400" 400 "$STATUS"
req PATCH /admin/networks/bep20 '{"enabled":true}' -H "authorization: Bearer $ADMIN_TOKEN"
req GET /admin/plans "" -H "authorization: Bearer $ADMIN_TOKEN"
check "no demo plans seeded" 0 "$(jget "len(d['items'])")"
req POST /admin/subscription-plans '{"name":"Test Pro","duration_days":30,"price_credits":10,"sort_order":1,"description":"admin-created test plan"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin creates plan" 200 "$STATUS"
PLAN_ID="$(jget "d['plan']['id']")"
req PATCH "/admin/plans/$PLAN_ID" '{"price_amount":"12"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin plan patch 403" 403 "$STATUS"
req PATCH "/admin/plans/$PLAN_ID" '{"price_amount":"12"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "super plan patch" 12 "$(jget "d['plan']['price_amount']")"
req GET /admin/users "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin users total 3" 3 "$(jget "d['total']")"
req GET "/admin/users/$USER_ID/simulations" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin user simulations" 4 "$(jget "d['total']")"
req GET /admin/audit-logs "" -H "authorization: Bearer $ADMIN_TOKEN"
check "audit logs present" True "$(jget "d['total']>5")"
req GET /admin/stats "" -H "authorization: Bearer $ADMIN_TOKEN"
check "stats users" 3 "$(jget "d['total_users']")"

echo "== payments: no fake address, no manual approve, webhook grant, refund =="
req GET /payments/plans "" -H "authorization: Bearer $USER_TOKEN"
check "1 plan" 1 "$(jget "len(d['items'])")"
req POST /payments/invoices "{\"plan_id\":\"$PLAN_ID\",\"network\":\"trc20\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: inv-1"
check "invoice created" 200 "$STATUS"
check "invoice awaiting" awaiting_payment "$(jget "d['invoice']['status']")"
check "payment_address null" None "$(jget "d['invoice']['payment_address']")"
check "test double labelled" True "$(jget "d['invoice']['provider_is_test_double']")"
INV_ID="$(jget "d['invoice']['id']")"; INV_REF="$(jget "d['invoice']['reference']")"; INV_AMT="$(jget "d['invoice']['amount']")"
req POST "/admin/payments/$INV_ID/review" '{"action":"approve","note":"manual"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "manual approve blocked 400" 400 "$STATUS"
req POST "/admin/payments/$INV_ID/review" '{"action":"reject","note":"no payment"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin reject ok" rejected "$(jget "d['invoice']['status']")"
req POST "/admin/payments/$INV_ID/review" '{"action":"mark_refunded","note":"x"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "refund rejected invoice 409" 409 "$STATUS"
# Second invoice paid via signed webhook.
req POST /payments/invoices "{\"plan_id\":\"$PLAN_ID\",\"network\":\"erc20\"}" \
  -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: inv-2"
INV2_ID="$(jget "d['invoice']['id']")"; INV2_REF="$(jget "d['invoice']['reference']")"
WEBHOOK_SECRET="$(grep -o "'webhook_secret' => '[^']*'" "$TMP/api/config.php" | cut -d"'" -f4)"
PAYLOAD="{\"reference\":\"$INV2_REF\",\"status\":\"paid\",\"amount\":\"$INV_AMT\",\"currency\":\"USDT\"}"
SIG="$(python3 -c "import hmac,hashlib,sys; print(hmac.new(sys.argv[1].encode(),sys.argv[2].encode(),hashlib.sha256).hexdigest())" "$WEBHOOK_SECRET" "$PAYLOAD")"
req POST /payments/webhook/local_test_double "$PAYLOAD"
check "unsigned webhook 401" 401 "$STATUS"
req POST /payments/webhook/local_test_double "$PAYLOAD" -H "x-tetherlab-signature: $SIG"
check "signed webhook ok" True "$(jget "d['ok']")"
req POST /payments/webhook/local_test_double "$PAYLOAD" -H "x-tetherlab-signature: $SIG"
check "duplicate webhook already_processed" True "$(jget "d['already_processed']")"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "pro after verified payment" pro "$(jget "d['user']['subscription_tier']")"
req GET /payments/invoices "" -H "authorization: Bearer $USER_TOKEN"
check "invoice verified_paid" verified_paid "$(jget "[i for i in d['items'] if i['id']=='$INV2_ID'][0]['status']")"
req POST "/admin/payments/$INV2_ID/review" '{"action":"mark_refunded","note":"refund"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin refund 403" 403 "$STATUS"
req POST "/admin/payments/$INV2_ID/review" '{"action":"mark_refunded","note":"refund"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "super refund ok" refunded "$(jget "d['invoice']['status']")"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "pro revoked after refund" free "$(jget "d['user']['subscription_tier']")"
req POST "/admin/payments/$INV2_ID/review" '{"action":"mark_refunded","note":"again"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "refunded is closed 409" 409 "$STATUS"
req GET /admin/payments "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin payments list" 2 "$(jget "d['total']")"

echo "== admin user detail: full info, no secrets =="
req GET "/admin/users/$USER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "user detail 200" 200 "$STATUS"
check "detail email" user@example.com "$(jget "d['user']['email']")"
check "detail balance present" True "$(jget "isinstance(d['demo_credit_balance'], int)")"
check "detail counts runs" 4 "$(jget "d['counts']['runs']")"
check "detail recent runs" 4 "$(jget "len(d['recent']['runs'])")"
check "detail recent ledger" True "$(jget "len(d['recent']['ledger'])>=2")"
check "detail recent invoices" 2 "$(jget "len(d['recent']['invoices'])")"
check "detail recent credit requests" 2 "$(jget "len(d['recent']['credit_requests'])")"
check "detail last activity present" True "$(jget "d['last_activity_at'] is not None")"
case "$BODY" in *password_hash*|*refresh_hash*|*token_hash*) check "detail no secret fields" no yes;; *) check "detail no secret fields" no no;; esac
req GET "/admin/users/$USER_ID" "" -H "authorization: Bearer $USER_TOKEN"
check "non-admin user detail 403" 403 "$STATUS"
req GET "/admin/users/missing-id" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "user detail missing 404" 404 "$STATUS"

echo "== admin delete user: plain user only =="
req POST /auth/register '{"full_name":"Throwaway User","email":"throwaway@example.com","password":"ThrowPass123","client_type":"browser"}'
check "throwaway register 200" 200 "$STATUS"
THROW_ID="$(jget "d['user']['id']")"; THROW_TOKEN="$(jget "d['token']")"
req DELETE "/admin/users/$THROW_ID" "" -H "authorization: Bearer $USER_TOKEN"
check "non-admin delete user 403" 403 "$STATUS"
req DELETE "/admin/users/$SECOND_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete admin account 403" 403 "$STATUS"
check_contains "delete admin error clear" "only plain user accounts can be deleted" "$BODY"
req GET /admin/users "" -H "authorization: Bearer $ADMIN_TOKEN"
SUPER_ID="$(jget "[u for u in d['items'] if u['role']=='super_admin'][0]['id']")"
req DELETE "/admin/users/$SUPER_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "delete super-admin account 403" 403 "$STATUS"
req DELETE "/admin/users/$SUPER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "self-delete 403" 403 "$STATUS"
check_contains "self-delete error clear" "cannot delete your own account" "$BODY"
req DELETE "/admin/users/missing-id" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete missing user 404" 404 "$STATUS"
req DELETE "/admin/users/$THROW_ID" "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin deletes plain user 200" 200 "$STATUS"
check "deleted email returned" throwaway@example.com "$(jget "d['deleted_user']['email']")"
req GET /auth/me "" -H "authorization: Bearer $THROW_TOKEN"
check "deleted user token dead 401" 401 "$STATUS"
req POST /auth/login '{"email":"throwaway@example.com","password":"ThrowPass123","client_type":"browser"}'
check "deleted user login 401" 401 "$STATUS"
req GET "/admin/users?search=throwaway" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "deleted user gone from list" 0 "$(jget "d['total']")"
req GET "/admin/audit-logs?search=user_delete" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete audit logged" True "$(jget "d['total']>=1")"
req DELETE "/admin/users/$THROW_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "re-delete 404" 404 "$STATUS"


echo "== subscriptions: plans, purchase, admin assign/extend/cancel =="
req GET /subscription/plans "" -H "authorization: Bearer $USER_TOKEN"
check "subscription plans admin-created only" 1 "$(jget "len(d['items'])")"
check "plan price_credits" 10 "$(jget "d['items'][0]['price_credits']")"
check "plan price_usdt numeric" 12 "$(jget "d['items'][0]['price_usdt']")"
check "plan features list" 0 "$(jget "len(d['items'][0]['features'])")"
req GET /subscription "" -H "authorization: Bearer $USER_TOKEN"
check "no current subscription" None "$(jget "d['current']")"
check "subscription balance present" True "$(jget "isinstance(d['balance'], int)")"
BAL0="$(jget "d['balance']")"
req POST /admin/subscription-plans '{"name":"Pro Plus","duration_days":30,"price_credits":50,"credits_included":5,"features":["Fast support","Bonus credits"],"popular":true,"sort_order":0,"description":"plus"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin create plan 200" 200 "$STATUS"
PLUS_ID="$(jget "d['plan']['id']")"
check "plan price_amount mirrored 1:1" 50 "$(jget "d['plan']['price_amount']")"
check "plan price_usdt" 50 "$(jget "d['plan']['price_usdt']")"
check "plan features stored" "Fast support" "$(jget "d['plan']['features'][0]")"
check "plan popular" True "$(jget "d['plan']['popular']")"
req POST /admin/subscription-plans '{"name":"Hidden Plan","duration_days":7,"price_usdt":9,"active":false,"sort_order":99}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "plain admin create plan 200" 200 "$STATUS"
HIDDEN_ID="$(jget "d['plan']['id']")"
check "price_credits mirrored from price_usdt" 9 "$(jget "d['plan']['price_credits']")"
req POST /admin/subscription-plans '{"name":"Bad","duration_days":0}' -H "authorization: Bearer $ADMIN_TOKEN"
check "invalid duration 400" 400 "$STATUS"
req GET /subscription/plans "" -H "authorization: Bearer $USER_TOKEN"
check "user plans active only" 2 "$(jget "len(d['items'])")"
check "user plans sorted by sort_order" "Pro Plus" "$(jget "d['items'][0]['name']")"
req GET /admin/subscription-plans "" -H "authorization: Bearer $USER_TOKEN"
check "non-admin subscription plans 403" 403 "$STATUS"
req POST /admin/subscription-plans '{"name":"Expensive","duration_days":30,"price_credits":100000,"sort_order":50}' -H "authorization: Bearer $ADMIN_TOKEN"
EXPENSIVE_ID="$(jget "d['plan']['id']")"
req POST /subscription/purchase "{\"plan_id\":\"$EXPENSIVE_ID\"}" -H "authorization: Bearer $USER_TOKEN"
check "purchase insufficient 402" 402 "$STATUS"
check "purchase insufficient code" insufficient_credits "$(jget "d['error']['code']")"
req DELETE "/admin/subscription-plans/$EXPENSIVE_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete plan without subs hard-deletes" True "$(jget "d['deleted']")"
req POST /subscription/purchase '{"plan_id":"missing-plan"}' -H "authorization: Bearer $USER_TOKEN"
check "purchase missing plan 404" 404 "$STATUS"
req POST /subscription/purchase "{\"plan_id\":\"$PLUS_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: sub-1"
check "purchase 200" 200 "$STATUS"
SUB1_ID="$(jget "d['subscription']['id']")"; SUB1_EXP="$(jget "d['subscription']['expires_at']")"
check "purchase source credits" credits "$(jget "d['subscription']['source']")"
check "purchase credits_paid" 50 "$(jget "d['subscription']['credits_paid']")"
check "purchase balance -50 +5 bonus" $((BAL0 - 45)) "$(jget "d['balance']")"
req POST /subscription/purchase "{\"plan_id\":\"$PLUS_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: sub-1"
check "purchase replay same subscription" "$SUB1_ID" "$(jget "d['subscription']['id']")"
check "purchase replay no double charge" $((BAL0 - 45)) "$(jget "d['balance']")"
req POST /subscription/purchase "{\"plan_id\":\"$PLAN_ID\"}" -H "authorization: Bearer $USER_TOKEN" -H "idempotency-key: sub-1"
check "purchase key reuse other plan 409" 409 "$STATUS"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "pro after purchase" pro "$(jget "d['user']['subscription_tier']")"
req GET /wallet/ledger?page_size=100 "" -H "authorization: Bearer $USER_TOKEN"
check "ledger subscription_purchase" True "$(jget "any(i['entry_type']=='subscription_purchase' and i['amount']==-50 for i in d['items'])")"
check "ledger subscription_bonus" True "$(jget "any(i['entry_type']=='subscription_bonus' and i['amount']==5 for i in d['items'])")"
req POST /subscription/purchase "{\"plan_id\":\"$PLUS_ID\"}" -H "authorization: Bearer $USER_TOKEN"
check "second purchase stacks 200" 200 "$STATUS"
check "stacked expiry later" True "$(jget "d['subscription']['expires_at'] > '$SUB1_EXP'")"
SUB2_ID="$(jget "d['subscription']['id']")"
req GET /subscription "" -H "authorization: Bearer $USER_TOKEN"
check "current subscription is stacked" "$SUB2_ID" "$(jget "d['current']['id']")"
check "history has 2" 2 "$(jget "len(d['history'])")"
req GET /admin/subscriptions "" -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "admin subscriptions listed" True "$(jget "d['total']>=2")"
check "admin subscription user_email" user@example.com "$(jget "[i for i in d['items'] if i['id']=='$SUB1_ID'][0]['user_email']")"
check "admin subscription status active" active "$(jget "[i for i in d['items'] if i['id']=='$SUB1_ID'][0]['status']")"
req POST /admin/subscriptions "{\"user_id\":\"$USER_ID\",\"plan_id\":\"$PLAN_ID\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin assign 200" 200 "$STATUS"
ASSIGN_ID="$(jget "d['subscription']['id']")"; ASSIGN_EXP="$(jget "d['subscription']['expires_at']")"
check "assign source admin" admin "$(jget "d['subscription']['source']")"
check "assign credits_paid 0" 0 "$(jget "d['subscription']['credits_paid']")"
req POST "/admin/subscriptions/$ASSIGN_ID/extend" '{"days":10}' -H "authorization: Bearer $ADMIN_TOKEN"
check "extend 200" 200 "$STATUS"
check "extend expiry later" True "$(jget "d['subscription']['expires_at'] > '$ASSIGN_EXP'")"
req POST "/admin/subscriptions/$ASSIGN_ID/extend" '{"days":0}' -H "authorization: Bearer $ADMIN_TOKEN"
check "extend days 0 rejected 400" 400 "$STATUS"
req POST "/admin/subscriptions/$ASSIGN_ID/cancel" '{}' -H "authorization: Bearer $ADMIN_TOKEN"
check "cancel assigned" cancelled "$(jget "d['subscription']['status']")"
req POST "/admin/subscriptions/$ASSIGN_ID/extend" '{"days":5}' -H "authorization: Bearer $ADMIN_TOKEN"
check "extend cancelled 409" 409 "$STATUS"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "still pro with remaining subs" pro "$(jget "d['user']['subscription_tier']")"
req POST "/admin/subscriptions/$SUB1_ID/cancel" '{}' -H "authorization: Bearer $ADMIN_TOKEN"
req POST "/admin/subscriptions/$SUB2_ID/cancel" '{}' -H "authorization: Bearer $ADMIN_TOKEN"
check "cancel last sub" cancelled "$(jget "d['subscription']['status']")"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "free after cancelling all" free "$(jget "d['user']['subscription_tier']")"
req GET /subscription "" -H "authorization: Bearer $USER_TOKEN"
check "current null after cancel" None "$(jget "d['current']")"
req PATCH "/admin/subscription-plans/$PLUS_ID" '{"price_credits":60,"features_text":"Alpha\nBeta"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "patch plan price_credits" 60 "$(jget "d['plan']['price_credits']")"
check "patch plan features from text" Beta "$(jget "d['plan']['features'][1]")"
req DELETE "/admin/subscription-plans/$PLUS_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete plan with subs disables" True "$(jget "d['disabled']")"
check "delete plan with subs not deleted" False "$(jget "d['deleted']")"
req GET /subscription/plans "" -H "authorization: Bearer $USER_TOKEN"
check "disabled plan hidden from user" 1 "$(jget "len(d['items'])")"
req DELETE "/admin/subscription-plans/$HIDDEN_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "delete unused inactive plan" True "$(jget "d['deleted']")"
# Lazy expiry: assign, force expiry into the past in the DB, read back.
req POST /admin/subscriptions "{\"user_id\":\"$USER_ID\",\"plan_id\":\"$PLAN_ID\"}" -H "authorization: Bearer $ADMIN_TOKEN"
EXP_ID="$(jget "d['subscription']['id']")"
python3 -c "
import sqlite3, time
db = sqlite3.connect('$TMP/test.sqlite')
past = int(time.time()) - 3600
db.execute('UPDATE user_subscriptions SET expires_at=? WHERE id=?', (past, '$EXP_ID'))
db.execute(\"UPDATE users SET subscription_tier='pro', subscription_expires_at=? WHERE id=?\", (past, '$USER_ID'))
db.commit()
"
req GET /subscription "" -H "authorization: Bearer $USER_TOKEN"
check "expired current null" None "$(jget "d['current']")"
check "expired status in history" expired "$(jget "[i for i in d['history'] if i['id']=='$EXP_ID'][0]['status']")"
check "tier free after lazy expiry" free "$(jget "d['subscription_tier']")"
req GET "/admin/audit-logs?search=subscription" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "subscription audit logged" True "$(jget "d['total']>=5")"

echo "== support messages =="
req POST /messages '{"body":"Hello support, I need help"}' -H "authorization: Bearer $USER_TOKEN"
check "user message 200" 200 "$STATUS"
check "user message sender" user "$(jget "d['message']['sender']")"
check "user message unread by admin" False "$(jget "d['message']['read_by_admin']")"
req POST /messages '{"body":"   "}' -H "authorization: Bearer $USER_TOKEN"
check "empty message 400" 400 "$STATUS"
LONG_BODY="$(python3 -c "import json; print(json.dumps({'body':'x'*2001}))")"
req POST /messages "$LONG_BODY" -H "authorization: Bearer $USER_TOKEN"
check "oversize message 400" 400 "$STATUS"
req GET /messages "" -H "authorization: Bearer $USER_TOKEN"
check "own thread 1 message" 1 "$(jget "len(d['items'])")"
check "own unread 0" 0 "$(jget "d['unread']")"
req GET /admin/messages "" -H "authorization: Bearer $USER_TOKEN"
check "non-admin threads 403" 403 "$STATUS"
req GET /admin/messages "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin thread unread_admin 1" 1 "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['unread_admin']")"
check "admin thread last body" "Hello support, I need help" "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['last_body']")"
check "admin thread user email" user@example.com "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['user_email']")"
check "admin thread device summary" TEST-PC "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['device']['device_name']")"
check "admin thread ip present" True "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['ip'] is not None")"
req GET "/admin/messages/$USER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin thread detail 1" 1 "$(jget "len(d['items'])")"
req POST "/admin/messages/$USER_ID/read" '{}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin mark read ok" True "$(jget "d['ok']")"
req GET /admin/messages "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin unread cleared" 0 "$(jget "[i for i in d['items'] if i['user_id']=='$USER_ID'][0]['unread_admin']")"
req POST "/admin/messages/$USER_ID" '{"body":"Hi, how can we help?"}' -H "authorization: Bearer $PLAIN_ADMIN_TOKEN"
check "admin reply 200" 200 "$STATUS"
check "admin reply sender" admin "$(jget "d['message']['sender']")"
req POST /admin/messages/missing-user '{"body":"hi"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin reply missing user 404" 404 "$STATUS"
req GET /messages "" -H "authorization: Bearer $USER_TOKEN"
check "thread order user then admin" "Hello support, I need help|Hi, how can we help?" "$(jget "d['items'][0]['body']+'|'+d['items'][1]['body']")"
check "user unread 1" 1 "$(jget "d['unread']")"
req POST /messages/read '{}' -H "authorization: Bearer $USER_TOKEN"
check "user mark read ok" True "$(jget "d['ok']")"
req GET /messages "" -H "authorization: Bearer $USER_TOKEN"
check "user unread cleared" 0 "$(jget "d['unread']")"
req GET "/admin/audit-logs?search=message_reply" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin reply audit logged" True "$(jget "d['total']>=1")"
# Delete-user cascade covers subscriptions + messages.
req POST /auth/register '{"full_name":"Cascade User","email":"cascade@example.com","password":"CascadePass123","client_type":"browser"}'
CASCADE_ID="$(jget "d['user']['id']")"; CASCADE_TOKEN="$(jget "d['token']")"
req POST /messages '{"body":"delete me later"}' -H "authorization: Bearer $CASCADE_TOKEN"
req POST /admin/subscriptions "{\"user_id\":\"$CASCADE_ID\",\"plan_id\":\"$PLAN_ID\"}" -H "authorization: Bearer $ADMIN_TOKEN"
check "cascade assign 200" 200 "$STATUS"
req DELETE "/admin/users/$CASCADE_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "cascade delete user 200" 200 "$STATUS"
req GET "/admin/subscriptions?user_id=$CASCADE_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "cascade subscriptions gone" 0 "$(jget "d['total']")"
req GET /admin/messages "" -H "authorization: Bearer $ADMIN_TOKEN"
check "cascade thread gone" False "$(jget "any(i['user_id']=='$CASCADE_ID' for i in d['items'])")"

echo "== refresh rotation / CSRF / logout =="
req POST /auth/refresh '{}' -b "$TMP/user.jar" -c "$TMP/user2.jar"
check "refresh without CSRF header 403" 403 "$STATUS"
req POST /auth/refresh '{}' -b "$TMP/user.jar" -c "$TMP/user2.jar" -H 'x-tetherlab-app: desktop' -H 'x-tetherlab-csrf: 1'
check "refresh rotates 200" 200 "$STATUS"
USER_TOKEN="$(jget "d['token']")"
req POST /auth/refresh '{}' -b "$TMP/user.jar" -H 'x-tetherlab-app: desktop' -H 'x-tetherlab-csrf: 1'
check "old refresh within grace 409" 409 "$STATUS"
check "refresh_conflict code" refresh_conflict "$(jget "d['error']['code']")"
req GET /events "" -H "authorization: Bearer $USER_TOKEN"
check_contains "SSE connected event" "event: connected" "$BODY"
req GET '/events?token=abc' "" -H "authorization: Bearer $USER_TOKEN"
check "SSE query token rejected" 401 "$STATUS"
req GET /events/poll "" -H "authorization: Bearer $USER_TOKEN"
check "events poll shape" True "$(jget "'server_time' in d and d['events']==[]")"
req POST /auth/forgot-password '{"email":"user@example.com"}'
check "forgot generic 200" 200 "$STATUS"
check "forgot returns no token" False "$(jget "'reset_token' in d")"
req POST /auth/change-password '{"current_password":"WrongPass123","new_password":"NewUserPass123"}' -H "authorization: Bearer $USER_TOKEN"
check "change password wrong current 401" 401 "$STATUS"
req POST /auth/logout-all '{}' -b "$TMP/user2.jar" -H 'x-tetherlab-app: desktop' -H 'x-tetherlab-csrf: 1' -H "authorization: Bearer $USER_TOKEN"
check "logout-all ok" True "$(jget "d['ok']")"
req GET /auth/me "" -H "authorization: Bearer $USER_TOKEN"
check "token dead after logout-all" 401 "$STATUS"
req POST /auth/login '{"email":"user@example.com","password":"UserPass123","client_type":"tauri"}'
check "tauri login gets refresh in body" True "$(jget "'refresh_token' in d")"
TAURI_REFRESH="$(jget "d['refresh_token']")"
req POST /auth/refresh "{\"refresh_token\":\"$TAURI_REFRESH\"}"
check "tauri refresh rotates" 200 "$STATUS"
req POST /auth/logout "{\"refresh_token\":\"$(jget "d['refresh_token']")\"}"
check "tauri logout ok" True "$(jget "d['ok']")"


echo "== google login via supabase (mock) =="
# Mock Supabase Auth /auth/v1/user keyed by bearer token.
cat > "$TMP/mock-supabase.php" <<'MOCK'
<?php
$auth = $_SERVER['HTTP_AUTHORIZATION'] ?? '';
$token = trim(str_replace('Bearer', '', $auth));
$mk = function ($sub, $email, $name, $verified, $provider = 'google') {
    return [
        'id' => 'sb-' . $sub, 'email' => $email,
        'email_confirmed_at' => $verified ? '2026-12-23T00:00:00Z' : null,
        'app_metadata' => ['provider' => $provider, 'providers' => [$provider]],
        'user_metadata' => ['full_name' => $name, 'email_verified' => $verified, 'avatar_url' => 'https://example.com/avatar-' . $sub . '.png'],
        'identities' => [['provider' => $provider, 'id' => $sub,
            'identity_data' => ['sub' => $sub, 'email' => $email, 'email_verified' => $verified]]],
    ];
};
$users = [
    'tok-new' => $mk('g-1', 'google.new@example.com', 'Google New', true),
    'tok-link' => $mk('g-2', 'user@example.com', 'Test User', true),
    'tok-conflict' => $mk('g-3', 'user@example.com', 'Other Google', true),
    'tok-unverified' => $mk('g-4', 'unverified@example.com', 'Unverified', false),
    'tok-email-provider' => $mk('g-5', 'emailprov@example.com', 'Email Prov', true, 'email'),
    'tok-admin' => $mk('g-admin', 'admin@example.com', 'Test Admin', true),
    'tok-other-admin' => $mk('g-other', 'other@example.com', 'Other Person', true),
    'tok-admin-unverified' => $mk('g-admin-unv', 'admin@example.com', 'Test Admin', false),
    'tok-admin-emailprov' => $mk('g-admin-ep', 'admin@example.com', 'Test Admin', true, 'email'),
];
header('content-type: application/json');
if (!isset($users[$token]) || empty($_SERVER['HTTP_APIKEY'])) {
    http_response_code(401); echo '{"msg":"invalid token"}'; exit;
}
echo json_encode($users[$token]);
MOCK
MOCK_PORT=$((PORT + 1))
"$PHP" -S "127.0.0.1:$MOCK_PORT" -t "$TMP" "$TMP/mock-supabase.php" >"$TMP/mock.log" 2>&1 &
MOCK_PID=$!
python3 - "$TMP/api/config.php" "$MOCK_PORT" <<'PYEOF'
import pathlib, sys
p = pathlib.Path(sys.argv[1]); s = p.read_text()
s = s.rstrip()
assert s.endswith(');')
s = s[:-2] + f"  'supabase_url' => 'http://127.0.0.1:{sys.argv[2]}',\n  'supabase_publishable_key' => 'sb_publishable_test',\n  'admin_google_email' => 'admin@example.com',\n);\n"
p.write_text(s)
PYEOF
sleep 0.5
req POST /auth/google '{"supabase_access_token":"bad-token","client_type":"native"}'
check "google bad token 401" 401 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-unverified","client_type":"native"}'
check "google unverified email 401" 401 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-email-provider","client_type":"native"}'
check "google non-google provider 401" 401 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-new","client_type":"native","device":{"os":"Android","os_version":"16","app_version":"0.1.38"}}'
check "google create 200" 200 "$STATUS"
check "google create email" google.new@example.com "$(jget "d['user']['email']")"
check "google create name from profile" "Google New" "$(jget "d['user']['full_name']")"
check "google native refresh in body" True "$(jget "'refresh_token' in d")"
GOOGLE_ID="$(jget "d['user']['id']")"; GOOGLE_TOKEN="$(jget "d['token']")"
req GET /auth/me "" -H "authorization: Bearer $GOOGLE_TOKEN"
check "google session me 200" 200 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-new","client_type":"native"}'
check "google repeat same account" "$GOOGLE_ID" "$(jget "d['user']['id']")"
req POST /auth/login '{"email":"google.new@example.com","password":"WhateverPass123","client_type":"native"}'
check "google-created password login blocked" 401 "$STATUS"
# Link by verified email to the existing password account.
req POST /auth/login '{"email":"user@example.com","password":"UserPass123","client_type":"native"}'
EXISTING_ID="$(jget "d['user']['id']")"
req POST /auth/google '{"supabase_access_token":"tok-link","client_type":"native"}'
check "google link 200" 200 "$STATUS"
check "google link same account" "$EXISTING_ID" "$(jget "d['user']['id']")"
req POST /auth/login '{"email":"user@example.com","password":"UserPass123","client_type":"native"}'
check "password login still works after link" 200 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-conflict","client_type":"native"}'
check "google different subject same email 409" 409 "$STATUS"
# Suspended Google user is blocked.
req POST /auth/login '{"email":"admin@example.com","password":"AdminPass123","client_type":"admin-browser"}' -c "$TMP/admin.jar"
ADMIN_TOKEN="$(jget "d['token']")"
req PATCH "/admin/users/$GOOGLE_ID" '{"status":"suspended"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "admin suspend google user 200" 200 "$STATUS"
req POST /auth/google '{"supabase_access_token":"tok-new","client_type":"native"}'
check "google suspended 403" 403 "$STATUS"
req PATCH "/admin/users/$GOOGLE_ID" '{"status":"active"}' -H "authorization: Bearer $ADMIN_TOKEN"
req GET "/admin/users/$GOOGLE_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin google subject shown" g-1 "$(jget "d['user']['google']['subject']")"
check "admin google avatar shown" "https://example.com/avatar-g-1.png" "$(jget "d['user']['google']['avatar_url']")"
check "admin google verified shown" True "$(jget "d['user']['google']['email_verified']")"
check "admin google linked date shown" True "$(jget "d['user']['google']['linked_at'] is not None")"
check "admin google last login shown" True "$(jget "d['user']['google']['last_google_login_at'] is not None")"
check "admin google no password leak" False "$(jget "'password' in str(d['user']['google']).lower()")"
req GET "/admin/users?search=google.new" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin users list google badge data" google "$(jget "d['items'][0]['google']['provider']")"
req GET "/admin/audit-logs?search=google" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "google audit logged" True "$(jget "d['total']>=2")"

echo "== admin google login (single allowlisted gmail) =="
# Any other Google account: flat 403, no session cookie, no account created.
req POST /auth/admin-google '{"supabase_access_token":"tok-other-admin","client_type":"admin-browser"}'
check "admin google other email 403" 403 "$STATUS"
check "admin google other code" admin_not_allowed "$(jget "d['error']['code']")"
check "admin google other no cookie" 0 "$(grep -ci 'tetherlab_admin_refresh=' "$TMP/headers" || true)"
req GET "/admin/users?search=other@example.com" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin google other not created" 0 "$(jget "d['total']")"
# Allowlisted email but unverified / non-Google provider: same 403.
req POST /auth/admin-google '{"supabase_access_token":"tok-admin-unverified","client_type":"admin-browser"}'
check "admin google unverified 403" 403 "$STATUS"
check "admin google unverified code" admin_not_allowed "$(jget "d['error']['code']")"
req POST /auth/admin-google '{"supabase_access_token":"tok-admin-emailprov","client_type":"admin-browser"}'
check "admin google non-google provider 403" 403 "$STATUS"
check "admin google non-google code" admin_not_allowed "$(jget "d['error']['code']")"
# Wrong client_type refused.
req POST /auth/admin-google '{"supabase_access_token":"tok-admin","client_type":"native"}'
check "admin google native client 400" 400 "$STATUS"
# Allowlisted Gmail mapped to existing super_admin: session + cookie.
req POST /auth/admin-google '{"supabase_access_token":"tok-admin","client_type":"admin-browser"}' -c "$TMP/admin-google.jar"
check "admin google allowed 200" 200 "$STATUS"
check "admin google allowed email" admin@example.com "$(jget "d['user']['email']")"
check "admin google allowed role" super_admin "$(jget "d['user']['role']")"
check "admin google cookie set" 1 "$(grep -ci 'tetherlab_admin_refresh=' "$TMP/headers" || true)"
check "admin google refresh not in body" False "$(jget "'refresh_token' in d")"
ADMIN_GOOGLE_TOKEN="$(jget "d['token']")"
req GET /admin/stats "" -H "authorization: Bearer $ADMIN_GOOGLE_TOKEN"
check "admin google session works" 200 "$STATUS"
req POST /auth/admin-google '{"supabase_access_token":"tok-admin","client_type":"admin-browser"}'
check "admin google repeat 200" 200 "$STATUS"
# Suspended super_admin: refused (flip status directly, then restore).
python3 -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"UPDATE users SET status='suspended' WHERE email='admin@example.com'\"); c.commit()" "$TMP/test.sqlite"
req POST /auth/admin-google '{"supabase_access_token":"tok-admin","client_type":"admin-browser"}'
check "admin google suspended 403" 403 "$STATUS"
check "admin google suspended code" admin_not_allowed "$(jget "d['error']['code']")"
python3 -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"UPDATE users SET status='active' WHERE email='admin@example.com'\"); c.commit()" "$TMP/test.sqlite"
# Audit: denied attempts and successful admin Google login recorded.
req POST /auth/login '{"email":"admin@example.com","password":"AdminPass123","client_type":"admin-browser"}'
ADMIN_TOKEN="$(jget "d['token']")"
req GET "/admin/audit-logs?search=admin_google_denied" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin google denied audit logged" True "$(jget "d['total']>=4")"
req GET "/admin/audit-logs?search=admin_google_login" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin google login audit logged" True "$(jget "d['total']>=2")"
kill "$MOCK_PID" 2>/dev/null

echo "== transfers: holdings + lookup + send + history (v0.1.45) =="
req POST /auth/register '{"full_name":"Transfer Sender","email":"sender@example.com","password":"SenderPass123","client_type":"browser"}'
check "transfer sender register 200" 200 "$STATUS"
SENDER_TOKEN="$(jget "d['token']")"; SENDER_ID="$(jget "d['user']['id']")"
req POST /auth/register '{"full_name":"Transfer Receiver","email":"receiver@example.com","password":"ReceiverPass123","client_type":"browser"}'
check "transfer receiver register 200" 200 "$STATUS"
RECEIVER_TOKEN="$(jget "d['token']")"; RECEIVER_ID="$(jget "d['user']['id']")"
req POST /admin/products '{"name":"Transfer Pack","network":"trc20","simulated_usdt_amount":250.5,"demo_credit_cost":10,"description":"transfer holdings","icon":"zap"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "transfer product create 200" 200 "$STATUS"
TRANSFER_PRODUCT_ID="$(jget "d['product']['id']")"
req POST /admin/credits/adjust "{\"user_id\":\"$SENDER_ID\",\"amount\":100,\"reason\":\"transfer test grant\"}" -H "authorization: Bearer $ADMIN_TOKEN" -H "idempotency-key: transfer-grant-1"
check "transfer grant 200" 200 "$STATUS"
req POST /simulations "{\"product_id\":\"$TRANSFER_PRODUCT_ID\"}" -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-buy-1"
check "transfer buy pending 200" 200 "$STATUS"
TRANSFER_ORDER_ID="$(jget "d['run']['id']")"
check "buy wallet holdings empty while pending" "[]" "$(jget "d['wallet']['network_holdings']")"
req GET /wallet "" -H "authorization: Bearer $SENDER_TOKEN"
check "wallet holdings empty while pending" "[]" "$(jget "d['wallet']['network_holdings']")"
req POST "/admin/orders/$TRANSFER_ORDER_ID/review" '{"action":"complete"}' -H "authorization: Bearer $ADMIN_TOKEN"
check "transfer order complete 200" 200 "$STATUS"
req GET /wallet "" -H "authorization: Bearer $SENDER_TOKEN"
check "wallet balance after buy" 90 "$(jget "d['wallet']['demo_credit_balance']")"
check "holdings derive from completed order" "[{'network': 'trc20', 'amount': 250.5, 'orders': 1}]" "$(jget "d['wallet']['network_holdings']")"
# Lookup: case-insensitive, allowlisted fields, self, not found.
req POST /transfers/lookup '{"email":"RECEIVER@example.com"}' -H "authorization: Bearer $SENDER_TOKEN"
check "lookup found 200" 200 "$STATUS"
check "lookup display_name" "Transfer Receiver" "$(jget "d['display_name']")"
check "lookup canonical email" "receiver@example.com" "$(jget "d['email']")"
check "lookup leaks no status/role" False "$(jget "'status' in d or 'role' in d or 'id' in d")"
req POST /transfers/lookup '{"email":"nobody@example.com"}' -H "authorization: Bearer $SENDER_TOKEN"
check "lookup not found 404" 404 "$STATUS"
check "lookup not found code" receiver_not_found "$(jget "d['error']['code']")"
req POST /transfers/lookup '{"email":"Sender@Example.com"}' -H "authorization: Bearer $SENDER_TOKEN"
check "lookup self 422" 422 "$STATUS"
check "lookup self code" self_transfer "$(jget "d['error']['code']")"
# Holding send + idempotent replay (no double debit).
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":50.25,"source":"holding","network":"trc20"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-holding-1"
check "holding send 200" 200 "$STATUS"
HOLDING_TRANSFER_ID="$(jget "d['transfer']['id']")"
check "holding transfer status" completed "$(jget "d['transfer']['status']")"
check "holding transfer receiver_name" "Transfer Receiver" "$(jget "d['transfer']['receiver_name']")"
check "holding transfer amount" 50.25 "$(jget "d['transfer']['amount']")"
check "sender holdings after holding send" "[{'network': 'trc20', 'amount': 200.25, 'orders': 1}]" "$(jget "d['wallet']['network_holdings']")"
check "sender balance untouched by holding send" 90 "$(jget "d['wallet']['demo_credit_balance']")"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":50.25,"source":"holding","network":"trc20"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-holding-1"
check "holding replay 200" 200 "$STATUS"
check "holding replay same transfer" "$HOLDING_TRANSFER_ID" "$(jget "d['transfer']['id']")"
req GET /wallet "" -H "authorization: Bearer $RECEIVER_TOKEN"
check "receiver holdings from transfer, orders 0" "[{'network': 'trc20', 'amount': 50.25, 'orders': 0}]" "$(jget "d['wallet']['network_holdings']")"
check "receiver balance untouched by holding send" 0 "$(jget "d['wallet']['demo_credit_balance']")"
# Balance send: whole credits through the ledger both sides.
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":30,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-balance-1"
check "balance send 200" 200 "$STATUS"
check "balance transfer network null" None "$(jget "d['transfer']['network']")"
check "sender balance after balance send" 60 "$(jget "d['wallet']['demo_credit_balance']")"
req GET /wallet "" -H "authorization: Bearer $RECEIVER_TOKEN"
check "receiver balance after balance send" 30 "$(jget "d['wallet']['demo_credit_balance']")"
req GET "/wallet/ledger?status=transfer_sent" "" -H "authorization: Bearer $SENDER_TOKEN"
check "ledger transfer_sent amount" -30 "$(jget "d['items'][0]['amount']")"
check "ledger transfer_sent reason mentions receiver" True "$(jget "'receiver@example.com' in d['items'][0]['reason']")"
req GET "/wallet/ledger?status=transfer_received" "" -H "authorization: Bearer $RECEIVER_TOKEN"
check "ledger transfer_received amount" 30 "$(jget "d['items'][0]['amount']")"
# History both sides.
req GET /transfers "" -H "authorization: Bearer $SENDER_TOKEN"
check "sender transfers total" 2 "$(jget "d['total']")"
check "sender transfers all sent" True "$(jget "all(i['direction']=='sent' and i['counterparty_email']=='receiver@example.com' for i in d['items'])")"
req GET /transfers "" -H "authorization: Bearer $RECEIVER_TOKEN"
check "receiver transfers total" 2 "$(jget "d['total']")"
check "receiver transfers all received" True "$(jget "all(i['direction']=='received' and i['counterparty_email']=='sender@example.com' for i in d['items'])")"
req GET "/notifications?search=USDT%20received" "" -H "authorization: Bearer $RECEIVER_TOKEN"
check "receiver notified" True "$(jget "d['total']>=2")"
req GET "/admin/audit-logs?search=transfer.send" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "transfer audit logged" True "$(jget "d['total']>=2")"
req GET "/admin/users/$SENDER_ID" "" -H "authorization: Bearer $ADMIN_TOKEN"
check "admin detail transfers" 2 "$(jget "len(d['transfers'])")"
check "admin detail counts transfers" 2 "$(jget "d['counts']['transfers']")"
check "admin detail holdings" 200.25 "$(jget "d['network_holdings'][0]['amount']")"
# Errors: insufficient, self, not found, daily cap, validation.
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":9999,"source":"holding","network":"trc20"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-holding"
check "insufficient holding 422" 422 "$STATUS"
check "insufficient holding code" insufficient_holding "$(jget "d['error']['code']")"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":9999,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-balance"
check "insufficient balance 422" 422 "$STATUS"
check "insufficient balance code" insufficient_balance "$(jget "d['error']['code']")"
req POST /transfers/send '{"receiver_email":"sender@example.com","amount":1,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-self"
check "send self 422" 422 "$STATUS"
check "send self code" self_transfer "$(jget "d['error']['code']")"
req POST /transfers/send '{"receiver_email":"nobody@example.com","amount":1,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-missing"
check "send receiver not found 404" 404 "$STATUS"
check "send receiver not found code" receiver_not_found "$(jget "d['error']['code']")"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":100000,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-daily"
check "daily cap 422" 422 "$STATUS"
check "daily cap code" daily_limit "$(jget "d['error']['code']")"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":1.234,"source":"holding","network":"trc20"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-3dp"
check "amount 3dp 400" 400 "$STATUS"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":1.5,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-frac"
check "balance fractional 400" 400 "$STATUS"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":0.5,"source":"holding","network":"trc20"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-min"
check "amount below min 1 is 400" 400 "$STATUS"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":1,"source":"holding"}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-network"
check "holding without network 400" 400 "$STATUS"
req POST /transfers/send '{"receiver_email":"receiver@example.com","amount":1,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN"
check "send without idempotency key 400" 400 "$STATUS"
# Suspended receiver: lookup still found (no status leak), send rejected.
req POST /auth/register '{"full_name":"Suspended Receiver","email":"suspended-receiver@example.com","password":"SuspendedPass123","client_type":"browser"}'
SUSPENDED_ID="$(jget "d['user']['id']")"
req PATCH "/admin/users/$SUSPENDED_ID" '{"status":"suspended"}' -H "authorization: Bearer $ADMIN_TOKEN"
# Suite shares the 60/min admin-mutation rate limit; wait out the
# fixed window and retry once instead of cascading false failures.
if [ "$STATUS" = "429" ]; then sleep $((62 - $(date +%S))); req PATCH "/admin/users/$SUSPENDED_ID" '{"status":"suspended"}' -H "authorization: Bearer $ADMIN_TOKEN"; fi
check "suspend receiver 200" 200 "$STATUS"
req POST /transfers/lookup '{"email":"suspended-receiver@example.com"}' -H "authorization: Bearer $SENDER_TOKEN"
check "lookup suspended still found, no status leak" 200 "$STATUS"
req POST /transfers/send '{"receiver_email":"suspended-receiver@example.com","amount":1,"source":"balance","network":null}' -H "authorization: Bearer $SENDER_TOKEN" -H "idempotency-key: transfer-err-suspended"
check "send suspended receiver 422" 422 "$STATUS"
check "send suspended code" receiver_unavailable "$(jget "d['error']['code']")"
# Failed sends changed nothing.
req GET /wallet "" -H "authorization: Bearer $SENDER_TOKEN"
check "sender balance unchanged after failed sends" 60 "$(jget "d['wallet']['demo_credit_balance']")"
check "sender holdings unchanged after failed sends" 200.25 "$(jget "d['wallet']['network_holdings'][0]['amount']")"


echo
echo "PASS=$PASS FAIL=$FAIL"
[ "$FAIL" -eq 0 ]
