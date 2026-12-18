# TETHERLAB

Premium educational **USDT testnet / local-simulation** software:
Slint native Windows desktop app (Phase 5B) + connected web admin + Rust Axum API,
Firebase-ready auth/data layer.

> **Truth rules.** Simulated USDT and demo credits are fictional, have no
> cash value and are never redeemable. Testnet mode is separate and
> read-only in this build (broadcast unavailable; no fabricated hashes,
> confirmations, balances, contracts or payment addresses). Crypto
> subscription payments buy software access only and are granted solely
> after independent webhook verification. No seed phrases or private keys
> are ever requested. TETHERLAB is not affiliated with Tether.

**Status: local development build.** No deployment, Firebase project,
payment processor or production launch is configured or authorized.
See `docs/STATUS.md` for honest PASS/PARTIAL/BLOCKED per phase and
`docs/phase-01-architecture.md` for research + decisions.

## Layout

```
apps/desktop-native/ Slint 1.19.1 + Rust native desktop (no WebView2/browser engine)
apps/desktop/     Tauri 2 + React/TypeScript/Tailwind desktop (rollback, isolated)
apps/admin/       Web administration platform (remote catalogue/users/credits/…)
packages/shared/  Typed contracts + API client (mirrors Rust serde models)
packages/design-system/ Extracted design system (tokens, fonts, primitives)
packages/ui/      Legacy UI package (no longer used by desktop or admin)
services/api/     Rust Axum API — authoritative backend
firebase/         Firestore rules, emulator config, rules tests
scripts/          Dev runners, integration tests, Firestore seed
docs/             Architecture, status, operations, security
```

## Run locally

Prerequisites: Node ≥20, Rust stable (`~/.cargo/bin` on PATH).

```bash
npm install
npm run dev          # API :8787 + desktop UI :5173 + admin :5174
# or individually:
npm run dev:api
npm run dev:desktop
npm run dev:admin
```

Native desktop (Phase 5B): `cd apps/desktop-native && cargo run --release`
(Slint + Winit, FemtoVG/OpenGL primary, CPU software fallback; no
WebView2/Chromium/Electron/WebKit in this app). Windows launch without
WebView2 installed remains UNVERIFIED until tested on actual Windows.
The retained Tauri shell (`apps/desktop`) is rollback only and is **not**
WebView2-free.

### Local development accounts

Known development accounts exist only in debug/`dev-tools` builds started
through `scripts/dev-api.sh` (explicit `TETHERLAB_ENV=development` +
`TETHERLAB_SEED_DEV_ACCOUNTS=1`); the sign-in screen shows them only in
Vite dev builds. Production builds contain neither the accounts nor their
passwords, and a fresh production store seeds no administrator. The first
production administrator is created offline, once, via
`TETHERLAB_BOOTSTRAP_ADMIN_EMAIL` +
`TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE` (see `.env.example`); remove both
after use. There is no public admin registration and no default password.

## Verify

```bash
npm run typecheck
npm test                       # shared/design/adapter/desktop+admin migration tests
npm run build                  # desktop + admin production builds
npm run test:api               # Rust unit tests
# API integration (fresh store, explicit test mode + disposable credentials):
# start the API with TETHERLAB_ENV=test TETHERLAB_SEED_DEV_ACCOUNTS=1
# ALLOW_TEST_PAYMENTS=1 PAYMENT_WEBHOOK_SECRET=<disposable>
# SEED_ADMIN_EMAIL/SEED_ADMIN_PASSWORD=<disposable>, then:
# TEST_ADMIN_EMAIL=... TEST_ADMIN_PASSWORD=... \
#   API_BASE=http://127.0.0.1:8799 python3 scripts/integration_test.py
```

## Configuration

Copy `.env.example` to `.env`. Defaults fail closed: local auth, local
JSON store under `services/api/data/`, labelled payment test double with
test payments disabled and webhook verification unconfigured until a secret
is explicitly set.
Firebase mode (`AUTH_MODE=firebase`) and a real payment provider require
accounts/credentials that this build does not create — see
`docs/operations.md` for the approval gates.
