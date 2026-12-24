import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const adminRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = join(adminRoot, "../..");

function read(path: string): string {
  return readFileSync(join(repoRoot, path), "utf8");
}

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((entry) => {
    const path = join(dir, entry);
    return statSync(path).isDirectory() ? sourceFiles(path) : [path];
  });
}

const adminSource = sourceFiles(join(adminRoot, "src"))
  .filter((path) => /\.(ts|tsx|css)$/.test(path))
  .map((path) => readFileSync(path, "utf8"))
  .join("\n");
const app = read("apps/admin/src/App.tsx");
const pages = read("apps/admin/src/pages/Admin.tsx");
const core = read("apps/admin/src/lib/core.tsx");
const indexCss = read("apps/admin/src/index.css");
const indexHtml = read("apps/admin/index.html");
const adminPackage = JSON.parse(read("apps/admin/package.json"));

test("Phase 4 preserves all eight admin routes and screens", () => {
  for (const route of [
    "dashboard", "products", "users", "credits", "payments", "content", "system", "audit",
  ]) {
    assert.ok(app.includes(`id: "${route}"`), `missing route ${route}`);
    assert.ok(app.includes(`route === "${route}"`), `missing screen ${route}`);
  }
  for (const screen of [
    "AdminDashboard", "AdminProducts", "AdminUsers", "AdminCredits",
    "AdminPayments", "AdminContent", "AdminSystem", "AdminAudit",
  ]) {
    assert.ok(pages.includes(`export function ${screen}`), `missing ${screen}`);
  }
  assert.match(app, /NotFoundState/);
});

test("admin uses extracted design system, header, card sidebar, and mobile drawer", () => {
  assert.match(indexCss, /@import "@tetherlab\/design-system\/styles\.css";/);
  for (const component of [
    "AdminLayout", "AuthShell", "FormCard", "TopHeader", "SidebarNavigation",
    "MobileNavigation", "Footer", "LoadingState", "NotFoundState",
  ]) {
    assert.ok(app.includes(component), `App missing ${component}`);
  }
  assert.equal(adminPackage.dependencies["@tetherlab/design-system"], "*");
  assert.equal(adminPackage.dependencies["lucide-react"], "0.468.0");
});

test("old dark UI package, classes, forced theme, and external fonts are gone", () => {
  assert.equal(adminPackage.dependencies["@tetherlab/ui"], undefined);
  assert.doesNotMatch(adminSource, /@tetherlab\/ui/);
  assert.doesNotMatch(adminSource, /\btl-[a-z]/);
  assert.doesNotMatch(adminSource, /data-theme|dataset\.theme|useTheme|theme-toggle/);
  assert.doesNotMatch(indexHtml, /data-theme/);
  assert.doesNotMatch(adminSource, /fonts\.googleapis|fonts\.gstatic|\bInter\b|IBM Plex/);
});

test("no SWIPECHAIN branding or marketplace surfaces entered admin", () => {
  assert.doesNotMatch(
    adminSource,
    /SWIPECHAIN|gift[ -]?cards?|shopping cart|checkout|shipping|marketplace|promotions?|youtube/i,
  );
  assert.match(app, /USDT and credits are fictional and nonredeemable/);
});

test("Phase 6C auth/session and SSE: memory token, cookie refresh, header SSE", () => {
  const client = read("packages/shared/src/client.ts");
  for (const snippet of [
    "api.publicConfig()",
    "api.refreshSession({ notifyExpired: false })",
    "api.me()",
    'api.session("admin-browser", data.idToken)',
    'api.login(email, password, "admin-browser")',
    "subscribeEvents",
    "controller.abort()",
    "Your session expired. Sign in again",
    "Sign-in failed. Check your credentials and try again.",
    // 429/server errors must not masquerade as wrong credentials.
    "Too many sign-in attempts. Wait one minute, then try again.",
    "Sign-in could not be completed right now. Wait a minute and try again.",
    "resolveApiBase",
  ]) {
    assert.ok(core.includes(snippet), `core missing ${snippet}`);
  }
  for (const source of [adminSource, client]) {
    assert.doesNotMatch(source, /\b(?:sessionStorage|localStorage)\s*\./);
    assert.doesNotMatch(source, /new EventSource/);
    assert.doesNotMatch(source, /\/events\?[^"'`]*token/);
  }
  assert.doesNotMatch(core, /refreshToken/);
  assert.match(app, /Administrator role required/);
  assert.match(app, /API rejects every admin operation/);
  // Super-admin-only controls disabled for plain admins; server authoritative.
  assert.match(pages, /me\?\.role !== "super_admin"/);
  assert.match(pages, /isSuperAdmin/);
  assert.match(pages, /enforced by the API/);
});

test("every existing admin API integration remains wired", () => {
  for (const call of [
    "api.adminStats()", "api.adminAuditLogs({ page_size: 8 })",
    "api.adminProducts({ search, page_size: 50 })", "api.adminUpdateProduct(editing.id, body)",
    "api.adminCreateProduct(body)", "api.adminReorderProducts(ids)",
    "api.adminDeleteProduct(deleting.id)",
    "api.adminUsers({ search, status: status || undefined, page, page_size: 15 })",
    "api.adminUserDetail(selected.id)",
    "api.adminDeleteUser(deleteTarget.id)",
    "api.adminUpdateUser(user.id, body)",
    "api.adminAdjustCredits(selected.id, amount, adjustReason.trim(), newIdempotencyKey())",
    "api.adminCreditRequests({ status: status || undefined, page, page_size: 15 })",
    "api.adminReviewCreditRequest(request.id, approve, note)",
    "api.adminCreditRequestScreenshot(id)",
    "api.adminInvoices({ status: (status || undefined) as never, page, page_size: 15 })",
    "api.adminReviewInvoice(id, action, \"Reviewed in admin console\")",
    "api.adminAnnouncements()", "api.adminUpdateAnnouncement(editing.id",
    "api.adminCreateAnnouncement(title.trim(), body.trim())",
    "api.adminDeleteAnnouncement(a.id)", "api.adminSettings()", "api.adminNetworks()",
    "api.adminPlans()", "api.adminUpdateSettings(form)", "api.adminUpdateNetwork(n.id, v)",
    "api.adminUpdatePlan(plan.id, { active: v })",
    "api.adminAuditLogs({ search, page, page_size: 20 })",
  ]) {
    assert.ok(pages.includes(call), `Admin pages missing ${call}`);
  }
});

test("payment review cannot manually approve or fabricate verification", () => {
  assert.match(pages, /action: "reject" \| "mark_refunded"/);
  assert.doesNotMatch(pages, /adminReviewInvoice\([^)]*approve/);
  assert.match(pages, /Access is granted solely by independently verified payment webhooks/);
  assert.match(pages, /there is no approve button, by design/);
});

test("credit purchase review shows evidence and warns before approving", () => {
  assert.match(pages, /Verify payment received in your wallet before approving/);
  assert.match(pages, /screenshots can be faked/);
  assert.match(pages, /Duplicate tx hash/);
  assert.match(pages, /Keep pending/);
  assert.match(pages, /tronscan\.org\/#\/transaction/);
  assert.match(pages, /etherscan\.io\/tx/);
  assert.match(pages, /bscscan\.com\/tx/);
  assert.match(pages, /payment_wallet_address/);
  assert.match(pages, /payment_wallet_network/);
});

test("credit and safety copy remains explicit", () => {
  assert.match(pages, /Amounts are fictional USDT; costs are fictional credits/);
  assert.match(pages, /Fictional credits only/);
  assert.match(pages, /immutable ledger \+ audit log/);
  assert.match(pages, /broadcast unavailable/);
});

test("admin introduces no WebView2 or Tauri dependency", () => {
  assert.doesNotMatch(adminSource, /WebView2|@tauri-apps|tauri:\/\//i);
  assert.equal(adminPackage.dependencies["@tauri-apps/api"], undefined);
});

test("accessible navigation and icon-only destructive actions are labelled", () => {
  assert.match(app, /ariaLabel="Admin navigation"/);
  assert.match(app, /ariaLabel="Admin"/);
  assert.match(pages, /aria-label=\{`Delete \$\{p\.name\}`\}/);
  assert.match(pages, /aria-label=\{`Delete \$\{a\.title\}`\}/);
  assert.match(pages, /aria-label=\{`Role for \$\{u\.email\}`\}/);
});

test("dialog focus does not jump to first field while typing (v0.1.23)", () => {
  const ui = read("apps/admin/src/components/ui.tsx");
  // Inline onClose arrows change identity every render; the dialog
  // effect must run once on mount, never depend on onClose, or each
  // keystroke refocuses the first input (product name).
  assert.match(ui, /const onCloseRef = useRef\(onClose\);/);
  assert.match(ui, /onCloseRef\.current\(\);/);
  assert.doesNotMatch(ui, /\}, \[onClose\]\);/);
});

test("admin login works with browser-saved password autofill", () => {
  // Real form, stable name/id, credential autocomplete tokens.
  assert.match(app, /<FormCard className="mt-3" method="post" onSubmit=\{submit\}>/);
  assert.match(app, /id="admin-email"\s+name="email"\s+type="email"[\s\S]*?autoComplete="username"/);
  assert.match(app, /id="admin-password"\s+name="password"\s+autoComplete="current-password"/);
  assert.doesNotMatch(app, /autoComplete="off"/);
  // Autofill may set DOM values without React onChange: submit reads FormData.
  assert.match(app, /new FormData\(e\.currentTarget\)/);
  assert.match(app, /form\.get\("email"\)/);
  assert.match(app, /form\.get\("password"\)/);
});

test("products have 90-day and 180-day prices in admin", () => {
  assert.match(pages, /Price 90 days \(credits\)/);
  assert.match(pages, /Price 180 days \(credits\)/);
  assert.match(pages, /price_90_credits: Number\.parseInt\(form\.cost90, 10\)/);
  assert.match(pages, /price_180_credits: Number\.parseInt\(form\.cost180, 10\)/);
  assert.match(pages, /duration_days \?\? 90/);
});
