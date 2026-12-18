# TETHERLAB API

Base (local): `http://127.0.0.1:8787` · Auth: `Authorization: Bearer <token>`
(local JWT or Firebase ID token depending on `AUTH_MODE`).
Errors: `{ "error": { "code": "...", "message": "..." } }`.
Mutations marked † require an `Idempotency-Key` header; replays return the
stored response. Lists accept `search, network, status, sort, dir, page,
page_size` (simulations also `from, to` as YYYY-MM-DD) and return
`{items, total, page, page_size}`.

## Public
- `GET /health` — status, version, auth mode, store backend, payment provider
- `GET /config/public` — auth mode, Firebase web config (firebase mode),
  settings/feature flags, networks, test-double flag

## Auth
- `POST /auth/register` `{full_name,email,password}` (local mode)
- `POST /auth/login` `{email,password}` (local mode)
- `POST /auth/session` — sync/create profile from Firebase ID token
- `POST /auth/forgot-password` `{email}` — enumeration-safe response
- `GET|PATCH /auth/me`, `POST /auth/change-password` (local mode)

## User
- `GET /catalogue/products` — active packages (remote-controlled)
- `GET /networks` — verified testnet config, `broadcast_available:false`
- `GET /announcements`
- `GET /dashboard?range=daily|weekly|monthly`
- `POST /simulations` † `{product_id}` — atomic demo-credit debit +
  LOCAL SIMULATION record (reference is not a tx hash)
- `GET /simulations`, `GET /testnet/records` (separate schema)
- `GET /wallet`, `GET /wallet/ledger`
- `GET|POST /wallet/credit-requests` †
- `GET /notifications`, `POST /notifications/{id}/read`,
  `POST /notifications/read-all`
- `GET /payments/plans`, `GET|POST /payments/invoices` †
  `{plan_id,network}` — software access only, never tokens/credits
- `POST /payments/webhook/{provider}` — HMAC-SHA256
  `x-tetherlab-signature` over raw body; only path that grants Pro
- `POST /payments/invoices/{id}/simulate-verified-webhook` — local
  test-double only, gated by env; labelled test event
- `GET /events?token=…` — SSE `update` events (catalogue/settings/…)

## Admin (role admin/super_admin, enforced server-side)
- `GET /admin/stats`
- `GET|POST /admin/products`, `PATCH|DELETE /admin/products/{id}`,
  `POST /admin/products/reorder` `{ids}`
- `GET /admin/users`, `PATCH /admin/users/{id}` `{status,role}`,
  `GET /admin/users/{id}/simulations`
- `POST /admin/credits/adjust` † `{user_id,amount,reason}` (signed)
- `GET /admin/credit-requests`,
  `POST /admin/credit-requests/{id}/review` `{approve,note}`
- `GET /admin/payments`,
  `POST /admin/payments/{id}/review` `{action:reject|mark_refunded,note}`
  — manual approve is rejected with 400 by design
- `GET|PATCH /admin/settings` (app name, maintenance, banner, feature flags)
- `GET|POST /admin/announcements`, `PATCH|DELETE /admin/announcements/{id}`
- `GET /admin/networks`, `PATCH /admin/networks/{id}` `{enabled}`
- `GET /admin/plans`, `PATCH /admin/plans/{id}`
- `GET /admin/audit-logs`

## Behaviour guarantees
- Maintenance mode blocks non-admin mutations (503); feature flags and
  disabled networks are enforced server-side.
- Suspended accounts are rejected on login and every request.
- Rate limits on auth endpoints (per email/minute window).
- Every privileged action writes an audit-log entry; every demo-credit
  movement writes a ledger entry with `balance_after`.
