# TETHERLAB — Security Implementation & Review

Scope: local development build. This is an engineering self-review, not an
independent audit. Production use requires the gates in
`docs/operations.md` plus independent review.

## Implemented controls

**Authentication & sessions**
- Argon2id password hashing (local mode); passwords never stored/logged
  in plaintext, never in Firestore/local files as plaintext.
- Password policy (≥10, upper/lower/digit) enforced client + server.
- HS256 JWT (12h) with server-only secret; Firebase mode verifies RS256
  ID tokens against Google JWKS (`aud`/`iss`/`exp`, algorithm pinned).
- Rate limits on register/login; identical forgot-password response
  (enumeration protection); suspended accounts blocked at login and on
  every authenticated request.
- Desktop token in OS credential store (Windows Credential Manager);
  browser builds use sessionStorage; admin uses sessionStorage.

**Authorization**
- RBAC (`user`/`admin`/`super_admin`) checked in the Rust API on every
  admin route — hiding UI is never the boundary.
- Only super_admin can grant super_admin; self-suspend/demote blocked.
- Ownership checks on wallet/ledger/simulations/notifications/invoices.
- Firestore rules deny all direct client writes to privileged
  collections; owner-scoped reads only; locked-mode default.

**Money-like integrity (fictional values, real controls)**
- Atomic demo-credit debits/credits under one write lock; negative
  balances impossible; ledger entry with `balance_after` per movement.
- Idempotency-Key required for simulations, credit requests, invoices,
  admin credit adjustments; replays return the stored response.
- Subscription entitlement only via HMAC-verified webhook matched on
  reference/amount/currency, idempotent; admin manual approve impossible
  (400); closed-invoice payments conflict instead of granting.
- Test-double provider labelled end-to-end; invents no payment address;
  test webhook simulation gated by provider type + env flag.

**Platform**
- Tauri least-privilege capability (window controls only), strict CSP,
  no fs/shell/arbitrary-network IPC; IPC validates token shape/size.
- Input validation + bounds on every mutating endpoint; structured
  errors without internals; audit log for privileged actions.
- Maintenance mode + feature flags enforced server-side.
- No secrets in repo (`.env` gitignored, template only); Firebase Admin
  credentials server-side only by design.

**Product-truth controls**
- Schema separation of local-simulation vs testnet records;
  `broadcast_available: false`; no hash/confirmation fields populated;
  no contract/payment address invented; Sepolia/BSC "no official USDT"
  stated in UI; fictional-value labelling on every surface.

## Residual risks / not yet done

- Local JSON store is single-node dev persistence (no multi-instance
  locking, no encryption at rest beyond OS disk encryption). Firestore
  adapter is PARTIAL until emulator-verified.
- Local auth has no email verification transport, MFA, or breach-password
  screening; Firebase mode provides verification/reset but is untested
  without a project.
- SSE token travels as a query parameter (EventSource limitation) —
  acceptable on localhost/TLS; production should use short-lived scoped
  tickets or header-capable transport. Tokens in URLs can leak via logs:
  API tracing does not log query strings at info level, but a reverse
  proxy might. Flagged for production hardening.
- No CAPTCHA/App Check on desktop (no provider exists); rate limiting is
  per-process in-memory.
- Webhook endpoint has no replay window beyond invoice state machine;
  a real provider integration must add timestamp tolerance + provider
  re-query per its docs.
- Unsigned Windows binary (SmartScreen), no updater (by design until
  signing keys exist).
- Dependency audit: `cargo audit` / `npm audit` results recorded in
  STATUS.md when run; no paid scanning service used.
- Independent security audit: not done. Required before real payments
  or production user data.
