# TETHERLAB Android

Rust + Slint Android app, same theme/style/design as the desktop
software (`apps/desktop-native`): same design tokens, fonts and icons,
layout adapted to phone portrait with bottom navigation
(Overview · USDT · Wallet · History · More).

Connected to the live website API `https://tetherlab.gt.tc/api` through
the desktop crate's shared `ApiClient` (InfinityFree AES challenge
solve, rotating refresh token, announcements). No localhost.

Pages: splash/restoring, login + register + Remember me (email only,
password never stored), overview, USDT product cards with 90/180-day
selector + Buy confirm (Pending, in-app balance only — no wallet
address), wallet + credit request, transactions (Deposit history /
USDT history, same-to-same), subscription, notifications, support
messages, settings (name, password, sign out).

Known gap: screenshot-upload picker is not in the Android app yet;
the credit-request form says so and points to desktop/support.

## APK

One single universal APK: `TETHERLAB-Android-v0.1.30.apk`
- ABIs: arm64-v8a + x86_64 (armeabi-v7a excluded — Slint's Android
  backend renders with Skia and no Skia prebuilt binary is published
  for armv7)
- minSdk 21 (Android 5.0+), targetSdk 34
- Package `com.roventis.tetherlab`, permissions INTERNET +
  ACCESS_NETWORK_STATE only
- Dev-signed for sideload install (not a Play Store key)

**Dark theme only** (v0.1.30, user direction): no theme toggle on
Android, dark splash/login/all pages, dark window background (no white
flash). Desktop keeps dark/white.

Install: download the APK on the phone, tap it, allow "install unknown
apps" for your browser/file manager if Android asks, tap Install.
Native libs are compressed (`extractNativeLibs=true`) so the APK is
~17MB — v0.1.29 stored libs (36MB) and a truncated download gave
"App not installed as package appears to be invalid" on the owner's
phone; the v0.1.29 bytes themselves verified clean (resources.arsc
stored+aligned, .so stored page-aligned, zipalign/apksigner PASS).
Delete any old APK download first, download v0.1.30 fresh, check the
download finished (~17MB) before tapping Install.

## Build

Requires JDK 17, Android SDK (build-tools 34, platform 34), NDK r27,
rustup targets `aarch64-linux-android` + `x86_64-linux-android`.

```sh
export JAVA_HOME=... ANDROID_HOME=... ANDROID_NDK_ROOT=...
bash build-apk.sh dist
```

UI evidence screenshots (host software renderer, portrait 412×915):
`cargo run --bin tetherlab-android-evidence -- login 1 out.png`
(screen: splash|login|overview|usdt; dark only, arg kept for compat).
