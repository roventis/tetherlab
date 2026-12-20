<div align="center">

# TETHERLAB

### Learn how USDT transfers work — without risking a cent.

Educational USDT testnet software: a native desktop app, a connected web
interface and admin platform, and a Rust API — with fictional local values,
read-only testnet configuration, and security treated as a feature.

[![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/Slint-1.19.1-blue)](https://slint.dev/)
[![React](https://img.shields.io/badge/React-19-61dafb?logo=react)](https://react.dev/)
[![TypeScript](https://img.shields.io/badge/TypeScript-5.9-3178c6?logo=typescript)](https://www.typescriptlang.org/)
[![Axum](https://img.shields.io/badge/Axum-0.8-black)](https://github.com/tokio-rs/axum)
[![SQLite](https://img.shields.io/badge/SQLite-WAL-003b57?logo=sqlite)](https://www.sqlite.org/)
[![Status](https://img.shields.io/badge/status-PARTIAL-yellow)](#status)
[![License](https://img.shields.io/badge/license-all%20rights%20reserved-lightgrey)](#license)

</div>

> **Truth rules.** USDT and credits in TETHERLAB are fictional, have no cash
> value, and are never redeemable. Testnet mode is separate and read-only in
> this build: no broadcast, and no fabricated hashes, confirmations,
> balances, contracts, or payment addresses. Subscription payments buy
> software access only, granted solely after independent webhook
> verification. No seed phrases or private keys are ever requested.
> TETHERLAB is not affiliated with Tether and does not issue, sell, custody,
> or redeem USDT.

## Screenshots

| Website — Overview | Website — USDT |
| --- | --- |
| ![Website overview](docs/screenshots/website-02-overview-v6.png) | ![Website USDT page](docs/screenshots/website-03-usdt-v6.png) |

| Native software — Overview | Website — Sign in |
| --- | --- |
| ![Native overview](docs/screenshots/software-02-native-overview-v6.png) | ![Native sign in](docs/screenshots/software-01-native-login-v6.png) |

## Features

| Area | What you get |
| --- | --- |
| **Native desktop** | Slint 1.19.1 + Rust, Winit, FemtoVG/OpenGL with CPU software fallback. No WebView2, Chromium, Electron, or WebKit. 11 routes, light-first with OS dark mode, bundled fonts. |
| **Web interface** | React 19 + TypeScript + Tailwind CSS 4, shared design system, hash routing, live catalogue/config updates over SSE. |
| **Admin platform** | 8 routes: dashboard, products, users, credits, payments, content, system, audit log. Remote catalogue, pricing, announcements, feature flags — no desktop release needed. |
| **Rust API** | Axum 0.8 authoritative backend. Every balance change is server-side, atomic, and idempotent. |
| **Database** | Relational SQLite (WAL) with versioned migrations, constraints, append-only ledger/audit, backup/restore, and a checksum-gated legacy importer. |
| **Auth & sessions** | Argon2id passwords, 15-minute access tokens, opaque rotating refresh tokens with reuse detection, logout/logout-all, password reset tokens, server-side RBAC. |
| **Networks** | TRC20 (TRON), ERC20 (Ethereum), BEP20 (BNB Smart Chain) — six configurable packages, fetched live from the server catalogue. |
| **Auto-update** | Desktop app checks GitHub releases on startup (silent when offline/up-to-date) and from Settings → Software update. Install is one click, user-approved only: asset + `SHA256SUMS.txt` downloaded over HTTPS from GitHub hosts, SHA-256 verified fail-closed, exe self-replaced with rollback, restart to finish. |
| **Payments** | Provider-adapter architecture with HMAC webhook verification and a labelled local test double. Paid access requires independent verification; manual approval cannot grant it. |

## Architecture

```mermaid
flowchart LR
    subgraph Clients
        N["Native desktop<br/>Slint + Rust"]
        W["Web interface<br/>React + TypeScript"]
        A["Admin platform<br/>React + TypeScript"]
    end
    API["Rust API<br/>Axum"]
    DB[("SQLite<br/>WAL, migrations")]
    N -->|HTTPS JSON + SSE| API
    W -->|HTTPS JSON + SSE| API
    A -->|HTTPS JSON + SSE| API
    API --> DB
```

One account works across the native software, the web interface, and admin.
Clients never modify balances directly; the API validates, transacts, and
audits every credit and run operation.

## Tech stack

- **Native:** Rust, Slint 1.19.1, Winit, FemtoVG/OpenGL + CPU fallback, OS credential store
- **Web/Admin:** React 19, TypeScript 5.9, Tailwind CSS 4, Vite 8
- **API:** Rust, Axum 0.8, Tokio, Argon2id, JWT access tokens
- **Data:** SQLite (bundled, WAL) via rusqlite; integer micro-unit amounts, no float money
- **Design:** shared `@tetherlab/design-system` package — tokens, typography, primitives

## Quickstart

Prerequisites: Node ≥ 20, Rust stable.

```bash
npm install
npm run dev            # API :8787 + web interface :5173 + admin :5174
```

Or run pieces individually:

```bash
npm run dev:api        # Rust API on http://127.0.0.1:8787
npm run dev:desktop    # web interface on http://127.0.0.1:5173
npm run dev:admin      # admin on http://127.0.0.1:5174
npm run dev:native     # native Slint desktop (release build)
```

There is no demo data: a fresh store contains only product configuration
(the 6 packages, 3 networks, plan and settings) — no accounts, balances,
runs or announcements. Every new user starts at 0 credits with empty
history. The first admin is created offline, once, via
`TETHERLAB_BOOTSTRAP_ADMIN_EMAIL` +
`TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE` (see `.env.example`). Existing
databases are never wiped automatically; for a clean start, stop the API,
move the old data directory aside, and start again with a fresh one.

## Verify

```bash
npm run typecheck      # 5 workspaces
npm test               # shared / design-system / adapter / migration tests
npm run build          # web interface + admin production builds
npm run test:api       # Rust API tests
npm run test:native    # native desktop tests
```

## Project structure

```
apps/desktop-native/   Slint + Rust native desktop (no browser engine, logo icon embedded in exe)
php-api/               PHP backend for InfinityFree hosting (same-domain /api)
apps/desktop/          Web interface (also retained Tauri shell, rollback only)
apps/admin/            Web administration platform
packages/shared/       Typed contracts + API client
packages/design-system/ Design tokens, fonts, primitives
services/api/          Rust Axum API — authoritative backend
firebase/              Firestore rules + emulator config (inactive boundary)
docs/                  Architecture, status, operations, security, screenshots
scripts/               Dev runners and integration/security tests
```

## InfinityFree hosting (live)

- Website: https://tetherlab.gt.tc — administrator access only (no user
  register/login/dashboard on the web; users register and sign in only in
  the native software, linked to the same backend)
- Admin panel: https://tetherlab.gt.tc/ and https://tetherlab.gt.tc/admin/
- Backend API: https://tetherlab.gt.tc/api/ (PHP + MySQL, same domain, so
  refresh cookies stay first-party)

InfinityFree runs PHP/MySQL only, so the hosted backend is `php-api/`
(59 endpoints, same contract as the Rust API). One upload package contains
admin panel at `/` and `/admin/`, backend at `/api/` (shared by the admin
panel and the native software):

```bash
bash scripts/package-infinityfree.sh   # dist-hosting/tetherlab-infinityfree.zip
```

Upload/unzip the zip contents into `htdocs/`, then open
`https://tetherlab.gt.tc/api/install.php` once and enter the MySQL details
from the InfinityFree panel plus your chosen super-admin name/email/password.
The installer creates tables, seeds catalogue configuration only (6 packages,
3 networks, plan, settings — no demo data), writes protected `config.php`,
and locks itself. Delete `api/install.php` after installing. DNS/SSL for a
new free subdomain can take some hours to propagate.


## Security model

- Fail-closed configuration: unset environment means production; missing
  secrets refuse startup instead of falling back.
- Sessions are durable and revocable; refresh-token reuse revokes the
  session. Browser access tokens live in memory only; refresh uses an
  HttpOnly cookie with CSRF and origin checks. Native refresh tokens live in
  the OS credential store.
- Server-side RBAC on every privileged route; hiding admin UI is never
  treated as access control.
- Rate limiting, generic auth errors, dummy-hash login timing, and bounded
  SSE connections.
- Append-only ledger, audit, and payment-event records enforced in the
  database.
- No seed phrases, private keys, or wallet credentials are ever requested,
  stored, or handled.

## Status

**PARTIAL — local development build, not production-ready.**

Working and tested locally: native + web + admin clients, Rust API, SQLite
database with migrations/backup/restore, auth/sessions/RBAC, catalogue and
credit ledger, security regression suites.

Open blockers, stated plainly:

- Hosted on InfinityFree free subdomain (PHP/MySQL backend); free-hosting
  limits apply (shared hosting, no long-running processes, mail disabled).
- Windows launch (including without WebView2) is unverified on real Windows.
- Firebase and real payment providers are inactive adapter boundaries, not
  live integrations.
- PostgreSQL / multi-instance operation is not implemented or tested.

See [`docs/STATUS.md`](docs/STATUS.md) for per-phase PASS / PARTIAL / BLOCKED.

## Roadmap

- [x] InfinityFree hosting: website + admin + PHP backend, same domain
- [ ] Owned domain (optional upgrade from free subdomain)
- [ ] Windows runtime verification on real hardware
- [ ] PostgreSQL backend with migration and concurrency verification
- [ ] Independent security review before any production launch

## Contributing

Issues and pull requests are welcome. Please keep changes scoped, run the
verify commands above, and never commit secrets, real credentials, or
production data. Security reports: open a private report via GitHub if
available, otherwise an issue without exploit details.

## FAQ

**Is this real USDT?**
No. All USDT and credit values are fictional, educational, and never
redeemable. Run references (`TL-…`) are internal IDs, not transaction
hashes.

**Does it touch a blockchain?**
Local mode never does. Testnet mode in this build is read-only configuration
education; broadcast is unavailable.

**Why a native desktop app instead of a web wrapper?**
The Slint app renders natively with no browser engine, so it does not depend
on WebView2 or Chromium being installed.

**Can I deploy this today?**
Not as a production service — see the blockers under [Status](#status).

## License

All rights reserved. No license is granted for use, copying, modification,
or distribution without written permission from the owner. Bundled fonts and
third-party libraries remain under their own licenses (see package notices).
