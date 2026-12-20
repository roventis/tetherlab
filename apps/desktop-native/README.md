# TETHERLAB Native Desktop (Phase 5B)

Slint 1.19.1 + Rust native desktop. Winit window management, FemtoVG/OpenGL
primary renderer, genuine Slint CPU software-renderer fallback, accessibility
enabled. No WebView2, Chromium, Electron, CEF, WebKit, embedded browser, HTML
engine, local web UI server, Tauri fallback, or embedded React renderer in
this application.

The Tauri desktop in `apps/desktop/` is retained isolated for rollback until
explicit user acceptance of this migration. Web admin and the Rust/Axum API
are unchanged.

## Run

```bash
# API first (separate terminal): npm run dev:api
cd apps/desktop-native
cargo run --release
```

API base defaults to `http://127.0.0.1:8787`; override with
`TETHERLAB_API_URL`. Renderer selection follows Slint:
`SLINT_BACKEND=winit-femtovg` or `SLINT_BACKEND=winit-software`. With no
variable set, Slint tries FemtoVG and falls back to the software renderer.

Sessions (Phase 6C): login/register/Firebase session-sync send
`client_type: "native"` and return a 15-minute access token plus a rotating
refresh token (12-hour absolute session). The access token is held in memory
only; the refresh token is stored through the OS keyring (Windows Credential
Manager on Windows, service `com.roventis.tetherlab`, entry `session-token`).
No token is written to a plaintext file or log, and SSE authenticates with
the `Authorization` header only. Refresh is serialized so concurrent 401s
rotate exactly once; a 401 is retried once after refresh only for GET and
idempotency-key requests. Logout revokes server-side and clears the keyring;
password change/reset revoke all sessions and return to sign-in. The Firebase
refresh token is never stored: the Firebase ID token is exchanged once via
`/auth/session` for a server session, and the legacy `firebase-refresh-token`
keyring entry is cleared on boot/sign-in/sign-out. Migration: a pre-6C
install has an old access token in the `session-token` entry; boot presents
it to `/auth/refresh`, it is rejected and cleared, and the user signs in once
again. Windows runtime/Credential Manager behaviour remains BLOCKED /
unverified on a real Windows machine.

## Safety

USDT and credits are fictional, nonredeemable educational
values. Testnet configuration is read-only; broadcast is unavailable and no
hash/confirmation is fabricated. Crypto subscription payments buy software
access only and require independent signed-webhook verification; the local
provider is a labelled test double with no real receiving address. External
links remain blocked pending a separately approved opener permission.

## Licenses

Slint is used under the Royalty-free License 2.0 route with in-app
`AboutSlint` attribution (see `licenses/Slint-Royalty-free-2.0.txt`).
Bundled fonts are OFL-1.1; license texts are in `licenses/`.

## Development-only surfaces (compile-time gated)

The local-dev-auth badge, the `npm run dev:api` config hint, the
simulate-verified-test-webhook control (and its API method),
`--evidence-auth` (signed-out screenshot state) and forced colour scheme
(`--dark`/`--light`) exist only in debug builds or with the explicit,
default-off `dev-tools` cargo feature. There are no seeded accounts or
fixture data in any build; the app shows only API data or empty states:

```bash
cargo run                      # debug: dev surfaces on, for local testing
cargo run --release            # production: dev surfaces compiled out
cargo run --release --features dev-tools   # isolated local dev testing only
```

A plain release binary does not contain the test-webhook control, so it
cannot approve a test payment. Backend payment
verification is unchanged. There is no local-only support address in the
native app; the support form's local-build note is gated the same way.

## Keyboard and accessibility notes (Phase 5C)

- Every button, nav item, filter chip, checkbox and clickable row is
  Tab-focusable with a visible focus ring, Enter/Space activation, and
  disabled/loading controls are excluded from Tab order.
- Modals (command palette, confirm, credit request, drawer,
  mobile navigation) trap Tab/Shift+Tab among their enabled controls,
  focus a safe first control on open (Cancel for the credit-spending
  confirm), close predictably with Escape (ignored while a request is
  busy), and restore focus to the invoking control on close.
- Command palette: Ctrl+K toggles, ArrowUp/Down/Home/End move the
  selection (wrapping), Enter opens the selected page, Escape closes,
  filtering keeps the selection valid, and the empty state is announced.
  Global shortcuts (Ctrl+K, Ctrl+1/2/3, Ctrl+,) do not fire while typing
  in an unrelated text field or while another modal is open.
- Live regions announce toasts, banners and errors (errors assertively);
  landmarks, list/list-item palette semantics, radio filter chips,
  expanded state on documentation rows, and contextual accessible names
  on repeated row actions are provided. No WCAG conformance is claimed;
  the accent colour and its documented 3.74:1 contrast are unchanged.

Slint 1.19.1 limitations, documented rather than hidden: there is no API
to query/restore the previously focused element and no focus stack, so
invoker restoration is implemented by tracking stable `focus-id`s in a
Slint global (if the invoker no longer exists, focus falls back to the
root scope); there is no `dialog` accessible role, so modals use
`groupbox`/`search` with label/description; Tab containment is not
declarative, so each modal intercepts Tab in `capture-key-pressed` and
cycles its enumerated controls (pure model + tests in
`src/interaction.rs`).
