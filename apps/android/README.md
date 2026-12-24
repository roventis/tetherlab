# TETHERLAB Android

Rust + Slint Android app, Play Store style design (v0.1.39, owner direction): Material You
dark surfaces, pill search header, pill chips, section headers,
Play Store list rows, pill bottom-nav indicator; same fonts/icons
and teal brand as desktop, phone portrait with bottom navigation
(Overview · USDT · Wallet · History · More).

Connected to the live website API `https://tetherlab.gt.tc/api` through
the desktop crate's shared `ApiClient` (InfinityFree AES challenge
solve, rotating refresh token, announcements). No localhost.

Pages: splash/restoring, **Google-only login** (Continue with Google
via Supabase PKCE in the system browser, `tetherlab://auth-callback`
deep-link return, no embedded WebView, no email/password form;
existing account with the same verified email is linked, session
restores on reopen), overview, USDT compact 2-column product card grid (smooth Flickable scrolling) with 90/180-day
selector + Buy confirm (Pending, in-app balance only — no wallet
address), wallet + credit request, transactions (Deposit history /
USDT history, same-to-same), subscription, notifications, support
messages, more, settings (name, updates, sign out).

Google sign-in needs the v0.1.39 API deployed on the live site
(`/auth/google`); until then it will fail against the live server.
OAuth consent is in Testing mode: only the two configured test
Google accounts can sign in until consent is published.

Known gap: screenshot-upload picker is not in the Android app yet;
the credit-request form says so and points to desktop/support.

## APK

One single universal APK: `TETHERLAB-Android-v0.1.39.apk`
- ABIs: arm64-v8a + x86_64 (armeabi-v7a excluded — Slint's Android
  backend renders with Skia and no Skia prebuilt binary is published
  for armv7)
- minSdk 21 (Android 5.0+), targetSdk 35
- Package `com.roventis.tetherlab`, permissions INTERNET +
  ACCESS_NETWORK_STATE + REQUEST_INSTALL_PACKAGES (in-app update)
- Dev-signed for sideload install (not a Play Store key)

**Dark theme only** (v0.1.31, user direction): no theme toggle on
Android, dark splash/login/all pages, dark window background (no white
flash). Desktop keeps dark/white.

Install: download the APK on the phone, tap it, allow "install unknown
apps" for your browser/file manager if Android asks, tap Install.
Native libs are compressed (`extractNativeLibs=true`) so the APK is
~17MB — v0.1.29 stored libs (36MB) and a truncated download gave
"App not installed as package appears to be invalid" on the owner's
phone; the v0.1.29 bytes themselves verified clean (resources.arsc
stored+aligned, .so stored page-aligned, zipalign/apksigner PASS).
Delete any old APK download first, download v0.1.39 fresh, check the
download finished (~17MB) before tapping Install.


## In-app auto-update (v0.1.39)

On launch (after splash, non-blocking, quiet on failure) and from
Settings → App updates → **Check for updates**, the app checks the
GitHub latest release (`roventis/tetherlab`). A newer version shows a
dark update dialog with version + what's-new summary and
**Update now / Later**. Update now downloads the APK asset with
progress %, verifies SHA-256 against `SHA256SUMS.txt` (fail closed on
mismatch — nothing installable is written before verification), then
opens the Android package installer through a content URI
(`UpdateFileProvider`, `FLAG_GRANT_READ_URI_PERMISSION`).

Android limits, plainly: the user must tap **Install** in the system
installer, and allow "install unknown apps" for TETHERLAB once
(the app opens that Settings screen if needed, then tap
**Install update** again). Silent/background install is not possible
for sideloaded apps. No update = "You're up to date" in Settings;
offline auto-check fails quietly, manual check shows the error.

## Build

Requires JDK 17, Android SDK (build-tools 34, platform 35), NDK r30 (r27 crashes at startup with Slint Skia),
rustup targets `aarch64-linux-android` + `x86_64-linux-android`.

```sh
export JAVA_HOME=... ANDROID_HOME=... ANDROID_NDK_ROOT=...
bash build-apk.sh dist
```

UI evidence screenshots (host software renderer, portrait 412×915):
`cargo run --bin tetherlab-android-evidence -- login 1 out.png`
(screen: splash|login|overview|usdt|buy-confirm|wallet|credit-request|
history-deposit|history-usdt|subscription|notifications|messages|more|
settings|update; dark only, arg kept for compat). All 15 pages:
`docs/screenshots/android-*-dark-v0.1.39.png`.
