<div align="center">

# TETHERLAB

### Learn how USDT transfers work — without risking a cent.

F USDT testnet software: a native Windows desktop app for users,
a public landing website showing the software, an admin panel, and one shared backend linked to both — with fictional
local values, read-only testnet configuration, and security treated as a
feature. Live: https://tetherlab.gt.tc (software v0.1.18; website+admin+API
LIVE verified 2026-12-21 02:30 PST — admin Connected, System ok, 6 users,
`/api/health` database_ready:true, config.php/install.lock intact, update
zips in `/DELETE_FILES` for owner manual deletion. Payment wallet not set
yet — admin must set it in admin Settings before credit purchases work).

> **v0.1.50 (2026-12-28, website APK download option):** Landing
> page now has clear **Download for Windows** and **Download
> Android APK** buttons in nav, hero, download section and footer
> (direct latest-release links; stable asset names
> tetherlab-native-windows-x86_64.exe + TETHERLAB-Android.apk,
> both verified HTTP 200). APK 20.8 MB, Android 5.0+ arm64,
> install-confirmation note. Website-only; clients/API unchanged.
> Screenshots website-download-buttons-{desktop,mobile}-v0.1.50.png.
>
> **v0.1.49 (2026-12-28, Add USDT popup redesign + X-only close):**
> Software Add USDT popup redesigned (step pills 1 Pay / 2 Proof /
> 3 Approval, quick amount chips 50/100/500/1000, full-width Submit
> for approval, submit disabled until amount>0 + transaction ID +
> screenshot). Outside/backdrop click does NOT close, Escape does
> NOT close, Cancel button removed — the X button top-right is the
> only close control. Android Add USDT panel same design/logic:
> X button only closes, back press ignored while open, chips/steps,
> submit validation (screenshot picker still desktop/support).
> Logic unchanged: 1 USDT = 1 buying balance, admin wallet from
> server, tx hash + screenshot, balance only after admin approval.
> Screenshots software-add-usdt-{dark,white}-v0.1.49.png (placeholder
> wallet), viewed. Server unchanged, no deploy.
>
> **v0.1.48 (2026-12-28, admin panel Google login — single
> allowlisted Gmail; owner forgot admin id/password):** Admin login
> page now has a primary "Continue with Google" button above the
> email/password fallback. Flow: Supabase Google OAuth PKCE,
> redirect back to https://tetherlab.gt.tc/admin/, code exchanged in
> the browser, Supabase token sent once (memory only) to the new
> POST /auth/admin-google. Server-side (PHP live + Rust parity) the
> verified Google email must equal the ONE allowlisted Gmail
> roventistechnologies@gmail.com (config.php `admin_google_email` /
> ADMIN_GOOGLE_EMAIL may override) AND map to the existing
> super_admin record; any other Google account, unverified email,
> non-Google provider, missing/non-super/suspended record or subject
> mismatch gets 403 `admin_not_allowed`, an audit entry
> (auth.admin_google_denied) and NO session/account creation.
> Success issues the normal admin-browser HttpOnly-cookie session
> (auth.admin_google_login audited). CSP connect-src now allows the
> Supabase origin for the token exchange. Clients unchanged — no
> APK/exe rebuild. Tests: PHP 493/493 (20 new admin-google checks:
> allowed/other/unverified/non-Google/native-client/suspended/
> cookie/audit), Rust API 99/99 (allowlist decision unit tests),
> shared+admin typecheck, admin production build. Screenshot
> docs/screenshots/admin-login-google-v0.1.48.png, viewed. Deploy
> requires Supabase redirect URLs https://tetherlab.gt.tc/admin/
> and https://tetherlab.gt.tc/admin/** allowlisted.
>
> **v0.1.47 (2026-12-28, software copy-link Google login fallback;
> owner: "if the software cant open any browser and it should show
> pop of copy link and user will copy and past it in browser and
> they will login and with there google account and go back to
> software"):** Continue with Google still tries the system browser
> first (rundll32, URL as one argument). If the browser cannot open
> — or the user taps the always-visible "Copy login link instead"
> on the login/waiting screen — a popup shows: 1 Copy login link
> 2 Paste it in any browser 3 Login with Google 4 Come back to
> TETHERLAB (login completes automatically). Big Copy button
> (arboard, already in tree; no new dependency) copies the full
> single-use PKCE authorize URL and changes to "Copied \u2713".
> Loopback listener keeps waiting behind the popup; wait extended
> 5 -> 10 minutes for the manual flow; Cancel stops the listener
> cleanly. URL/code/token never logged or persisted. Dark+white,
> fixed 1024x640, no other design change; Android/server unchanged,
> no deploy. Tests desktop lib 44/44 + bin 9/9 (browser-failure
> popup, copy flag, cancel-clear, 600s timeout, rundll32 regression).
> Exe 14,212,096 bytes unsigned,
> SHA-256 d33f899c64d65f19b9170cebb6f99b615329b2ea6ac84cc13ab8796105dff1cc.
> Screenshots software-login-copy-link-{dark,white}-v0.1.47.png +
> software-copy-link-popup-{dark,white}-v0.1.47.png, viewed.
> Windows launch NOT tested by owner yet.
>
> **v0.1.46 (2026-12-24, Android scroll smoothness; owner: "not able
> to scroll smooth"):** Root-cause check: Slint's Android backend
> already renders with Skia OpenGL (GPU) — the `renderer-software`
> feature in the Android target was dead code in the APK. Removed it,
> made GPU explicit with `renderer-skia-opengl`, and raised release
> `opt-level` from "z" (size) to 2 so layout/text shaping on the CPU
> side of each scroll frame runs faster. No UI/design change.
> APK 20,740,161 bytes (+1.22 MB vs v0.1.45, opt-level tradeoff),
> versionCode 46, arm64-v8a + x86_64, classes.dex present, Skia
> OpenGL symbols verified in .so. Desktop exe rebuilt at v0.1.46
> (version bump only, no desktop change) so auto-update stays in
> step. NOT yet verified on owner's phone — install v0.1.46 and
> confirm scroll feel; if still janky, next step is on-device frame
> profiling.
>
> **v0.1.45 (2026-12-24, Wallet redesign + F USDT network holdings +
> internal Send + proper logo; owner: redesign wallet, credits ->
> USDT, show bought F USDT by network, Send in overview, logo):**
> Display unit is USDT everywhere in app+software (internal credit
> ledger unchanged): Buying balance hero (500 USDT, Add USDT + Send),
> "My F USDT" mini boxes per network bought (TRC20/BEP20/ERC20
> dynamic, amount + orders, derived server-side from completed
> orders adjusted by transfers), recent transfers. Send (Overview
> quick action + Wallet, app+software): receiver TETHERLAB email
> lookup with name check, source F USDT network holding OR Buying
> balance, amount + available, confirm step, idempotent atomic
> transfer, notifications + history both sides, daily cap 100,000,
> no external wallet address, F in-app only. Backend PHP+Rust
> parity: GET /wallet network_holdings, POST /transfers/lookup,
> POST /transfers/send, GET /transfers, transfers table/migration
> 0012, admin user detail transfers + audit. New original CIRCLE vector
> logo (teal gradient circle badge, white T in broken coin ring +
> upward arrow, transparent outside; docs/branding SVG/PNG/ICO/android mipmaps/logo sheet):
> Android launcher+adaptive, exe ICO, app/software header+login,
> landing header/favicon/apple-touch, admin header/favicon.
> NOT uploaded to Google OAuth branding (re-verification trigger).
> Screenshots android-{wallet,send,send-confirm,overview}-dark +
> software-{wallet,send,send-confirm,overview}-{dark,white}
> -v0.1.45.png + docs/branding/logo-sheet.png, viewed.
>
> **v0.1.44 (2026-12-23, USDT mini cards + network selector +
> Overview dedupe; owner: rows still complicated, mini card):**
> ONE global 90/180-day toggle applies to every package (per-card
> selectors, After-balance, chips clutter removed). Android 2-column
> mini cards ~152dp (coin + network pill, amount hero, name, price,
> Buy/Add; insufficient = amber price + "Need N more" + Add ->
> Wallet), 6 packages visible at 393x873. Network selector chips
> under the toggle: All + networks present in the catalogue
> (dynamic from product data, canonical TRC20/BEP20/ERC20 order,
> new admin networks appear automatically), instant client filter,
> live "N packages" count, network empty state. Grid shows ALL
> products scrolling: clients fetch every API page (page_size 100,
> loop until total), no take/limit/pagination cap in rendering.
> Overview dedupe: Add credits removed from balance hero (balance
> only, shorter hero), quick actions Buy USDT / Add credits /
> Subscription / Support (History only in bottom nav + See all).
> Software matches: global toggle + network chips + count, mini
> cards dark+white, search/filter/pagination clutter removed, all
> 6 sample packages fit 1024x640. Buy confirm uses global duration;
> logic/prices unchanged, no wallet address. Screenshots
> android-{usdt,overview}-dark-v0.1.44.png +
> android-usdt-trc20-dark-v0.1.44.png +
> software-usdt-{dark,white}-v0.1.44.png, viewed.
>
> **v0.1.43 (2026-12-23, USDT + Overview redesign after owner rejected
> v0.1.42 screenshots; USDT grid then replaced by full-width rows
> after owner feedback, Overview kept):** Android USDT is a premium
> package list — "Packages" + count, each product one neutral row
> (#1e1f20, subtle border, radius 24): coin tile, amount hero +
> name · network, price + After/Need state right, compact 90d/180d
> segmented pills + Buy pill below. Insufficient balance never shows
> a negative after-value: amber price, "Need N more", outlined
> Add credits routes to Wallet (guarded in Rust too). Header balance
> pill opens Wallet; chips calmer. Overview: duplicate
> pill header removed, greeting row (Google avatar ring, Welcome back
> + name, notifications bell), refined teal-gradient balance hero
> (huge balance, F pill, coin watermark, white Add credits pill),
> 4 circular quick actions (Buy USDT/Add credits/History/Support),
> neutral stat cards, Your activity + See all with clean one-line
> activity rows. Software matches: greeting hierarchy, gradient
> balance hero + Add credits, neutral stat/announcement cards, USDT
> neutral cards with stacked duration selector, Need-more/Add-credits
> state, dark + white. Logic/prices/duration/Buy flow unchanged, no
> wallet address, no per-item gradients/shadows. Screenshots
> android-{overview,usdt}-dark-v0.1.43.png (393x873, 360/430 checked)
> + software-{overview,usdt}-{dark,white}-v0.1.43.png, viewed.
>
> **v0.1.42 (2026-12-23, FULL design overhaul — app every page + software polish):**
> Design system first (spacing 4/8/12/16/24, radius 16/20/24/28,
> Play Store dark surfaces, restrained teal, status tones Pending
> amber / Refunded red / Completed teal). Android: consistent
> PageHeader (title + plain subtitle) and helpful EmptyState with
> action + skeleton rows on every page; carded list rows, soft icon
> tiles, 48dp chips, outlined inputs, danger sign-out; splash ring +
> progress, login trust badges, header bell circle, rounded inset
> banners; overview hero depth + labelled stat cards; History
> segmented Deposits/USDT tabs; Notifications mark-all chip;
> Support chat bubbles (team left, you right) + inline composer;
> More profile hero card; Settings appearance/profile cards; buy
> confirm summary box. Logic/routes/data/back/avatar/scroll
> unchanged, no per-item gradients/shadows. Software dark+white:
> unified radius (cards 16, buttons/inputs 12, banners 14, nav 12),
> rounder page-header tile, friendly empty-state coin. Screenshots:
> all 15 Android pages 393x873 + software 9 pages dark+white
> (docs/screenshots/*-v0.1.42.png), viewed; 360x740 spot-checked.
> Skills: mobile-app-ui-design, mobile-design, mobile-android-design,
> material-design, design-polish, interface-design, design-system,
> ux-designer (design-mobile-apps/Sleek skipped — needs Sleek API key).
>
> **v0.1.41 (2026-12-23, avatar + back + redesign + admin Google):**
> Android Wallet/Subscription/USDT redesigned (Play Store dark, balance
> heroes, 3-step credit request, plan cards with current-plan state,
> compact 2-column USDT grid kept). Scroll: per-item gradients replaced
> with solid fills + rendering-cache hints on rows/cards (software
> renderer), Flickable momentum kept, back-press poll 100ms while
> insets/Google poll stays 400ms. Google profile photo avatar in app
> header/overview/more/settings and software header + Overview profile
> (async download, disk cache, circle crop, initials fallback; only
> https googleusercontent URLs, magic/size checked). Android back now
> walks in-app history (dialog first, previous page, double-back exit
> at Overview, login exits) via MainActivity onBackPressed bridge.
> Admin Google section expanded to everything login scopes provide:
> given/family name, locale, hosted domain, Supabase user ID, providers,
> identity created/last sign-in, Google login count, plus IP/geo/device
> (sanitized identity JSON stored PHP+Rust, migration 0011; never
> tokens/password, no extra scopes). Public /privacy + /terms pages
> added for OAuth production publish. Google login confirmed working
> app+software v0.1.40 by owner 2026-12-23.
>
> **v0.1.40 (2026-12-23, Google login desktop root-cause fix):**
> Desktop opened the authorize URL via `cmd /C start`, which split it
> at the first unquoted `&` — browser got only `?provider=google`,
> no PKCE/redirect, Supabase implicit flow to the landing page.
> Now opened via rundll32 (URL as one argument, regression test).
> Server Google verify: curl-first fetch (shared-hosting
> allow_url_fopen fallback) + distinct error codes
> (`google_verify_unreachable` / `google_token_rejected` /
> `google_identity_rejected` / `google_email_unverified`), client
> shows Supabase PKCE + server error codes (never tokens) so any
> remaining failure is diagnosable from a screenshot. Live probe:
> `/auth/google` dummy token -> 401 (route deployed), publishable
> key accepted by Supabase Auth (no legacy anon key needed).
> Deploy v0.1.40 API package + install v0.1.40 app/software pending.
>
> **v0.1.39 (2026-12-23, smooth scroll + USDT grid + Google PKCE fix):**
> Android pages scroll with native Flickable momentum/fling (one scroll
> surface, no nested scrollers) and drop-shadows removed (software
> renderer repainted blur every frame). USDT products are now a compact
> 2-column card grid — all/most products visible with little scrolling,
> amount/network/90-180/price/balance-after/Buy kept, responsive
> 360-430dp. Google login root cause fixed: v0.1.38 authorize URL used
> lowercase `code_challenge_method=s256` and no `flow_type=pkce`, so
> Supabase ran the implicit flow and redirected with fragment tokens
> to the Site URL instead of `redirect_to?code=`; now exact PKCE URL
> (`flow_type=pkce`, `S256`, encoded allowlisted redirect) with unit
> tests, plus implicit fragment-token fallback parsing (Android deep
> link + desktop loopback hash-forward page). Tokens/callback URLs are
> never logged. Old live API 404 on `/auth/google` now shows "Server
> update pending…" instead of raw "route not found" (app + software).
> Deploy still pending owner Chrome: v0.1.39 API + static packages;
> OAuth Testing = 2 test accounts until published.
>
> **v0.1.38 (2026-12-23, Continue with Google via Supabase — app +
> software Google-only):** Android and desktop login pages now show
> only **Continue with Google** (logo, Welcome, disclaimer/version);
> email/password login+register forms removed from both clients.
> Flow: PKCE authorize in the system browser (no embedded WebView),
> Android returns via `tetherlab://auth-callback` deep link, desktop
> via a temporary `http://localhost:8765/auth-callback` loopback
> listener; code exchanged at Supabase, then `POST /auth/google`
> verifies the Supabase token server-side (Google provider + verified
> email required, client email/name never trusted), links an existing
> account by verified email or creates one with an unusable random
> password hash, and issues the normal TETHERLAB session
> (Remember-me/session restore unchanged, password never stored).
> Backend PHP + Rust parity with `google_subject`, `avatar_url`,
> `google_linked_at`, `last_google_login_at`; admin Users list shows
> Google avatar/badge and user detail shows a Google account section
> (photo, name, email, subject ID, verified, provider, linked date,
> last Google login — Google never provides password/tokens, none
> stored or shown). Admin web login stays email/password; backend
> email/password endpoints stay for admin/existing linked accounts.
> **Limits, plainly:** Google OAuth consent is still in Testing mode,
> so only the two configured test Google accounts can sign in until
> consent is published; and Google login in the released app/software
> will fail against the live site until the v0.1.38 API + admin/static
> hosting packages are deployed to InfinityFree through the owner's
> Chrome (live API is still v0.1.26, no `/auth/google` yet). All 15
> Android pages screenshotted dark in `docs/screenshots/android-*-dark-v0.1.38.png`.
> Tests PHP 408/408, Rust API 93/93, native lib 37/37, Android lib 5/5, admin/shared typecheck PASS.
> Phone + Windows Google sign-in verify pending owner after deploy.
>
> **v0.1.37 (2026-12-23, Android safe-area real fix + USDT product
> cards):** owner Android 16 screenshot still showed the header under
> the clock/5G/battery and bottom nav under the gesture bar —
> `fitsSystemWindows` is ignored under targetSdk 35 edge-to-edge
> enforcement. MainActivity now measures real WindowInsets (status
> bar / cutout / gesture bar / keyboard), passes dp to Rust via JNI,
> and the Slint UI pads itself (polled, clamped, dimen fallback;
> API <30 keeps system insets, no double gap). Responsive on all
> phones: fluid chips, elided header/row text, 44-48dp touch
> targets, verified renders at 360x740 / 393x873 / 430x932 with
> simulated status+gesture bars. USDT page redesigned as product
> CARDS: gradient card, big coin, amount hero, network + F pills,
> 90/180-day selector inside the card, price + balance-after,
> full-width pill Buy. Logic/API/bearer/auto-update unchanged; Buy
> in-app balance only, no wallet address. Skills:
> mobile-app-ui-design, mobile-android-design, mobile-design,
> design-polish, interface-design. Tests android lib 5/5.
> Screenshots android-*-dark-v0.1.37.png viewed. Phone verify
> pending owner.
>
> **v0.1.36 (2026-12-23, Android Play Store style redesign):**
> owner asked for the app designed like Google Play Store. Android
> dark only, Material You surfaces (#131314/#1e1f20/#282a2c, teal
> brand kept): pill search-style header bar with avatar + bell badge,
> large rounded balance banner, pill chips row (Buy USDT/Add
> credits/History), section headers (For you/Your activity/Suggested
> for you), Play Store list rows (rounded-square icon tile, title,
> subtitle/meta, badge pill, value), USDT product rows with pill Buy
> button + 90/180-day chips, More/Settings menu rows with chevrons,
> pill inputs/buttons, bottom nav with pill indicator behind active
> tab. Login centered card kept, pill fields. Logic/API unchanged;
> safe areas, bearer-token fix, auto-update kept; Buy stays in-app
> balance only, no wallet address. Skills: mobile-app-ui-design,
> mobile-android-design, mobile-design, design-polish,
> interface-design. Tests android lib 5/5. Screenshots
> android-*-dark-v0.1.36.png viewed. Phone verify pending owner.
>
> **v0.1.35 (2026-12-23, Android bearer-token fix + safe areas + redesign):**
> owner screenshot: logged in but red "missing bearer token" banner on
> every page, balance 0, header under phone status bar, bottom nav
> under gesture bar. Root cause: Android login/register never called
> `adopt_auth()` (desktop does), so access/refresh tokens from the
> auth response were dropped and every authenticated call went out
> with no Authorization header. Fixed + raw auth errors mapped to
> "Your session expired. Please sign in again." with clean return to
> login; error banner gains Retry. Safe areas: window no longer
> edge-to-edge (fitsSystemWindows, dark status/nav bars), header
> below status bar, bottom nav above gesture bar. Professional
> redesign dark only: gradient balance hero, Buy/Add-credits quick
> actions, skeleton loading, empty states, consistent 16px cards.
>
> **v0.1.34 (2026-12-23, Android crash-on-open fix):** owner reported
> app auto-closing on open (Android 16). Root cause class: Slint's
> Skia prebuilt needs NDK r30+ C++ stdlib — APKs built with NDK r27
> crash at startup (Slint docs). Rebuilt with NDK r30. Startup also
> hardened fail-soft: Slint init first, JNI installer capture after
> init in catch_unwind, auto-update check delayed 5s off the startup
> path, panic=unwind + last-panic.txt crash log, poison-tolerant
> locks. Install over old version, data kept.
>
> **v0.1.33 (2026-12-23, Android in-app auto-update):** Android app
> checks GitHub latest release on launch (quiet on failure) and from
> Settings → App updates → Check for updates. Newer version shows a
> dark update dialog (version + what's new, Update now / Later);
> Update now downloads the APK with progress %, verifies SHA-256
> against SHA256SUMS.txt (fail closed), then opens the Android
> package installer via content URI. Android requires tapping
> Install (and allowing "install unknown apps" once) — silent
> install is not possible. APK includes all previous updates:
> dark-only, centered professional login, package fix
> (classes.dex/targetSdk 35), credit-request redesign, Remember me.
>
> **v0.1.32 (2026-12-23, Request credits redesign):** desktop
> Request credits popup redesigned professional (460px card, coin
> header, balanced credits/You-pay row, wallet card with mono address
> box + Copy/Copied feedback, labelled Transaction ID with Required/
> Added state, click-to-upload screenshot area with preview + Remove,
> aligned Cancel/Submit footer, explicit heights — no tall empty
> boxes; dark + white). Logic unchanged: 1 USDT = 1 credit, tx hash +
> screenshot required, Pending admin approval. Android wallet credit
> request gets the same visual language (dark only; screenshot upload
> still desktop/support on Android, stated in-app).
>
> **v0.1.31 (2026-12-23, Android package fix + centered login):**
> v0.1.29/v0.1.30 still gave "App not installed as package appears to
> be invalid" on the owner's Android 16 iQOO. Root defect found in the
> APK bytes: hand-rolled packaging shipped **no classes.dex** and no
> `android:hasCode="false"`, with the framework `NativeActivity` as
> the launcher. v0.1.31 packages the standard way: real
> `MainActivity extends NativeActivity` compiled to classes.dex
> (javac + d8 + aapt2 + zipalign + apksigner; Gradle project in
> `apps/android/gradle-project` mirrors it), targetSdk 35,
> compileSdk 35, minSdk 21, 16KB-page-aligned native libs. Login and
> register redesigned professional: form card centered in the middle
> of the screen, labelled fields, dark only. Delete old APK download,
> install v0.1.31 fresh. Phone install verify pending.
>
> **v0.1.30 (2026-12-23, Android dark-only + install fix):** Android
> app is now **dark theme only** (no toggle; splash/login/all pages
> dark, dark window background; desktop keeps dark/white). Owner phone
> (iQOO Z3) reported "App not installed as package appears to be
> invalid" for v0.1.29: the v0.1.29 APK bytes verify clean here
> (resources.arsc STORED + 4-byte aligned, native .so STORED +
> page-aligned, zipalign -c PASS, apksigner v1+v2+v3 PASS, GitHub
> asset digest = local SHA) — no structural defect found; the 36MB
> stored-lib APK most likely downloaded truncated/corrupt on the
> phone. v0.1.30 hardens packaging: native libs compressed with
> `extractNativeLibs=true` (APK ~17MB, half the download), ELF
> 16KB-page alignment, explicit extractNativeLibs, adaptive icon,
> dark AppTheme. Delete the old download, download v0.1.30 fresh,
> confirm ~17MB complete, then Install. Desktop exe bumped in same
> release for auto-update.
>
> **v0.1.29 (2026-12-22, Android app + software):** TETHERLAB Android
> app in Rust + Slint (`apps/android`), same theme/style/design tokens,
> fonts and icons as the desktop software, layout adapted to phone
> portrait with bottom navigation. Pages: splash/restoring, login +
> register + Remember me, overview, USDT 90/180 cards + Buy confirm
> (Pending, no wallet address), wallet/credit request, transactions
> (Deposit/USDT same-to-same tabs), subscription, notifications,
> support messages, settings. Connected to the live website API
> https://tetherlab.gt.tc/api (same ApiClient incl. InfinityFree AES
> challenge solve + refresh rotation). ONE universal APK
> `TETHERLAB-Android-v0.1.29.apk` (arm64-v8a + x86_64, minSdk 21 =
> Android 5.0+, dev-signed for sideload install; armeabi-v7a not
> included — no Skia prebuilt for armv7). Desktop exe in the same
> release so auto-update keeps working. Screenshot-upload picker is
> not in the Android app yet (credit request tells the user to use
> desktop/support). Emulator/device test NOT done (no KVM in build VM);
> rendered UI evidence screenshots in docs/screenshots/android-*.
>
> **v0.1.28 (2026-12-22, software only):** "Remember me" checkbox on the
> login page (and register), default ON. Checked: email is remembered on
> this PC and prefilled next open, and the session stays signed in across
> close/reopen. Unchecked: saved email is cleared and the session is not
> persisted — sign in again next open. Password is never stored anywhere;
> email lives in a local pref file, the refresh token stays in Windows
> Credential Manager. Sign out keeps the remembered email prefilled.
> GitHub gallery refreshed to current UI (login/splash/overview/USDT/
> rail/transactions/settings/admin), stale screenshots removed from the
> README. Tests native lib 35/35 + first-click PASS.
>
> **v0.1.26 (2026-12-21, API only — deploy
> tetherlab-api-v0.1.26.zip to /htdocs/api, no static/software change):**
> live admin/software login 500 fixed. Root cause: device-schema DDL
> (CREATE TABLE) ran inside the login/register transaction; MySQL
> implicitly commits on DDL, so PDO commit threw "no active
> transaction" after the password verified — correct passwords 500'd
> ("could not be completed"), wrong ones still 401'd, since v0.1.19.
> Schema ensure now runs before the transaction and tl_tx commit is
> guarded. Reproduced + verified on local MariaDB (correct login 200 +
> cookie, wrong 401, register 200, suspended 403); PHP 384/384.
>
> **v0.1.27 (2026-12-21, software only):** login-page "Cannot reach
> the TETHERLAB server" hardened — that banner is the boot
> GET /config/public transport failure (parse/HTTP errors show
> differently); boot now retries config 4x with backoff, GET transport
> failures retry once with challenge cookie cleared, challenge
> re-solves up to 3 attempts, error shows failure class
> (timeout/connection failed/redirects/interrupted), duplicated
> reload hint removed, and a real Reload button added (none existed).
> Startup splash: booting defaults true, "Restoring your session…"
> logo splash shows until config+session restore finish — no login
> form flash on reopen. Native lib tests 34/34. Screenshots
> software-splash-white/dark-v0.1.27.png.
>
> **v0.1.25 (2026-12-21, software+website/admin+backend; folds in the
> v0.1.24 login error-message fix — deploy v0.1.25 only):** every product
> has 90-day and 180-day options, each with its own credit price set per
> product in admin Add/Edit Product (existing products: current price
> becomes 90-day, 180-day starts equal until admin edits); software cards
> have a 90/180 selector, Buy confirm shows duration+price+balance after,
> order/history/admin Orders show duration, server picks the price.
> Admin (and desktop web) login fixed for browser-saved password autofill:
> real form, stable name/id, autocomplete username/current-password,
> submit reads FormData so autofilled values are never lost. Software
> header: single-letter F removed, Messages icon aligned with
> theme/minimize/close; expanding side panel overlays content instead of
> pushing/clipping it; Transactions top-right blue "LOCAL · fictional"
> chip removed. Tests PHP 382/382, Rust API 92/92, native + first-click,
> admin/desktop typecheck+build. Deploy static+api v0.1.25 zips via owner
> browser, never config/lock.
>
> **v0.1.24 (2026-12-21, website/admin only, software stays v0.1.23):** admin sign-in errors fixed — rate-limit (429) and server errors no longer show as "check your credentials"; only a real 401 does. Deploy tetherlab-static-v0.1.24.zip to /htdocs via owner browser (api zip unchanged code). Admin login itself verified locally (PHP 346/346 incl. super-admin login).
>
> **v0.1.23 (2026-12-21):** Deposit/USDT history same-to-same shared layout; Overview Activity removed, Volume→USDT; products small cards grid with USDT + Tron/Ethereum/BNB icons, Start→Buy confirm (price/credits/balance, in-app only, no external wallet), Pending order in history + admin user Orders (Complete/Reject-refund); box grids for Settings (fits 1024×640), Subscription, Notifications, Wallet, Networks, Payments, Support; header Messages icon redesigned; admin typing focus-jump fixed (dialog mount-only focus, verified multi-digit typing stays put). Tests PHP 346/346, Rust API 86/86.
>
> **v0.1.22 (2026-12-21):** Software: permanent left icon-only rail
> (symbols only), bottom arrow expands/slides to show names, collapse
> back; hamburger removed from header; Deposit History removed from
> rail; Overview Network breakdown + Recent runs removed; Transactions
> page only two options (left Deposit history, right USDT history);
> live announcements polling banner/toast. Admin/website: live
> announcements create/edit/enable/disable/schedule (start/end),
> public endpoint, landing banner when active. Admin Products search
> internal error fixed (portable `ESCAPE '!'`). Tests: PHP 327/327,
> Rust API 83/83, native first-click PASS.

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

All software screenshots are the current UI at 1024×640, white and dark.

| Login — Continue with Google only (white) | Login — Continue with Google only (dark) |
| --- | --- |
| ![Google-only login, white](docs/screenshots/software-login-google-white-v0.1.38.png) | ![Google-only login, dark](docs/screenshots/software-login-google-dark-v0.1.38.png) |
| ![Copy-link popup, white](docs/screenshots/software-copy-link-popup-white-v0.1.47.png) | ![Copy-link popup, dark](docs/screenshots/software-copy-link-popup-dark-v0.1.47.png) |

| Restoring-session splash (white) | Restoring-session splash (dark) |
| --- | --- |
| ![Splash, white](docs/screenshots/software-splash-white-v0.1.27.png) | ![Splash, dark](docs/screenshots/software-splash-dark-v0.1.27.png) |

| Overview (white) | Overview (dark) |
| --- | --- |
| ![Overview, white](docs/screenshots/software-overview-white-v0.1.28.png) | ![Overview, dark](docs/screenshots/software-overview-dark-v0.1.28.png) |

| USDT — 90/180-day prices (white) | USDT — 90/180-day prices (dark) |
| --- | --- |
| ![USDT duration prices, white](docs/screenshots/software-usdt-duration-white-v0.1.25.png) | ![USDT duration prices, dark](docs/screenshots/software-usdt-duration-dark-v0.1.25.png) |
| ![Buy confirm, 180 days](docs/screenshots/software-buy-confirm-duration-v0.1.25.png) | ![Admin — Add product, 90/180-day prices](docs/screenshots/admin-add-product-duration-v0.1.25.png) |

| Side rail expanded, overlay (white) | Side rail expanded, overlay (dark) |
| --- | --- |
| ![Rail expanded overlay, white](docs/screenshots/software-rail-expanded-white-v0.1.28.png) | ![Rail expanded overlay, dark](docs/screenshots/software-rail-expanded-dark-v0.1.28.png) |

| Transactions (white) | Transactions (dark) |
| --- | --- |
| ![Transactions, white](docs/screenshots/software-transactions-white-v0.1.25.png) | ![Transactions, dark](docs/screenshots/software-transactions-dark-v0.1.25.png) |

| Settings — compact boxes (white) | Settings — compact boxes (dark) |
| --- | --- |
| ![Settings boxes, white](docs/screenshots/software-settings-white-v0.1.23.png) | ![Settings boxes, dark](docs/screenshots/software-settings-dark-v0.1.23.png) |

Android v0.1.39: USDT 2-column grid (360dp) + Google-only login:

| ![Android USDT grid](docs/screenshots/android-usdt-grid-dark-v0.1.39.png) | ![Android Google login](docs/screenshots/android-login-google-dark-v0.1.39.png) |

Android + software v0.1.43 USDT + Overview redesign (dark; software also white):

| ![Android overview v0.1.43](docs/screenshots/android-overview-dark-v0.1.43.png) | ![Android USDT v0.1.43](docs/screenshots/android-usdt-dark-v0.1.43.png) |
| ![Android wallet v0.1.42](docs/screenshots/android-wallet-dark-v0.1.42.png) | ![Android history v0.1.42](docs/screenshots/android-history-usdt-dark-v0.1.42.png) |
| ![Android support v0.1.42](docs/screenshots/android-messages-dark-v0.1.42.png) | ![Android more v0.1.42](docs/screenshots/android-more-dark-v0.1.42.png) |
| ![Software overview dark v0.1.43](docs/screenshots/software-overview-dark-v0.1.43.png) | ![Software overview white v0.1.43](docs/screenshots/software-overview-white-v0.1.43.png) |
| ![Software USDT dark v0.1.43](docs/screenshots/software-usdt-dark-v0.1.43.png) | ![Software USDT white v0.1.43](docs/screenshots/software-usdt-white-v0.1.43.png) |
| ![Android overview avatar v0.1.41](docs/screenshots/android-overview-dark-v0.1.41.png) | ![Android wallet v0.1.41](docs/screenshots/android-wallet-dark-v0.1.41.png) |
| ![Android subscription v0.1.41](docs/screenshots/android-subscription-dark-v0.1.41.png) | ![Android USDT v0.1.41](docs/screenshots/android-usdt-dark-v0.1.41.png) |
| ![Software overview avatar v0.1.41](docs/screenshots/software-overview-avatar-dark-v0.1.41.png) | ![Admin Google account sample v0.1.41](docs/screenshots/admin-google-account-v0.1.41.png) |
|---|---|

Android A-to-Z (v0.1.38, dark only, every page):

| Splash | Login — Google only | Overview |
| --- | --- | --- |
| ![Android splash](docs/screenshots/android-splash-dark-v0.1.38.png) | ![Android Google-only login](docs/screenshots/android-login-google-dark-v0.1.38.png) | ![Android overview](docs/screenshots/android-overview-dark-v0.1.38.png) |

| USDT product cards | Buy confirm | Wallet |
| --- | --- | --- |
| ![Android USDT cards](docs/screenshots/android-usdt-cards-dark-v0.1.38.png) | ![Android buy confirm](docs/screenshots/android-buy-confirm-dark-v0.1.38.png) | ![Android wallet](docs/screenshots/android-wallet-dark-v0.1.38.png) |

| Credit request | History — Deposit | History — USDT |
| --- | --- | --- |
| ![Android credit request](docs/screenshots/android-credit-request-dark-v0.1.38.png) | ![Android deposit history](docs/screenshots/android-history-deposit-dark-v0.1.38.png) | ![Android USDT history](docs/screenshots/android-history-usdt-dark-v0.1.38.png) |

| Subscription | Notifications | Support messages |
| --- | --- | --- |
| ![Android subscription](docs/screenshots/android-subscription-dark-v0.1.38.png) | ![Android notifications](docs/screenshots/android-notifications-dark-v0.1.38.png) | ![Android support messages](docs/screenshots/android-support-messages-dark-v0.1.38.png) |

| More | Settings | Update dialog |
| --- | --- | --- |
| ![Android more](docs/screenshots/android-more-dark-v0.1.38.png) | ![Android settings](docs/screenshots/android-settings-dark-v0.1.38.png) | ![Android update dialog](docs/screenshots/android-update-dialog-dark-v0.1.38.png) |

| Request credits popup (white) | Request credits popup (dark) |
| --- | --- |
| ![Request credits, white](docs/screenshots/software-credit-request-white-v0.1.32.png) | ![Request credits, dark](docs/screenshots/software-credit-request-dark-v0.1.32.png) |

| Website — public landing (features / download, no admin, no user login) |
| --- |
| ![Website landing page](docs/screenshots/website-landing-v0.1.21.png) |

## Features

| Area | What you get |
| --- | --- |
| **Native desktop** | Slint 1.19.1 + Rust, Winit, FemtoVG/OpenGL with CPU software fallback. No WebView2, Chromium, Electron, or WebKit. 9 panel options (Overview, USDT, Wallet, Subscription, Transactions, Deposit History, Notifications, Settings, Help and Support; Networks removed from panel/palette v0.1.20, route internal only) with vector icons, no Documentation/Crypto Payments in panel, no repeated footer block, keyboard-only focus ring (no click mark), fixed 1024×640 mini window, rounded borderless frame, dark/white theme toggle (default white, saved locally), Google-only opening page (Continue with Google via Supabase, system browser + localhost callback, no WebView), bundled fonts. Premium 3D/motion same-to-same as website: mouse-follow tilt/parallax login card, parallax glow orbs + pointer spotlight, animated coin flip-in, stat-card hover lift/tilt/spotlight, button hover/press scale, staggered card entrance, page fade/scale transition, drawer slide-in — interaction/entrance only, no perpetual animation, idle redraw zero. |
| **Website (public landing)** | https://tetherlab.gt.tc root shows the software — features, screenshots, download. Premium 3D/motion redesign (mouse-tilt hero, spinning 3D coin, canvas network, magnetic buttons, bento cards). v0.1.18 website+admin+API LIVE verified 2026-12-21 02:30 PST: title "F USDT", no former E-word anywhere, Download buttons direct-download the latest exe (no GitHub page), copy protection on, `/admin/` Connected to API, System ok, 6 users, `/api/health` database_ready:true, config.php/install.lock intact, update zips in `/DELETE_FILES`. Payment wallet not set yet — admin must set it in Settings. No admin panel and no user register/login on the public page; admin is at `/admin/` only, users sign in with Google only in the native software/app (v0.1.38; live after API deploy). |
| **Admin platform** | 10 routes: dashboard, products, users, credits, payments, subscriptions, messages, content, system, audit log. Permanent dark theme only (no toggle; admin was light-only before v0.1.20). Subscriptions: create/edit/delete/disable plans (price USDT/credits, duration, features, credits included, popular, active), user subscriptions search/filter/export, assign/extend/cancel. Messages inbox: threads, reply, unread, user IP/device/geo. Software: Subscription page (current plan/expiry, plans from server, buy/upgrade with credits atomically, history; no fake payment — credits only from balance/admin-approved purchase), header message icon + chat panel with support (polling, unread badge), compact professional USDT page. Overview unchanged (Recent + Network breakdown kept). Advanced panel (v0.1.19): page stays fixed, only lists scroll internally (sticky headers, compact rows); dashboard stats/charts (users, credits issued, pending requests, approved USDT revenue, 7-day signups); global search Ctrl+K, notifications center, keyboard shortcuts (Alt+1…8, ?), CSV export (users/credit requests/audit), bulk select users (export/notify/delete plain only), filters/sort/pagination on users/credits/audit. Admin sees user registration/last-login/last-seen IP, approximate country/state/city from IP geo (cached, unknown = —, no GPS), and device info sent by software on register/login (OS/version, device name, app version, CPU/arch, RAM, screen, timezone/language — no serials/MAC/fingerprinting) with IP/device history. User detail A-to-Z tabs: profile, credits, IP & geo, device/system, sessions, activity, transfers, payments, credit requests, notifications — everything stored except password/hash/token/secrets. Remote catalogue, pricing, announcements, feature flags — no desktop release needed. Plain `user` accounts can be deleted (simple Delete/Cancel confirm, audit-logged); admin/super-admin accounts can never be deleted. Credit purchases (v0.1.18): 1 USDT = 1 credit; admin sets payment wallet address + network in Settings (empty = purchases unavailable, never hardcoded); software popup shows wallet + copy, user pays externally and submits required tx hash + payment screenshot (private storage, admin-only view, duplicate tx hash blocked); admin sees user/credits/USDT/wallet/network/tx hash + explorer link/screenshot/date/status and manually Approves (atomic credits + ledger + notification), Rejects with reason, or keeps Pending. Warning in admin: verify payment received in wallet before approving — screenshots can be faked. |
| **Rust API** | Axum 0.8 authoritative backend. Every balance change is server-side, atomic, and idempotent. |
| **Database** | Relational SQLite (WAL) with versioned migrations, constraints, append-only ledger/audit, backup/restore, and a checksum-gated legacy importer. |
| **Auth & sessions** | Argon2id passwords, 15-minute access tokens, opaque rotating refresh tokens with reuse detection, logout/logout-all, password reset tokens, server-side RBAC. |
| **Networks** | TRC20 (TRON), ERC20 (Ethereum), BEP20 (BNB Smart Chain) — six configurable packages, fetched live from the server catalogue. |
| **Auto-update** | Desktop app checks GitHub releases on startup with visible status on the login page (Check for updates) and from Settings → Software update. Install is one click, user-approved only: asset + `SHA256SUMS.txt` downloaded over HTTPS from GitHub hosts, SHA-256 verified fail-closed, exe self-replaced with rollback, restart to finish. |
| **Payments** | Provider-adapter architecture with HMAC webhook verification and a labelled local test double. Paid access requires independent verification; manual approval cannot grant it. |

## Architecture

```mermaid
flowchart LR
    subgraph Clients
        N["Native desktop<br/>Slint + Rust"]
        A["Admin panel (website)<br/>React + TypeScript"]
    end
    API["Shared backend<br/>PHP/MySQL live · Rust/Axum local"]
    DB[("MySQL live · SQLite local")]
    N -->|HTTPS JSON + SSE| API
    A -->|HTTPS JSON + SSE| API
    API --> DB
```

User accounts live in the native software; the website root is a public
landing page and administrator access is at `/admin/` only. Both attach to the same backend on the website server. Clients
never modify balances directly; the API validates, transacts, and audits
every credit and run operation.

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
(3 networks and settings only; products/plans start empty, admin creates them) — no accounts, balances,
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
apps/android/          Slint + Rust Android app (single universal APK, build-apk.sh)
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

- Website: https://tetherlab.gt.tc — public landing page (software
  features, screenshots, download; no admin, no user register/login on
  the web — users register and sign in only in the native software).
  Landing v2 3D + admin delete-users/detail + API-status flap fix
  deployed and LIVE-verified 2026-12-20 23:42 PST (root = landing v2,
  landing.css/js load, /admin/ = Connected to API steady, /api/health
  database_ready:true; api/ untouched). Cleanup done 2026-12-20
  23:48 PST: 27 unwanted files (5 old zips, 16 old root assets, 6 old
  admin assets) moved to `/DELETE_FILES` at the account root, outside
  htdocs, for owner manual deletion; site/admin/health verified after.
  Landing copy protection (no text selection/image drag, context menu /
  copy / cut blocked) + Download buttons direct-download the latest exe
  asset (no GitHub page) LIVE verified 2026-12-20 23:55 PST
  https://tetherlab.gt.tc — all 3 download links point to the exact
  direct exe asset, /admin/ Connected to API, /api/health ok; update zip
  moved to `/DELETE_FILES` for owner manual deletion.
  F v0.1.17 website+API LIVE verified 2026-12-21 00:22 PST
  https://tetherlab.gt.tc — title "F USDT", no former E-word, direct
  download, copy protection, /admin/ Connected to API, /api/health ok;
  update zips in `/DELETE_FILES` for owner manual deletion.
  v0.1.18 website+admin+API LIVE verified 2026-12-21 02:30 PST
  https://tetherlab.gt.tc — admin Connected, System ok, 6 users,
  /api/health database_ready:true, config.php/install.lock intact,
  update zips in `/DELETE_FILES` for owner manual deletion. Payment
  wallet not set yet — admin must set it in admin Settings.
- Admin panel: https://tetherlab.gt.tc/admin/ (direct URL only)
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
The installer creates tables, creates network/settings configuration only (3 networks,
settings — no demo data, products/plans empty), writes protected `config.php`,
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

**PARTIAL — live at https://tetherlab.gt.tc, not production-ready. v0.1.18.**

Working: native software connected to the live server (register/login
verified on real Windows), admin at /admin/, PHP/MySQL backend linked to
both; v0.1.18 website+admin+API LIVE verified 2026-12-21 02:30 PST
(admin Connected, System ok, 6 users, /api/health database_ready:true,
config.php/install.lock intact, zips in `/DELETE_FILES`; payment wallet
not set yet — admin must set it in Settings), dark/white toggle,
auto-update via GitHub releases, Rust API + SQLite for local development.

Open blockers, stated plainly:

- Hosted on InfinityFree free subdomain (PHP/MySQL backend); free-hosting
  limits apply (shared hosting, no long-running processes, mail disabled).
- Windows launch + live-server connection verified by owner; exe is unsigned (SmartScreen prompt expected); WebView2-absent launch still unproven.
- Firebase and real payment providers are inactive adapter boundaries, not
  live integrations.
- PostgreSQL / multi-instance operation is not implemented or tested.

See [`docs/STATUS.md`](docs/STATUS.md) for per-phase PASS / PARTIAL / BLOCKED.

## Roadmap

- [x] InfinityFree hosting: website + admin + PHP backend, same domain
- [ ] Owned domain (optional upgrade from free subdomain)
- [x] Windows launch + live connection verified by owner (unsigned exe; WebView2-absent unproven)
- [ ] PostgreSQL backend with migration and concurrency verification
- [ ] Independent security review before any production launch

## Contributing

Issues and pull requests are welcome. Please keep changes scoped, run the
verify commands above, and never commit secrets, real credentials, or
production data. Security reports: open a private report via GitHub if
available, otherwise an issue without exploit details.

## FAQ

**Is this real USDT?**
No. All USDT and credit values are fictional, F, and never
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
