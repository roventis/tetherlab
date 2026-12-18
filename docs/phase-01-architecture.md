# TETHERLAB — Phase 1: Research & Architecture

Date: 2026-12-15 · Status: PASS (local architecture; production gates open)
Scope guardrails: local development only, strict ₹0, no Firebase project,
no payment-processor account, no deployment/publication. Educational
simulator: simulated USDT / demo credits are fictional; testnet mode is
separate and read-only in this build; nothing is fabricated (no hashes,
confirmations, balances, contract or payment addresses).

## 1. Environment (verified)

| Item | Value |
|---|---|
| Node / npm | v24.22.1 / 10.9.4 |
| cargo / rustc | 1.100.1 (`~/.cargo/bin`, not on PATH) |
| Rust targets | x86_64-unknown-linux-gnu, x86_64-pc-windows-msvc |
| cargo-xwin | present |
| makensis / mingw / Java | not found at first check |
| RAM | constrained by concurrent user jobs → builds at `CARGO_BUILD_JOBS=2`, no other job stopped |

Registry-current versions at build time: React 19.2/19.3, Vite 8.4.4,
Tailwind CSS 4.3.5, TypeScript 5.9.3 (pinned; TS 7 exists but is unproven
with this toolchain), lucide-react 1.92, @tauri-apps/cli 2.13.1 /
api 2.13.0 (Tauri 3 is alpha; brief requires Tauri 2), Axum 0.8.9.

## 2. Research findings (official sources)

### Firebase
- Email/password auth, verification and password reset are built in
  (firebase.google.com/docs/auth/web/password-auth). Enable
  email-enumeration protection + password policy in console.
- Firestore rules gate on `request.auth.uid` / `request.auth.token.<claim>`;
  enforce `email_verified` in rules, not just UI. Custom claims are set
  **only** from a privileged server (Admin SDK `setCustomUserClaims`),
  ≤1000 bytes, propagate after token refresh
  (firebase.google.com/docs/auth/admin/custom-claims).
- **App Check has no Windows/desktop provider** (Apple, Android, Web
  reCAPTCHA Enterprise only; Auth support is Preview). Enforcing App Check
  would block the Tauri client; needs a custom provider or no enforcement
  for desktop. reCAPTCHA Enterprise free tier is 10k assessments/month.
- Emulator Suite runs Auth (9099) + Firestore (8080) locally with a
  `demo-` project id — no real project/credentials/billing; rules are
  unit-testable with `@firebase/rules-unit-testing`
  (firebase.google.com/docs/rules/unit-tests). Firestore emulator needs Java.
- Spark (₹0): Firestore 1 GiB, 50k reads/day, 20k writes/day hard caps;
  **no Cloud Functions / Cloud Storage / phone auth on Spark**. Therefore
  privileged logic (custom claims, payment verification) must run in
  TETHERLAB's own Rust API, not Cloud Functions.

### Testnets & "USDT" truth table
| Network | Testnet | Chain ID | Official USDT test contract? |
|---|---|---|---|
| TRON | Shasta (stable) / Nile | 2494104990 / 3448148188 | TRON-provided test token on Shasta `TG3XXyExBkPp9nzdajDZsozEu4BkaSJozs` (official TRON docs example). **Not Tether-issued.** No Nile address in official docs — do not hardcode from third-party lists. |
| Ethereum | Sepolia | 11155111 | **None.** Tether lists mainnet only. Any Sepolia "USDT" is a third-party mock. |
| BNB Chain | BSC testnet | 97 | **None.** BSC "USDT" is bridged Binance-Peg, not Tether-issued; nothing for testnet. |

Sources: developers.tron.network/docs/networks,
developers.tron.network/docs/getting-testnet-tokens-on-tron,
ethereum.org/developers/docs/apis/json-rpc,
docs.bnbchain.org/bnb-smart-chain/developers/wallet-configuration,
tether.to/en/supported-protocols.

Decision: testnet mode ships as **read-only verified configuration**
(chain IDs, explorers, faucets, official-contract truth above) with
`broadcast_available: false` enforced in schema, API and UI. No wallet
signing, no seed phrases, no fabricated hashes/confirmations. A future
broadcast phase needs a separately approved design (external wallet
signing, verified contracts, faucet-funded test wallets).

### Crypto payments
- BTCPay Server: free, self-hosted, non-custodial; USDT-Tron is a
  community plugin, not core; webhooks verified via HMAC-SHA256
  `BTCPay-Sig` over the raw body; no recurring pull payments — renewals are
  fresh user-approved invoices (docs.btcpayserver.org).
- NOWPayments: hosted, IPN HMAC-SHA512; "subscriptions" are email payment
  links; fees/KYC/India eligibility unverified from official sources.
- Coinbase Commerce: portal inaccessible since 2026-03-31; successor is
  US/Singapore entities only — excluded.
- Webhooks need a public HTTPS endpoint → incompatible with purely local
  operation. Entitlement rule: grant only after signature verification +
  amount/currency/reference match, idempotently; never trust client claims
  or `success_url`; admin manual review must not grant access.

## 3. Architecture decisions (contradictions resolved)

1. **Authoritative writes:** Rust Axum API is the only writer of balances,
   catalogue, entitlements and audit. Clients never write Firestore for
   privileged data; `firebase/firestore.rules` denies it. This resolves
   "Firestore as database" vs "server-side validation/atomicity": Firestore
   is the production persistence behind the API's store boundary, not a
   client-writable database.
2. **Persistence backends:** `local_json` store (atomic temp+rename,
   single write lock ⇒ atomic credit/simulation ops) is authoritative in
   this build. Firestore REST adapter + rules + emulator seed tooling are
   provided (`services/api/src/firestore.rs`, `firebase/`,
   `scripts/seed-firestore.mjs`) and activate only with server-side
   credentials; status PARTIAL until verified against the emulator with a
   real/demo project. The API reports its backend honestly (`/health`,
   admin stats).
3. **Auth:** two providers, one contract. `local` (default): Argon2id
   password hashes, HS256 JWT, server-only secret (env or generated file
   under `data/`, never in repo) — labelled "Local dev auth" in UI.
   `firebase`: clients use Firebase Auth; API verifies ID tokens (RS256)
   against Google's official x509 certificate map
   (`robot/v1/metadata/x509/securetoken@system.gserviceaccount.com` — not a
   JWKS; RSA components extracted from the cert DER) with `aud`/`iss`/`exp`
   checks and algorithm pinning; role from the server-side user record
   (mirrors custom claim). Manual verification is revocation-blind (no
   Admin SDK for Rust); revocation/custom-claims management would need a
   privileged service. Firebase Admin credentials never ship in clients.
   No plaintext passwords anywhere.
4. **Realtime sync:** API Server-Sent Events (`/events`, token-verified)
   push catalogue/settings/announcement/credit/payment changes to desktop
   + admin; 30s health polling is the fallback. Firestore client listeners
   are deliberately not used (would require client read access to
   privileged collections and a second contract).
5. **Desktop token storage:** OS credential store via Tauri IPC + `keyring`
   crate with `windows-native` feature (Windows Credential Manager).
   Stronghold is explicitly not used (maintainers: deprecated, removed in
   v3, despite the docs page still listing it). Browser dev build uses
   `sessionStorage`. Webview capability is least-privilege: window
   controls + the four custom commands only, and custom commands are
   deny-by-default via `AppManifest::commands` in `build.rs` (otherwise
   they are open to all windows). No fs/shell IPC.
6. **Payments:** provider-adapter trait in Rust; this build ships
   `LocalTestDoubleProvider`, labelled in API + UI, inventing **no**
   receiving address. Webhook path (HMAC-SHA256 over raw body, constant-time
   compare, amount/currency/reference match, idempotent) is the real
   verification path; the test double fires signed test events through it
   only when `ALLOW_TEST_PAYMENTS=1`. Admin review can reject/mark-refunded
   only — manual approve returns 400 by design.
7. **Simulation vs testnet separation:** distinct schemas
   (`SimulationRun` vs `TestnetRecord`), distinct UI badges
   (LOCAL SIMULATION · fictional / TESTNET · read-only), distinct history
   surfaces. Simulation references are `SIM-…` internal IDs, explicitly
   "not a tx hash".
8. **Updater:** architecture only. Tauri updater requires a signing
   keypair + HTTPS endpoint; shipping unsigned auto-update is refused.
   Disabled until a release channel + keys are approved; documented in
   `docs/operations.md`.
9. **Windows packaging from Linux:** Tauri's documented cross-compile
   recipe (`cargo-xwin` + NSIS + lld/llvm) is officially "last resort",
   less tested than a Windows VM/CI. MSI/WiX is Windows-only. Portable
   `.exe` is the realistic Linux-produced artifact here (makensis absent);
   installer + first launch + WebView2/Credential Manager behaviour
   require Windows evidence and are reported as such, never claimed from
   Linux. Updater signing (free, mandatory, key loss = fatal) is not
   Authenticode signing (paid ⇒ SmartScreen warnings under ₹0).
10. **Monorepo, minimal deps:** npm workspaces — `apps/desktop` (Tauri 2 +
    React/TS/Tailwind 4), `apps/admin`, `packages/shared` (typed contracts
    + API client), `packages/ui` (design system), `services/api` (Axum).
    No router/state/chart libraries: hash routing, context, custom SVG
    chart, lucide icons only.

## 4. Data model (collections)

users, userProfiles, roles, products, networks, demoWallets, creditLedger,
simulationRuns, testnetRecords, paymentInvoices, paymentEvents,
notifications, announcements, systemSettings, featureFlags, auditLogs
(+ idempotency records server-side). Money-like values: demo credits are
integers; simulated amounts are display numbers; subscription price is a
decimal string. Ledger entries carry `balance_after`; audit entries are
append-only.

## 5. API contract (summary)

Public: `GET /health`, `GET /config/public`.
Auth: register/login/session/forgot-password/me/change-password.
User: catalogue, networks, announcements, dashboard, simulations (POST
requires `Idempotency-Key`), testnet records, wallet/ledger/credit
requests, notifications, payment plans/invoices, provider webhook, SSE
`/events`. Admin (RBAC): stats, product CRUD+reorder, users
(suspend/reactivate/role), credit adjust/request review, payment review
(reject/refund only), settings/feature flags, announcements, networks,
plans, audit logs. Errors: `{error:{code,message}}` with correct HTTP
status. Rate limits on auth endpoints; maintenance mode blocks non-admin
mutations; feature flags enforced server-side.

## 6. Threat model (top risks → controls)

| Risk | Control |
|---|---|
| Client grants itself credits/Pro | Server-authoritative balances/entitlements; rules deny client writes; webhook-only entitlement |
| Replay/double-spend of simulation or invoice | Idempotency-Key required + stored response replay; atomic debit under write lock |
| Forged payment webhook | HMAC signature over raw body, constant-time compare, amount/currency/reference match, closed-invoice conflict |
| Admin privilege escalation | RBAC in API per request; super_admin grant restricted; self-suspend/demote blocked |
| Credential leakage | Argon2id hashes; secrets in env/`data/` only; no Admin SDK keys in clients; secret scan in QA |
| Fake blockchain claims | Schema-level separation; `broadcast_available:false`; no hash fields populated; UI labelling everywhere |
| Counterfeit USDT / mainnet harm | No token creation, no mainnet config, no seed/private-key handling anywhere |
| Suspended user keeps access | Status checked on login and every authenticated request |
| Email enumeration | Identical forgot-password response; rate-limited auth |
| XSS/webview escape | Tauri CSP, least-privilege capabilities, no fs/shell IPC |

## 7. Phase gates

Each phase: implement → run tests/builds → record PASS/PARTIAL/BLOCKED in
`docs/STATUS.md` with commands + evidence. Production gates that remain
closed without separate user approval: Firebase project/credentials,
payment provider account + receiving addresses, deployment/DNS/publication,
updater signing keys + release channel, Windows installer signing,
mainnet anything (permanently out of scope).

## 8. Known blockers entering implementation

- No Java → Firestore emulator/rules tests cannot run until installed.
- No makensis → NSIS installer likely blocked on this VM; portable exe
  via cargo-xwin is the fallback artifact.
- No Windows machine evidence → first launch, WebView2, Credential
  Manager, installer behaviour all unverified until owner tests.
- Firebase/payment production paths unverifiable without accounts
  (not authorized, ₹0).
