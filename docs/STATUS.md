# TETHERLAB — Status

Updated: 2026-12-20 — **v0.1.16, PARTIAL / not production-ready.**
Live: https://tetherlab.gt.tc — public landing page at `/` (software features/screenshots/download, no admin visible), admin panel at `/admin/` only,
backend PHP/MySQL at `/api` linked to both admin panel and native software.
Users register/sign in only in the software. Native: fixed 1024×640,
rounded borderless frame, clean header (one menu button, logo, theme toggle, minimize/close only), first-click fix (FocusScope focus-on-click off; regression test tests/first_click.rs), navigation drawer all 11 options visible/scrollable at 640px, dark/white theme toggle (default white), login
form only on open with register link, GitHub-release auto-update, unsigned
exe. Windows launch + live connection owner-verified; WebView2-absent launch
unproven. Firebase + real payments inactive. USDT/credits fictional,
nonredeemable, educational; not affiliated with Tether.

History below is the phase log (older entries may be superseded by above).

---

Updated: 2026-12-15 (Phase 5B Slint native desktop migration; awaiting user acceptance)
Mode: LOCAL DEVELOPMENT ONLY. No deployment, no Firebase project, no payment
processor account, no spend (strict ₹0). Educational: all
USDT / credits are fictional, labelled LOCAL. Testnet mode is
read-only configuration/status; transaction broadcast is unavailable and never
faked.

| Phase | Scope | Status | Evidence |
|---|---|---|---|
| 1 | Research + architecture | PASS | `docs/phase-01-architecture.md` (official sources, contradictions resolved) |
| 2 | Design system | PASS | Extracted `@tetherlab/design-system` light-first/OS-dark tokens, local Space Grotesk/Plus Jakarta Sans/JetBrains Mono; desktop migrated in design Phase 3, admin migrated in design Phase 4 |
| 3 | Desktop shell + navigation | PASS (web) / PARTIAL (native) | Extracted top header/account sidebar/mobile drawer, Ctrl+K/1/2/3/,, toasts/drawers/modals; Tauri custom title bar coded, Windows launch unverified |
| 4 | Authentication | PARTIAL | Local Argon2+JWT PASS (integration); Firebase Auth + JWKS verification coded, untested without project |
| 5 | Dashboard | PASS | Server data, chart ranges, network breakdown, recent runs, announcements |
| 6 | Six-product catalogue | PASS | API-fetched; seeded prices match brief; admin edit reflected without rebuild (integration) |
| 7 | engine | PASS | Atomic debit, idempotent, educational step log, no hash fabricated |
| 8 | wallet + ledger | PASS | Atomic/idempotent, requests + admin review, immutable ledger |
| 9 | Crypto subscription payments | PARTIAL | Adapter + HMAC webhook verification + labelled test double PASS; no real provider/address (not authorized) |
| 10 | Rust Axum backend | PASS | fmt clean, clippy clean, 8 unit tests, 34 integration tests |
| 11 | Firebase/Firestore | PARTIAL | Rules + emulator config + seed + rules tests written; rules tests NOT RUN (no Java); Firestore persistence adapter not activated (no project/credentials) |
| 12 | Web admin platform | PASS | Extracted design system; dashboard/products/users/credits/payments/content/system/audit, RBAC server-side |
| 13 | Realtime sync | PASS | SSE updates + 30s polling fallback; catalogue/settings propagate without rebuild |
| 14 | Security | PARTIAL | `docs/security-review.md`; secret scan clean; npm audit policy-blocked (not clean); no independent audit |
| 15 | Testing + optimization | PARTIAL | Typecheck 5/5, shared 4/4, design 6/6, adapter 8/8, desktop migration 8/8, admin migration 10/10, desktop functional 16/16, admin functional 43/43, Rust 8/8, integration 34/34; no load/perf test on Windows |
| 16 | Windows packaging | PARTIAL | Portable PE32+ exe cross-built and hash-verified; NSIS installer BLOCKED (makensis absent); first Windows launch unverified |
| 17 | Final QA + delivery | PASS (local scope) | A-to-Z report + source ZIP + portable exe in goal files/ |

## Verification log (2026-12-15)
- `npm run typecheck` — PASS (shared, ui, desktop, admin)
- `npm test` — shared 4/4 PASS
- `npm run build` — desktop + admin PASS (desktop JS ~285 kB / gzip ~86 kB)
- `cargo test` (services/api) — 8/8 PASS (incl. x509 RSA extraction vs openssl)
- `cargo fmt` + `cargo clippy --all-targets` — clean, 0 warnings
- API integration (`scripts/integration_test.py`, fresh seeded store) — 34/34 PASS
  (auth, catalogue prices, idempotent, RBAC, remote catalogue edit,
  credit request approval, invoice/test-webhook entitlement, manual-approve
  impossibility, bad-signature rejection, suspension, audit log)
- UI smoke (headless Chromium, real login flows) — 8 screenshots, desktop
  overview/simulator/networks/payments + admin dashboard/products verified visually
- Secret scan over tracked files — no matches
- `npm audit` — BLOCKED by registry policy (`policy_denied`); not a clean result
- Firestore rules tests — NOT RUN (Java absent for emulator)

## Environment
- Node v24.22.1, npm 10.9.4; cargo/rustc 1.100.1 in ~/.cargo/bin
- Targets: x86_64-unknown-linux-gnu, x86_64-pc-windows-msvc; cargo-xwin present
- makensis / mingw / Java absent at check time
- Builds run at low concurrency; no other user job stopped or paused

## Approval gates (not authorized yet)
- Firebase project creation / credentials
- Payment processor account / real receiving addresses
- Any external deployment, DNS, publication, paid service
- Updater signing keys, Windows code-signing certificate
- Production launch, real subscriptions, mainnet anything (out of scope)

## Design-system integration
- Phase 1 extraction and Phase 2 Tauri adapters: complete.
- Phase 3 desktop UI replacement: complete locally; all 11 routes preserved,
  no manual theme switch, no marketplace content, admin untouched.
- Phase 4 web-admin adaptation: complete locally; all 8 routes/actions,
  auth/RBAC/API/audit/payment controls preserved, no manual theme switch,
  no marketplace content, desktop untouched.
- Windows desktop renderer dependency: UNRESOLVED. The existing Tauri
  Windows executable depends on Microsoft WebView2 Runtime and is not
  WebView2-free. Phase 4 did not modify the desktop renderer/packaging or
  introduce WebView2 into the browser-based admin. A future separately
  approved architecture phase is required to remove that dependency.
- Windows runtime remains UNVERIFIED until first launch/WebView2/fonts/
  navigation/clipboard/resizing/OS theme/API/auth/simulator/payment/
  transaction checks run on actual Windows.

## Phase 5B — Slint native desktop (2026-12-15)
- `apps/desktop-native/`: Slint 1.19.1 + Rust, Winit, FemtoVG/OpenGL primary,
  CPU software fallback, accessibility enabled, exact design tokens/fonts,
  all 11 routes + auth against the unchanged Rust/Axum API, Windows Credential
  Manager session storage via keyring, SSE + 30s health polling.
- Tauri desktop retained isolated for rollback (`pre-phase5b-tauri-desktop`
  branch at Phase 5A commit); web admin/design-system/pristine SWIPECHAIN
  unchanged. No backend/API contract change.
- Windows x64 exe cross-built (static CRT, inbox DLL imports only, zero
  webview2/msedgewebview/WebView2Loader/webkit strings). Actual Windows launch
  without WebView2, Narrator/NVDA, IME, DPI/multi-monitor, Snap Layouts and
  performance remain UNVERIFIED / NOT MEASURED — no Windows machine available.
- Evidence + 22-item report: goal `hidden_files/design-phase-5b/` and
  `files/TETHERLAB-Phase-5B-Native-Desktop-Report.md`. Stop for user acceptance;
  Phase 6/7, deployment, payment/Firebase activation, signing, release not started.

## Google login removed (2026-12-17, owner request)
- Phase 6E Google sign-in removed completely: web GIS buttons, native
  system-browser PKCE flow, server Google endpoints/JWKS/config, shared
  Google client code, GIS CSP origins. Local email/password auth, sessions,
  RBAC, and payments test-double unchanged. Firebase adapter
  boundary (pre-existing, inactive) is separate and untouched.
- Migration `0004_external_identities.sql` file retained (applied migrations
  are immutable); existing databases keep the now-unused
  `external_identities` table harmlessly. No code reads or writes it.
- InfinityFree static package + `.htaccess` retained without GIS origins.
- Still PARTIAL / not production-ready: no verified zero-cost persistent API
  host, cross-site cookie blocked, Windows runtime unverified.
