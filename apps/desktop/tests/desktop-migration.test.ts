import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { DESKTOP_ROUTE_IDS } from "../src/design-adapter/router.ts";
import { TETHERLAB_SECTIONS } from "../src/design-adapter/navigation.ts";

const desktopRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = join(desktopRoot, "../..");

function read(path: string): string {
  return readFileSync(join(repoRoot, path), "utf8");
}

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((entry) => {
    const path = join(dir, entry);
    return statSync(path).isDirectory() ? sourceFiles(path) : [path];
  });
}

const desktopSource = sourceFiles(join(desktopRoot, "src"))
  .filter((path) => /\.(ts|tsx|css)$/.test(path))
  .map((path) => readFileSync(path, "utf8"))
  .join("\n");
const app = read("apps/desktop/src/App.tsx");
const shell = read("apps/desktop/src/components/Shell.tsx");
const auth = read("apps/desktop/src/pages/Auth.tsx");
const corePages = read("apps/desktop/src/pages/Core.tsx");
const accountPages = read("apps/desktop/src/pages/Account.tsx");
const miscPages = read("apps/desktop/src/pages/Misc.tsx");
const indexCss = read("apps/desktop/src/index.css");
const indexHtml = read("apps/desktop/index.html");
const desktopPackage = JSON.parse(read("apps/desktop/package.json"));
const tauriConfig = read("apps/desktop/src-tauri/tauri.conf.json");

test("Phase 3 preserves all eleven route IDs and labels", () => {
  assert.deepEqual(DESKTOP_ROUTE_IDS, [
    "overview", "simulator", "networks", "wallet", "payments", "transactions",
    "deposits", "notifications", "docs", "settings", "support",
  ]);
  assert.deepEqual(TETHERLAB_SECTIONS.map((section) => section.label), [
    "Overview", "USDT Simulator", "Networks", "Demo Wallet", "Crypto Payments",
    "Transactions", "Deposit History", "Notifications", "Documentation",
    "Settings", "Help & Support",
  ]);
  for (const page of [
    "OverviewPage", "SimulatorPage", "NetworksPage", "WalletPage", "PaymentsPage",
    "TransactionsPage", "DepositsPage", "NotificationsPage", "DocsPage",
    "SettingsPage", "SupportPage",
  ]) {
    assert.ok(app.includes(page), `App must render ${page}`);
  }
});

test("desktop uses the extracted design system and Phase 2 adapters", () => {
  assert.match(indexCss, /@import "@tetherlab\/design-system\/styles\.css";/);
  assert.match(app, /useHashRoute/);
  assert.match(app, /NotFoundState/);
  assert.match(shell, /TopHeader/);
  assert.match(shell, /AccountLayout/);
  assert.match(shell, /AdapterDesktopNavigation/);
  assert.match(shell, /AdapterMobileNavigation/);
  assert.match(shell, /AdapterSidebarNavigation/);
  assert.match(auth, /AuthShell/);
  assert.equal(desktopPackage.dependencies["@tetherlab/design-system"], "*");
  assert.equal(desktopPackage.dependencies["lucide-react"], "0.468.0");
});

test("old desktop UI package, classes, manual theme, and external fonts are gone", () => {
  assert.equal(desktopPackage.dependencies["@tetherlab/ui"], undefined);
  assert.doesNotMatch(desktopSource, /@tetherlab\/ui/);
  assert.doesNotMatch(desktopSource, /\btl-[a-z]/);
  assert.doesNotMatch(desktopSource, /useTheme|data-theme|theme-toggle/);
  assert.doesNotMatch(desktopSource, /localStorage\.(?:getItem|setItem)\([^)]*theme/i);
  assert.doesNotMatch(indexHtml, /data-theme/);
  assert.doesNotMatch(desktopSource, /fonts\.googleapis|fonts\.gstatic|\bInter\b|IBM Plex/);
  assert.doesNotMatch(tauriConfig, /fonts\.googleapis|fonts\.gstatic/);
  assert.match(tauriConfig, /font-src 'self'/);
});

test("no marketplace branding or commerce surfaces entered the desktop", () => {
  assert.doesNotMatch(
    desktopSource,
    /SWIPECHAIN|gift[ -]?cards?|shopping cart|checkout|shipping|marketplace|promotions?|youtube/i,
  );
  assert.match(shell, /Simulated USDT and demo credits are fictional, nonredeemable/);
  assert.match(shell, /Not affiliated with Tether/);
});

test("existing API integrations remain wired to every feature area", () => {
  for (const call of [
    "api.dashboard(range)", "api.announcements()", "api.products(params)",
    "api.wallet()", "api.runSimulation(product.id, idempotencyRef.current)",
    "api.networks()", "api.testnetRecords()",
  ]) {
    assert.ok(corePages.includes(call), `Core pages missing ${call}`);
  }
  for (const call of [
    "api.ledger({ page, page_size: 15", "api.creditRequests({ page_size: 10 })",
    "api.requestCredits(parsed, reason.trim(), newIdempotencyKey())",
    "api.plans()", "api.invoices({ page, page_size: 10 })",
    "api.createInvoice(planId, network, newIdempotencyKey())",
    "api.simulations({",
    "api.ledger({ page_size: 50 })", "api.invoices({ page_size: 50 })",
  ]) {
    assert.ok(accountPages.includes(call), `Account pages missing ${call}`);
  }
  for (const call of [
    "api.notifications({ search, page, page_size: 15 })",
    "api.markNotificationRead(id)", "api.markAllNotificationsRead()",
    "api.updateMe(fullName.trim())", "api.changePassword(currentPassword, newPassword)",
    "api.announcements()",
  ]) {
    assert.ok(miscPages.includes(call), `Misc pages missing ${call}`);
  }
});

test("external links go through the safe adapter boundary", () => {
  assert.match(corePages, /AdapterLink/);
  assert.match(miscPages, /openExternalLink/);
  assert.doesNotMatch(desktopSource, /window\.open\(/);
  assert.doesNotMatch(corePages + accountPages + miscPages, /target="_blank"/);
});

test("Tauri permissions remain least-privilege with no opener addition", () => {
  const capability = JSON.parse(
    read("apps/desktop/src-tauri/capabilities/default.json"),
  );
  assert.deepEqual(capability.permissions, [
    "core:window:allow-minimize",
    "core:window:allow-maximize",
    "core:window:allow-unmaximize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "core:window:allow-start-dragging",
    "core:window:allow-is-maximized",
    "allow-get-app-info",
    "allow-store-session-token",
    "allow-get-session-token",
    "allow-clear-session-token",
  ]);
  assert.doesNotMatch(capability.permissions.join(" "), /opener|shell|fs:/);
});

test("settings explains OS appearance instead of offering a manual switch", () => {
  assert.match(miscPages, /Appearance follows your operating-system light\/dark preference/);
  assert.doesNotMatch(miscPages, /Light theme|Sidebar preference|tl-sidebar/);
});

test("P0: seeded credentials and test-payment simulation are dev-only", () => {
  const auth = read("apps/desktop/src/pages/Auth.tsx");
  assert.match(auth, /import\.meta\.env\.DEV && !firebaseMode/);
  assert.match(accountPages, /import\.meta\.env\.DEV && config\?\.test_payments_enabled/);
  const client = read("packages/shared/src/client.ts");
  assert.doesNotMatch(client, /simulate-verified-webhook/);
});

test("Phase 6C: no web-storage tokens, no query-token SSE, memory + cookie/credential-store session", () => {
  const core = read("apps/desktop/src/lib/core.tsx");
  const client = read("packages/shared/src/client.ts");
  for (const source of [desktopSource, client]) {
    assert.doesNotMatch(source, /\b(?:sessionStorage|localStorage)\s*\./);
    assert.doesNotMatch(source, /new EventSource/);
    assert.doesNotMatch(source, /\/events\?[^"'`]*token/);
  }
  // Browser: HttpOnly cookie refresh; Tauri: OS credential store via IPC.
  assert.match(core, /api\.refreshSession\(\{ notifyExpired: false \}\)/);
  assert.match(core, /api\.me\(\)/);
  assert.match(core, /invoke\("store_session_token"/);
  assert.match(core, /invoke\("clear_session_token"/);
  assert.match(core, /invoke<[^>]*>\("get_session_token"\)/);
  assert.match(core, /clientType: CLIENT_TYPE/);
  assert.match(core, /api\.session\(CLIENT_TYPE, data\.idToken\)/);
  assert.doesNotMatch(core, /data\.refreshToken/);
  assert.match(core, /subscribeEvents/);
  assert.match(core, /controller\.abort\(\)/);
  assert.match(core, /Your session expired\. Sign in again/);
  assert.match(core, /resolveApiBase/);
  // Reset view: manual token entry, hash token scrubbed from history.
  assert.match(auth, /takeResetTokenFromHash/);
  assert.match(auth, /history\.replaceState/);
  assert.match(auth, /resetPassword\(resetToken\.trim\(\), password\)/);
  assert.match(auth, /Have a reset token\?/);
  // Shared client contract.
  assert.match(client, /x-tetherlab-csrf/);
  assert.match(client, /credentials: this\.isBrowserClient \? "include" : "omit"/); assert.match(client, /x-tetherlab-app/);
  assert.match(client, /"\/auth\/refresh"/);
  assert.match(client, /"\/auth\/logout-all"/);
  assert.match(client, /"\/auth\/reset-password"/);
});
