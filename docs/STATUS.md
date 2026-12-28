# TETHERLAB — Status

Updated: 2026-12-28 — **v0.1.49 Add USDT popup redesign + X-only close (backdrop/Escape/back do not close, Cancel removed, full-width Submit, chips 50/100/500/1000, steps Pay/Proof/Approval, submit validation; Android same, screenshot picker still missing; server unchanged)**; v0.1.48 admin Google login (single allowlisted Gmail roventistechnologies@gmail.com only, server-enforced PHP+Rust, POST /auth/admin-google, other/unverified/non-Google/suspended 403 admin_not_allowed + audit, no account creation, normal admin cookie session, email/password fallback kept, CSP supabase connect-src; PHP 493/493, Rust 99/99, admin build+typecheck, screenshot viewed; clients unchanged no APK/exe; Supabase redirect https://tetherlab.gt.tc/admin/ + /admin/** must be allowlisted)**; v0.1.47 software copy-link Google login fallback (browser-open failure or "Copy login link instead" -> popup with steps + Copy login link/Copied, paste in any browser, Google login, return to software auto-completes via loopback; 10-min wait, Cancel stops listener, arboard no new dep, URL never logged; lib 44/44 bin 9/9; exe 14,212,096 B unsigned SHA-256 d33f899c…f1cc; Android/server unchanged, no deploy, Windows owner-test pending); v0.1.46 Android scroll smoothness (Skia OpenGL GPU was already the Android renderer; removed dead renderer-software feature, explicit renderer-skia-opengl, opt-level z->2; APK 20.74 MB versionCode 46; desktop version-bump rebuild only; owner phone scroll verification pending); v0.1.45 Wallet redesign + credits display renamed USDT (Buying balance) + My F USDT network holding boxes (completed orders by network adjusted by transfers) + internal Send by email (holding or buying-balance source, lookup/confirm/idempotent/atomic, daily cap, notifications/history, PHP+Rust parity, admin transfers) + original CIRCLE vector logo everywhere (launcher/adaptive/exe ICO/headers/favicons; NOT Google OAuth branding); v0.1.44 USDT mini cards + global 90/180 toggle + dynamic network selector (All/TRC20/BEP20/ERC20 from product data, count, empty state, fetch-all-pages no cap) + Overview dedupe (hero balance-only, quick actions Buy/Add/Subscription/Support); v0.1.43 USDT + Overview redesign (owner rejected v0.1.42 screenshots; full-width package rows, Need-more/Add-credits, greeting/hero/quick-actions/activity, software dark+white match, logic unchanged); v0.1.42 FULL design overhaul app every page + software polish (logic unchanged, screenshots all pages viewed); v0.1.41 avatar/back/redesign/admin-Google/privacy+terms (deploy pending owner Chrome; Google login owner-confirmed working app+software v0.1.40); v0.1.40 Google desktop cmd-& root-cause fix + verify error codes (API deploy + client install pending); v0.1.39 smooth scroll + USDT 2-col grid + Google PKCE fix (deploy pending owner Chrome); v0.1.38 Continue with Google via Supabase (app+software Google-only, admin Google info; API/admin deploy pending owner Chrome, OAuth Testing = 2 test accounts only); v0.1.37 Android safe-area WindowInsets fix + USDT product cards; v0.1.36 Android Play Store style redesign; v0.1.35 Android bearer-token fix + safe areas + redesign; v0.1.34 Android crash-on-open fix; v0.1.33 Android in-app auto-update; v0.1.32 Request credits popup redesign (desktop dark+white + Android dark); v0.1.31 Android package fix + centered login; v0.1.25 website/admin + v0.1.26 API LIVE. PARTIAL / not production-ready.**
> v0.1.39 (2026-12-23): Android smooth scroll (Flickable momentum, single scroll surface, drop-shadows removed for software-renderer frame cost), USDT compact 2-column product grid (less scroll, all/most visible 360-430dp). Google PKCE root cause: lowercase s256 + missing flow_type=pkce -> Supabase implicit flow, fragment tokens to Site URL, desktop never logged in; fixed exact authorize URL + tests, implicit fragment fallback (deep link + loopback hash-forward POST), /auth/google auth-exempt, 404 route-not-found mapped to Server update pending in app+software, tokens/callbacks never logged. Deploy v0.1.39 api+static packages pending owner Chrome; OAuth Testing 2 accounts.
> v0.1.38 (2026-12-23): Google login via Supabase, Google-only clients. Android + desktop login = logo/Welcome/Continue with Google/disclaimer/version only (email/password forms removed; backend endpoints + admin web login unchanged, existing users link by verified email). PKCE system-browser flow, no WebView: Android `tetherlab://auth-callback` deep link (singleTop MainActivity forwards code to Rust), desktop temporary 127.0.0.1:8765 loopback listener (5-min timeout, success page, port-busy human error). Shared client exchanges code at Supabase `/auth/v1/token?grant_type=pkce`, then POST `/auth/google`; PHP+Rust verify Supabase token server-side via `/auth/v1/user`, require Google provider + verified email, resolve by google_subject -> link by verified email (password/provider preserved) -> create (random unusable password hash, wallet 0); different subject same email 409, suspended 403, rate limit IP+token-hash, device/IP/geo + audit auth.google_login/link/register, normal access+refresh session, Remember-me/session restore kept, Supabase token used once never stored, client secret only in Supabase. Schema PHP+Rust: google_subject (unique), avatar_url, google_linked_at, last_google_login_at (PHP DDL before transaction; Rust migration 0010). Admin: Users list Google avatar+badge, user detail Google section (photo/name/email/subject/verified/provider/linked/last Google login; never password/tokens), admin CSP allows *.googleusercontent.com avatars. Android Settings change-password removed (Google account note). Screenshots: all 15 Android pages dark android-*-dark-v0.1.38.png + desktop Google login white/dark, viewed. Tests PHP 408/408 (mock Supabase: bad/unverified/non-Google 401, create/link/conflict/suspended/admin Google fields/no password leak), Rust API 93/93, native lib 37/37 (PKCE/callback), Android lib 5/5, shared+admin typecheck PASS. LIMITS: OAuth consent Testing — only brizail.praju + roventistechnologies test accounts until published; live API still v0.1.26 so released app/software Google login FAILS until v0.1.38 API + admin/static packages deployed via owner Chrome (packages prepared, not deployed by agent); phone/Windows Google sign-in NOT verified yet.
> v0.1.37 (2026-12-23): owner Android 16 screenshot: header still under status bar (clock over logo, 5G/battery over avatar, bell clipped), gesture bar over nav labels; real data OK (500 credits). Root cause: fitsSystemWindows ignored under targetSdk 35 edge-to-edge enforcement (Android 15/16). Fix: MainActivity OnApplyWindowInsetsListener (systemBars|displayCutout|ime) -> dp statics -> JNI poll in Rust (400ms, change-only, clamped) -> Slint safe-top/safe-bottom padding on header spacer, bottom nav, login/register/splash; dimen fallback pre-dispatch; API<30 padding 0 (system insets, no double gap); dex verified contains listener + getSafeTopDp/Bottom. Responsive all phones: stretch chips, elide header/rows, chip 44dp/checkrow 48dp/bell 48dp targets; renders viewed 360x740/393x873/430x932 with simulated status+gesture bars, clearance proven. USDT product CARDS: gradient, coin 54, amount hero, network+F pills, in-card 90/180 selector, price + balance-after, full-width Buy pill, skeleton/empty states. Buy logic unchanged, no wallet address. Skills mobile-app-ui-design, mobile-android-design, mobile-design, design-polish, interface-design. Tests android lib 5/5, APK apksigner/zipalign PASS versionCode 37. Phone verify pending owner.
> v0.1.36 (2026-12-23): Android redesign like Google Play Store (owner picked design over publishing). Dark only, Material You surfaces #131314/#1e1f20/#282a2c, teal kept: pill search header + avatar + bell badge, rounded balance banner, pill chips, section headers, Play list rows (rounded-square tile/title/subtitle/badge pill/value), USDT rows pill Buy + 90/180 chips, More menu rows chevrons, pill inputs/buttons, bottom nav pill indicator. Login centered kept. Logic/API/safe areas/bearer fix/auto-update unchanged, no Buy wallet address. Skills mobile-app-ui-design, mobile-android-design, mobile-design, design-polish, interface-design. Tests android lib 5/5, screenshots android-*-dark-v0.1.36.png viewed (login/overview/usdt/wallet/transactions/more/settings). Phone verify pending owner.
> v0.1.35 (2026-12-23): Android "missing bearer token" on every page root-caused: auth_submit never called api.adopt_auth(&auth) after login/register (desktop app.rs does), so tokens dropped, authenticated calls sent no Authorization header, server 401 missing bearer token, balance 0. Fix adopt_auth + friendly_error mapping (raw auth text never shown, session-expired -> clean login) + Retry in error banner. Safe areas: MainActivity fitsSystemWindows(true) + dark status/nav bar colours (targetSdk35 edge-to-edge put header under clock, nav under gesture bar). Redesign dark only (skills: mobile-app-ui-design, mobile-android-design, mobile-design, design-polish, interface-design; design-mobile-apps needs Sleek API key, not used): gradient balance hero, quick actions, skeleton/empty states, 16px cards, page subtitles. Tests android lib 5/5. Screenshots android-*-dark-v0.1.35.png viewed. Phone verify pending owner.
> v0.1.34 (2026-12-23): Android crash-on-open fix. Owner: app auto-closes on open, Android 16 iQOO. Evidence: Slint backend always links Skia renderer; Slint docs: Skia prebuilt binaries need NDK r30+ C++ stdlib, older NDK builds but crashes at startup. All APKs v0.1.29-33 built NDK r27c. Fix: rebuilt NDK r30. Hardening: slint init before JNI capture (v0.1.33 captured pre-init), capture+run in catch_unwind, panic=unwind (was abort), panic hook writes last-panic.txt, auto-update launch check delayed 5s, poison-tolerant state locks, runtime fallback. APK 18,585,140 B sha256 845ffdcf..., apksigner v1+v2+v3/zipalign/aapt2 PASS, min21 target35 arm64+x86_64 classes.dex present. Tests android update 4/4. Emulator no KVM, phone verify pending owner: install over old (data kept); if still closes, clear app data then open.
> v0.1.33 (2026-12-23): Android in-app auto-update. Launch check after splash (non-blocking, quiet fail) + Settings > App updates > Check for updates (up-to-date/error reported). GitHub latest release roventis/tetherlab, version compare, dark update dialog (version + notes summary, Update now/Later), APK download progress %, SHA-256 vs SHA256SUMS.txt fail-closed, installer intent via UpdateFileProvider content URI + FLAG_GRANT_READ_URI_PERMISSION, REQUEST_INSTALL_PACKAGES + install-unknown-apps settings guidance. User must tap Install (no silent install). Desktop auto-update untouched. APK includes dark-only, centered login, classes.dex/target35 package fix, credit-request redesign, Remember me. Tests: android update 4/4 (parse/version/checksum/notes). Phone install/update verify pending owner.
> v0.1.32 (2026-12-23): Request credits popup redesigned professional per owner screenshot ("not nice"): 460x588 card, coin header, balanced credits/You-pay 52px row, wallet card mono address + Copy/Copied feedback, Transaction ID Required/Added state, click-to-upload screenshot area with preview/Remove, aligned footer, explicit heights fixing tall empty boxes (layout stretch). Logic/API unchanged (1 USDT=1 credit, tx+screenshot required, duplicate hash blocked, Pending approval). Android wallet credit card same visual language, dark only, screenshot-upload honest note kept. Evidence screenshots use placeholder wallet address only.
> v0.1.31 (2026-12-23): Android package-invalid root defect: v0.1.29/v0.1.30 APKs had NO classes.dex and no android:hasCode=false, launcher = framework NativeActivity — invalid on owner Android 16 iQOO (corrupt-download theory wrong). Fix: MainActivity extends NativeActivity compiled javac+d8 to classes.dex, aapt2 link compile/targetSdk 35, minSdk 21, 16KB ELF LOAD align, zipalign+apksigner; Gradle project apps/android/gradle-project mirrors standard packaging (Gradle daemon unreliable in build VM). Login/register professional centered card middle of screen, labelled 56px fields, dark only. Phone install verify pending.
> v0.1.30 (2026-12-23): Android DARK THEME ONLY (user direction; toggle removed header+settings, Theme tokens dark constants, old theme.txt ignored, dark AppTheme windowBackground #090d16 no white flash; desktop dark/white unchanged). Install error "App not installed as package appears to be invalid" on owner iQOO Z3 for v0.1.29: v0.1.29 bytes audited clean — aapt2/apkanalyzer manifest ok (com.roventis.tetherlab v29, min21 target34, exported NativeActivity, lib_name meta), resources.arsc STORED offset 13200 4-aligned, .so STORED offset 16384 page-aligned, zipalign -c -v PASS, apksigner v1+v2+v3 PASS RSA2048, icons all densities valid PNG, GitHub asset size/digest = local (36,135,875 B, e48923e4...). No structural root cause in bytes; probable truncated/corrupt 36MB download on phone. Hardening: native libs DEFLATED + explicit extractNativeLibs=true (APK ~17MB), ELF max-page-size 16384 (LOAD align 0x4000), adaptive icon anydpi-v26 + foreground all densities, zipalign -c gate in build script. Verify: apksigner/zipalign/apkanalyzer PASS v0.1.30. Owner: delete old download, fresh download, confirm complete ~17MB, install. Phone install/login still pending owner.
> v0.1.29 (2026-12-22): Android app (Rust + Slint, apps/android) same-to-same design as desktop (tokens/fonts/icons reused, portrait + bottom nav), live API https://tetherlab.gt.tc/api via shared ApiClient (AES challenge + refresh). Pages: splash, login/register/Remember me, overview, USDT 90/180 + Buy Pending (no wallet address), wallet/credit request, transactions Deposit/USDT tabs, subscription, notifications, support messages, settings. Single universal APK arm64-v8a+x86_64, minSdk 21 (Android 5.0+), targetSdk 34, dev-signed sideload (not Play), INTERNET+ACCESS_NETWORK_STATE only. armeabi-v7a excluded: no Skia prebuilt for armv7 (404), full build needs extra downloads. Screenshot picker missing on Android (UI says use desktop/support). Emulator/device NOT TESTED (no KVM); rendered evidence screenshots android-*-v0.1.29.png. Desktop bumped 0.1.29 exe in same release so latest-release auto-update still finds exe+SHA256SUMS.
> v0.1.28 (2026-12-22): software-only Remember me on login (+register), default ON. Checked: email saved in local pref file (%APPDATA%\TETHERLAB\remember.txt, email only, never password) prefilled next open + refresh token persisted in Credential Manager so session restores across close/reopen. Unchecked: saved email cleared, persister never writes refresh token to keyring (memory-only session), boot with pref off clears/skips any stored session; sign out keeps remembered email prefilled. Admin web login unchanged (browser saved-password autofill + refresh cookie already cover it). README gallery refreshed A-to-Z to current UI, stale-version screenshots unreferenced. Tests native lib 35/35 (incl. remember pref roundtrip), first-click PASS; login/overview/rail screenshots white+dark v0.1.28. Windows verify pending owner.
> v0.1.27 (2026-12-21): software-only login-page unreachable + login-flash fixes. Banner = boot GET /config/public transport error (ApiError::network only on reqwest send/body failure; parse=Invalid API response, HTTP=status message); live config/health verified ok, challenge solver verified against live host (cookie solve -> 200), no v0.1.25 client/transport change. Defects fixed: single boot attempt, discarded error class, duplicated hint, no Reload control, booting defaulted false so login form flashed during session restore. Now: config retry 1/2/4s backoff, GET transport retry once clearing challenge cookie, challenge re-solve x3, error class in message, Reload button, booting=true default + Restoring your session splash until restore resolves. Tests native lib 34/34; splash screenshots white/dark. Windows verify pending owner (click Reload / check version 0.1.27 if banner persists; error class now tells timeout vs connection).
> v0.1.26 (2026-12-21): LIVE LOGIN 500 ROOT-CAUSED + FIXED (api only). Correct-password admin login on live MySQL returned 500 internal_error (shown as "Sign-in could not be completed right now"), wrong password 401 — saved password was correct. Cause: tl_record_device() ran tl_ensure_user_device_schema() CREATE TABLE DDL inside the login/register transaction; MySQL implicit-commits on DDL, PDO::commit() then throws "There is no active transaction". Broken since v0.1.19 device/IP/geo; existing refresh sessions masked it, SQLite tests cannot see it (transactional DDL). Session/audit rows persisted via autocommit but cookie/token never delivered. Fix: ensure device schema before tl_tx in h_login/h_register, removed from tl_record_device, tl_tx commit guarded by inTransaction(). Reproduced on local MariaDB 10.11 (pre-fix correct=500/wrong=401; post-fix correct=200+cookie, wrong=401, register=200, suspended=403, pre-migration tables dropped still 200). Tests PHP 384/384 incl. static DDL-in-auth-tx guard. Deploy api zip only, then admin saved-password login should succeed first try.
> v0.1.25 (2026-12-21): 90/180-day duration pricing for every product — admin Add/Edit Product has Price 90 days + Price 180 days (credits, both required >0; existing products migrate current price to 90-day and 180-day defaults equal, no invented markup); software card 90/180 selector with per-duration prices, Buy confirm duration+price+balance/balance-after, order stores duration_days + price snapshot, Pending history + admin user Orders show duration, Complete/Reject-refund unchanged; PHP+Rust parity (price_90_credits/price_180_credits/duration_days, migrations+backfill, server-side price pick, invalid duration 400, legacy demo_credit_cost = 90-day price, buy duration optional default 90). Admin/desktop-web login autofill fixed: real form method=post, stable id/name (admin-email/admin-password), autocomplete username/current-password, submit reads FormData (Chrome autofill without onChange no longer lost); verified in headless Chrome DOM + local login. Software header F removed (header only), Messages icon aligned to theme/minimize/close centre line, expanded rail overlays content (fixed 64px slot, panel slides over, outside-click/nav-click closes, header above), Transactions blue LOCAL · fictional chip removed (same badge remains in run-detail drawer). Tests: PHP 382/382, Rust API 92/92, native cargo test + first-click PASS, shared/design-system tests PASS, admin migration 12 pass / 2 pre-existing fail, typecheck+build admin/desktop PASS. Screenshots docs/screenshots/*-v0.1.25.png. Windows relaunch/update verify pending owner.
> v0.1.24 (2026-12-21): admin login failure investigated — no auth/login/password/role/migration change in v0.1.22/v0.1.23, live DB untouched (config/lock Dec 19), local super-admin login PASS (PHP 346/346). Real defect: admin UI mapped every login error (incl. 429 rate-limit 10/min per account+IP, 60s window) to "check your credentials". Now 429 shows wait-one-minute, other non-401 shows unavailable, 401 stays generic. Tests: admin auth migration test PASS (2 pre-existing failures unchanged), typecheck+build PASS.
> v0.1.23 (2026-12-21): Transactions Deposit history + USDT history same-to-same (one shared HistoryPage: identical header/tabs/search/network+status filters incl. Pending/card/rows/pagination, only data differs; pixel diff only selected tab). Overview Activity removed, Volume renamed USDT. Products long bars -> small cards grid (3-col) with real USDT token icon + Tron/Ethereum/BNB network icons (in-code vector SVG, F badge kept); Start -> Buy: confirm shows price/credits/balance/balance-after, in-app balance only, NO external wallet; buy creates Pending order (credits held atomically), history shows Pending, admin user detail Orders tab pending-first with Complete / Reject (refund credits), PHP+Rust parity. Box/card grids instead of long bars: Settings compact 2-col boxes fitting 1024x640 no scroll (duplicate Appearance removed), Subscription plans, Notifications, Wallet history/requests side-by-side, Networks, Payments plans, Support. Header Messages icon redesigned (polished speech bubble, hover/pressed, badge ring). Admin focus jump fixed: dialog effect depended on inline onClose, refocused first field every keystroke; mount-only focus now, verified typing 12345 stays in USDT amount (headless Chrome) + regression test. Tests: PHP 346/346, Rust API 86/86, native + first-click, admin typecheck. Deploy static+api v0.1.23 zips via owner browser, never config/lock; exe release v0.1.23.
> v0.1.22 software+website+admin+API built, PARTIAL / not production-ready. Deploy tetherlab-static-v0.1.22.zip to /htdocs + tetherlab-api-v0.1.22.zip to /htdocs/api via owner system browser; software exe release v0.1.22 (Check for updates from v0.1.20 offers it).**
> v0.1.22 software (2026-12-21): permanent left icon-only rail (symbols only, bottom arrow expands/slides to names, collapse back, no hamburger in header, no Deposit History in rail), Overview Network breakdown + Recent runs removed, Transactions only two options (left Deposit history, right USDT history), live announcements: admin create/edit/enable/disable/schedule start/end, software 60s polling banner + toast on new + notifications on publish, website landing banner when active, public /public/announcements, PHP+Rust parity. Tests PHP 327/327, Rust API 83/83, first-click PASS. Screenshots rail collapsed/expanded white+dark.
> v0.1.22 (2026-12-21): Admin Products search internal error fixed — root cause: PHP LIKE `ESCAPE '\\'`; MySQL treats the backslash as escaping the quote, swallowing following placeholders (HY093) and 500ing every search on live MySQL while SQLite tests passed. All PHP searches (admin products/users/credits/payments/subscriptions/audit, catalogue, runs, ledger, announcements, subscription history) now use portable `ESCAPE '!'` with literal !/%/_ escaping; Rust search already literal-substring, parity regression test added. Reproduced + verified on local MariaDB (Starter/FLASH/%/_/!); tests PHP 302/302, Rust API 81/81.
> v0.1.21 (2026-12-21): ALL demo data removed from website — no seeded products/plans (PHP+Rust start empty, admin creates real ones; networks/settings config only), no demo users/announcements (never existed), landing staged overview/drawer screenshots removed (login screens only, no staged accounts/balances), mock admin screenshots removed from docs/README, Firestore seed script deleted. Live DB untouched: existing live products/plan/users remain until owner deletes in admin. Tests: PHP 294/294, Rust API 80/80, admin typecheck+build PASS.
> v0.1.20 (2026-12-21): Networks removed from software panel + Ctrl+K (route internal). Subscription: software panel/page (current plan, server plans, buy/upgrade with credits, expiry, history), admin Subscriptions (create/edit/delete/disable plans, user subs search/filter/internal scroll/export, assign/extend/cancel), PHP+Rust parity, atomic credit deduction, expiry, audit, no fake payment. USDT page compact professional redesign (balance card, network chips, compact packages, recent activity), white+dark screenshots. Overview unchanged (Recent + Network breakdown kept). Header message icon near dark toggle + unread badge + chat panel with admin/support (history, 15s polling); admin Messages inbox (threads internal scroll, reply, unread, search, user IP/device/geo). Admin permanent dark only, no toggle (correction: admin was light-only before, earlier dark/white implication wrong). Delete user: simple Delete/Cancel confirm only, no type-email; bulk same; plain only. Tests: PHP 291/291, Rust API 80, admin typecheck+build, native first-click PASS. Deploy static+api v0.1.20 zips, never config/lock.
> v0.1.19 (2026-12-21): advanced admin panel — stable fixed page, internal-scroll lists everywhere (users/credits/audit), dashboard stats/charts, Ctrl+K global search, notifications center, CSV exports, bulk select (export/notify/delete plain only), filters/sort/pagination, user detail A-to-Z tabs (profile/credits/IP & geo/device/sessions/activity/transfers/payments/requests/notifications; never password/hash/token). IP recording (registration/last login/last seen, proxy headers trusted only when configured), approximate country/state/city via cached free IP geo, device info from software (no serials/MAC) + history, PHP+Rust parity. Software: narrower side panel opens UNDER header (header always visible), all 9 options + Sign out visible no scroll at 1024x640, device info sent on register/login. Deploy: tetherlab-static-v0.1.19.zip to /htdocs, tetherlab-api-v0.1.19.zip (top-level files) to /htdocs/api, never touch config.php/install.lock, move zips to /DELETE_FILES. Payment wallet still not set — admin must set it in Settings.
> v0.1.18 (2026-12-21): drawer 9 options with vector icons (Documentation + Crypto Payments removed from panel), keyboard-only focus ring (no click mark), simple Wallet/Transactions/Deposit History/Notifications pages, repeated footer block removed, small Request-credits popup. Credit purchase flow: 1 USDT = 1 credit, admin-set payment wallet+network in Settings (empty = unavailable), required tx hash + payment screenshot (private, admin-only, duplicate hash blocked), admin manual Approve/Reject/keep Pending with fake-screenshot warning; credits only after approval. Website+admin+API LIVE verified 2026-12-21 02:30 PST https://tetherlab.gt.tc — admin Connected, System ok, 6 users, /api/health database_ready:true, config.php/install.lock intact, update zips in /DELETE_FILES for owner manual deletion. Payment wallet not set yet — admin must set it in admin Settings before credit purchases work.
> v0.1.17 (2026-12-21): software 3D/motion same-to-same as website landing (mouse tilt/parallax login, orbs+spotlight, coin flip, card hover lift/tilt/spotlight, button scale, staggered entrance, page transition, drawer slide; interaction/entrance only, idle zero, first-click preserved). Word "F" replaces the former E-word everywhere (website, admin, software, docs; grep zero).
> F v0.1.17 website+API LIVE verified 2026-12-21 00:22 PST
> https://tetherlab.gt.tc — title "F USDT", no former E-word, direct
> download (latest exe asset, no GitHub page), copy protection on,
> `/admin/` Connected to API, `/api/health` ok; update zips in
> `/DELETE_FILES` for owner manual deletion.
Repo cleanup 2026-12-20: removed 18 unwanted files (obsolete
`prototypes/native-renderer/` 16 files, superseded
`docs/screenshots/website-landing-v0.1.16.png`, unreferenced
`apps/landing/assets/software-overview-light-v0.1.12.png`); .gitignore
now blocks `*.zip`, `*.exe`, `DELETE_FILES/`, `prototypes/`, `*.tmp`.
No dist/node_modules/target/zips were tracked. Kept ambiguous:
`apps/desktop/` legacy Tauri (workspace + tests), `firebase/` inactive
boundary (referenced), phase/security docs (referenced).
Landing redesign v2 2026-12-20: premium 3D/motion landing
(impeccable-led design skills; mouse-tilt hero screenshot, spinning CSS-3D
coin, canvas network nodes, mouse spotlight, magnetic buttons, 3D card
tilt, marquee, bento, dark/white, reduced-motion + touch fallback,
external JS/CSS for live CSP). Screenshots verified desktop light/dark +
mobile 375. LIVE verified 2026-12-20 23:42 PST https://tetherlab.gt.tc
(23 files extracted via owner's system browser, landing.css/js load,
admin Connected steady, health database_ready:true, api/ untouched).
Admin update 2026-12-20 (LIVE deployed + verified 2026-12-20 23:29 PST
via owner's system browser: api zip extracted 12 files, static
landing+admin zip extracted 15 files, config.php + install.lock intact,
installer never re-run, no admin sign-in/user deletion during deploy): delete plain `user` accounts only (admin/super-admin/
self rejected 403, type-email confirmation, cascade + audit), full user
detail/activity A-to-Z (no password/hash/token ever returned), API status
flap fix (PHP /events ends immediately → SSE hysteresis: offline only after
3 consecutive failures, 30s poll cadence for short streams, keep
last-known connected). PHP tests 158/158, npm tests + typecheck PASS,
Rust API 66 tests PASS. Live: 6 registered users reported by owner; target
only the single super-admin remaining — NO live deletion done; parent
confirms the 5 non-super-admin accounts before any live deletion.
Live verified 2026-12-20: https://tetherlab.gt.tc root = public landing
(features/download, no admin link, no user login/register), `/admin/` =
admin sign-in with Connected to API steady (flap fix live),
`/api/health` database_ready:true. Cleanup done 2026-12-20 23:48 PST:
27 unwanted files moved to `/DELETE_FILES` at the InfinityFree account
root, outside htdocs, for owner manual deletion (5 old zips, 16 old root
assets, 6 old admin assets); site/admin/health verified after the move.
Admin screenshot gap: no admin-panel screenshot in repo (capturing one
needs admin credentials; landing + software screenshots are current).
Landing copy protection + direct-download exe links LIVE verified
2026-12-20 23:55 PST https://tetherlab.gt.tc (user-select/drag off,
contextmenu/copy/cut/dragstart/selectstart prevented; all 3 download
links exact direct exe asset releases/latest/download/
tetherlab-native-windows-x86_64.exe; /admin/ Connected to API,
/api/health ok; update zip moved to `/DELETE_FILES` for owner manual
deletion).
backend PHP/MySQL at `/api` linked to both admin panel and native software.
Users register/sign in only in the software. Native: fixed 1024×640,
rounded borderless frame, clean header (one menu button, logo, theme toggle, minimize/close only), first-click fix (FocusScope focus-on-click off; regression test tests/first_click.rs), navigation drawer all 11 options visible/scrollable at 640px, dark/white theme toggle (default white), login
form only on open with register link, GitHub-release auto-update, unsigned
exe. Windows launch + live connection owner-verified; WebView2-absent launch
unproven. Firebase + real payments inactive. USDT/credits fictional,
nonredeemable, F; not affiliated with Tether.

History below is the phase log (older entries may be superseded by above).

---

Updated: 2026-12-15 (Phase 5B Slint native desktop migration; awaiting user acceptance)
Mode: LOCAL DEVELOPMENT ONLY. No deployment, no Firebase project, no payment
processor account, no spend (strict ₹0). F: all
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
| 6 | Product catalogue | PASS | API-fetched; no demo products seeded (v0.1.21), admin creates/edits, reflected without rebuild |
| 7 | engine | PASS | Atomic debit, idempotent, F step log, no hash fabricated |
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
- API integration (`scripts/integration_test.py`, fresh empty store) — 34/34 PASS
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
