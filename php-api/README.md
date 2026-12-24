# TETHERLAB PHP API (InfinityFree)

PHP 8 + MySQL backend implementing the exact contract in
`packages/shared/src/client.ts` / `types.ts` (same paths, methods, JSON
shapes, `{error:{code,message}}` errors) so the existing frontend works
unchanged with `VITE_API_URL=/api (same-origin)`.

No framework, no Composer, no long-running processes. PDO prepared
statements only. MySQL in production; SQLite supported for tests
(`driver` in config).

## Install on InfinityFree

1. In the InfinityFree control panel, create a MySQL database and note the
   host (`sqlXXX.infinityfree.com`), database name, username, password.
2. Upload this `php-api/` directory to `htdocs/api/` (so the API lives at
   `https://tetherlab.gt.tc/api/...`). Upload the frontend build to `htdocs/`
   with `VITE_API_URL=/api (same-origin)`.
3. Visit `https://tetherlab.gt.tc/api/install.php`, enter the database details
   and choose the super administrator name/email/password.
   The installer creates tables, creates **only** network/settings configuration
   (3 networks, settings — no demo accounts/products/plans, no
   balances, no runs), creates your super admin, writes `config.php`
   (database credentials + generated JWT/webhook secrets) and
   `install.lock`, then refuses to run again.
4. **Delete `install.php` from the server.**
5. Verify `https://tetherlab.gt.tc/api/health` returns `"database_ready":true`,
   then sign in with the admin account.

`config.php` is blocked over HTTP three ways: `.htaccess` rewrite deny,
a PHP guard that returns 403 on direct access, and it returns no output.
Never commit it (see `.gitignore`). `schema.sql` is the same MySQL DDL for
manual import; importing it alone creates empty tables with no seed/admin —
prefer `install.php`.

If the API must live somewhere other than `/api`, set `base_path` and
`cookie_path` in `config.php` to that path.

## Auth & security model (mirrors the Rust API)

- Access token: HS256 JWT, 15 minutes, bound to a server session
  (`sid` + `auth_version` checked against the DB on every request; role
  always read from the DB).
- Refresh token: opaque, only its SHA-256 hash stored; 12-hour absolute
  session expiry; rotation on every refresh. Reuse of a rotated token
  revokes the session (10-second grace returns `409 refresh_conflict` for
  concurrent tabs, which the client retries).
- Browser clients get the refresh token only as an HttpOnly,
  `SameSite=Lax`, `Path=/api` cookie (`Secure` on HTTPS):
  `tetherlab_refresh` (desktop) / `tetherlab_admin_refresh` (admin),
  selected by the `x-tetherlab-app` header. Tauri/native clients get it in
  JSON and are rejected from a real browser `Origin`.
- Cookie-authenticated mutations (refresh/logout/logout-all) require the
  `x-tetherlab-csrf: 1` header and a same-host (or allowlisted)
  `Origin`/`Referer`.
- Passwords: `password_hash` with Argon2id when available, else bcrypt.
  Policy: 10–128 chars, upper + lower + number. Unknown-email login
  verifies against a dummy hash (no account enumeration).
- Rate limits in the `rate_limits` table (per IP + account, fail closed):
  register, login, refresh, logout, forgot/reset/change password, and
  60/min admin mutations.
- RBAC server-side: `user` / `admin` / `super_admin`. Settings, network,
  and plan edits, credit adjustment, payment refund, admin password reset,
  and role changes are super-admin only; nobody reviews their own credit
  request/payment or adjusts their own credits; the last super admin
  cannot be demoted/suspended. Role/status/password changes revoke
  sessions.
- Runs are atomic: balance check + credit deduction + ledger entry in one
  transaction (`402 insufficient_demo_credits` rolls back), `TL-`
  reference, `Idempotency-Key` required and deduplicated (same key +
  different request = `409 idempotency_conflict`). Same for credit
  requests, invoices, and admin credit adjustment.
- Security headers on every response; CORS only for same-host or
  `cors_origins` allowlist, with credentials.

## Payments — no fake money

Only the labelled test-double provider exists: invoices are created
`awaiting_payment` with `payment_address: null` and
`provider_is_test_double: true`. Manual admin review can only **reject**
(admin+) or **mark refunded** (super admin, from `verified_paid` only);
it can never approve or grant Pro. Pro is granted only by
`POST /payments/webhook/local_test_double` with a valid
`x-tetherlab-signature` HMAC-SHA256 of the raw body using
`webhook_secret` from `config.php` (empty secret = webhook fails closed
with 503), amount/currency match, and a unique event fingerprint so a
duplicate webhook grants exactly once. Refund revokes exactly that
purchase's Pro duration; `refunded`/`rejected`/`expired` invoices are
closed. Connect a real provider before taking real payments — do not
hand out the webhook secret.

## Known platform limits

- **Email:** InfinityFree `mail()` is disabled/unreliable, so
  forgot-password stores a hashed 30-minute reset token and always returns
  the generic message; no email is sent and the token is never returned or
  logged. A super admin can reset a user's password via
  `POST /admin/users/{id}/reset-password`. Wire a real mailer (SMTP/API)
  before relying on self-service reset.
- **Realtime:** shared hosting cannot hold SSE streams. `GET /events`
  authenticates, sends one `connected` event + heartbeat, and closes; the
  client's `subscribeEvents()` reconnects with backoff.
  `GET /events/poll` returns `{events:[],server_time}` JSON for polling
  clients.
- **Google/Firebase login:** removed. `auth_mode` is `local`,
  `firebase` is `null` in `/config/public`; `POST /auth/session` is a
  profile sync for an existing server session only.

## Tests

```bash
PHP=/path/to/php bash tests/run-tests.sh
```

Copies the API to a temp dir, runs the real installer against SQLite,
starts PHP's built-in server, and exercises 120 checks with curl:
installer + lock + config protection, register/login/refresh rotation +
CSRF, insufficient/successful runs, idempotency replays, credit-request
review, RBAC denials (user/plain-admin vs super), admin CRUD, invoice
creation with null address, blocked manual approve, signed-webhook grant,
duplicate webhook, refund revoking Pro, SSE/poll, logout-all.
MySQL-specific paths (InnoDB, `FOR UPDATE`) are not exercised by the
SQLite suite — verify once on the real InfinityFree database after
install (health, register, login, one run after an admin credit grant).
