import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { BUNDLED_FONTS, resolvePackagedAsset } from "../src/design-adapter/assets.ts";
import {
  isNavigationActive,
  navigationItems,
  parentRoute,
  TETHERLAB_SECTIONS,
} from "../src/design-adapter/navigation.ts";
import {
  buildHashRoute,
  classifyHref,
  createHashRouter,
  DESKTOP_ROUTE_IDS,
  parseHashRoute,
  type HashRouterWindow,
} from "../src/design-adapter/router.ts";
import {
  breakpointForWidth,
  copyText,
  detectRuntime,
  openExternalLink,
} from "../src/design-adapter/runtime.ts";

const desktopRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = join(desktopRoot, "../..");

test("existing desktop route definitions are preserved exactly", () => {
  assert.deepEqual(DESKTOP_ROUTE_IDS, [
    "overview", "simulator", "networks", "wallet", "payments", "transactions",
    "deposits", "notifications", "docs", "settings", "support",
  ]);
  assert.equal(TETHERLAB_SECTIONS.length, 11);
  assert.equal(TETHERLAB_SECTIONS[10]?.label, "Help & Support");
});

test("hash routing supports direct load, query, nested path, state, and unknown routes", () => {
  assert.equal(parseHashRoute("").id, "overview");
  assert.deepEqual(parseHashRoute("#/simulator?network=TRC20&mode=local", { from: "test" }), {
    id: "simulator",
    found: true,
    path: "/simulator",
    rest: [],
    query: { network: "TRC20", mode: "local" },
    state: { from: "test" },
    hash: "#/simulator?network=TRC20&mode=local",
  });
  assert.deepEqual(parseHashRoute("#/settings/profile").rest, ["profile"]);
  assert.equal(parseHashRoute("#/does-not-exist").found, false);
  assert.equal(buildHashRoute("docs", { q: "testnet mode" }), "#/docs?q=testnet+mode");
});

test("router uses history push/replace/back/forward and subscriptions", () => {
  const listeners = new Map<string, Set<() => void>>();
  const calls: string[] = [];
  const win: HashRouterWindow = {
    location: { hash: "#/overview" },
    history: {
      state: null,
      pushState(state, _title, url) {
        this.state = state;
        win.location.hash = String(url);
        calls.push(`push:${url}`);
      },
      replaceState(state, _title, url) {
        this.state = state;
        win.location.hash = String(url);
        calls.push(`replace:${url}`);
      },
      back() { calls.push("back"); },
      forward() { calls.push("forward"); },
    },
    addEventListener(type, listener) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type)!.add(listener);
    },
    removeEventListener(type, listener) {
      listeners.get(type)?.delete(listener);
    },
  };
  const router = createHashRouter(win);
  const seen: string[] = [];
  const unsubscribe = router.subscribe((route) => seen.push(route.id ?? "not-found"));
  router.navigate("simulator", { query: { network: "ERC20" }, state: { step: 1 } });
  assert.equal(router.current().query.network, "ERC20");
  assert.deepEqual(router.current().state, { step: 1 });
  router.navigate("networks", { replace: true });
  router.back();
  router.forward();
  listeners.get("hashchange")?.forEach((listener) => listener());
  unsubscribe();
  assert.deepEqual(calls, [
    "push:#/simulator?network=ERC20",
    "replace:#/networks",
    "back",
    "forward",
  ]);
  assert.deepEqual(seen, ["networks"]);
});

test("href classification keeps internal, external, fragment, and unsafe links distinct", () => {
  assert.equal(classifyHref("#/wallet").kind, "internal");
  assert.equal(classifyHref("/transactions?page=2").kind, "internal");
  assert.equal(classifyHref("https://example.com/docs").kind, "external");
  assert.equal(classifyHref("//example.com/docs").href, "https://example.com/docs");
  assert.equal(classifyHref("#local-anchor").kind, "fragment");
  for (const unsafe of [
    "javascript:alert(1)",
    "data:text/html,hello",
    "vbscript:msgbox(1)",
    "file:///etc/passwd",
    "/admin-secret",
    "",
  ]) {
    assert.equal(classifyHref(unsafe).kind, "unsafe", unsafe);
  }
});

test("navigation active and parent-section state are deterministic", () => {
  assert.equal(parentRoute("deposits"), "transactions");
  assert.equal(parentRoute("support"), "docs");
  assert.equal(isNavigationActive("transactions", { id: "deposits" }), true);
  assert.equal(isNavigationActive("docs", { id: "support" }), true);
  assert.equal(isNavigationActive("overview", { id: "settings" }), false);
  const items = navigationItems({ id: "deposits" });
  assert.equal(items.find((item) => item.label === "Transactions")?.active, true);
  assert.equal(items.find((item) => item.label === "Deposit History")?.active, true);
});

test("all six exact local fonts exist and packaged asset resolution rejects remote paths", () => {
  assert.deepEqual(
    BUNDLED_FONTS.map((font) => `${font.family}:${font.weight}`),
    [
      "Space Grotesk:600",
      "Space Grotesk:700",
      "Plus Jakarta Sans:400",
      "Plus Jakarta Sans:500",
      "Plus Jakarta Sans:600",
      "JetBrains Mono:600",
    ],
  );
  for (const font of BUNDLED_FONTS) {
    assert.ok(
      existsSync(join(repoRoot, "packages/design-system/assets/fonts", font.fileName)),
      font.fileName,
    );
    assert.match(font.url, /space-grotesk|plus-jakarta-sans|jetbrains-mono/);
  }
  assert.equal(
    resolvePackagedAsset("assets/app.js", "tauri://localhost/"),
    "tauri://localhost/assets/app.js",
  );
  assert.throws(() => resolvePackagedAsset("https://fonts.example/font.woff2", "tauri://localhost/"));
  assert.throws(() => resolvePackagedAsset("../secret", "tauri://localhost/"));
});

test("runtime detection, external opening, clipboard, and breakpoints are safe", async () => {
  assert.equal(detectRuntime({ __TAURI_INTERNALS__: {} } as Window), "tauri");
  assert.equal(detectRuntime({} as Window), "browser");
  assert.equal(
    openExternalLink("https://example.com", { runtime: "tauri" }).opened,
    false,
  );
  assert.equal(
    openExternalLink("https://example.com", {
      runtime: "tauri",
      opener: () => true,
    }).opened,
    true,
  );
  assert.equal(openExternalLink("javascript:alert(1)", { runtime: "browser" }).opened, false);
  let copied = "";
  const result = await copyText("SIM-REFERENCE", {
    clipboard: { writeText: async (value: string) => { copied = value; } },
  } as Navigator);
  assert.deepEqual(result, { copied: true });
  assert.equal(copied, "SIM-REFERENCE");
  assert.equal(breakpointForWidth(390), "base");
  assert.equal(breakpointForWidth(640), "sm");
  assert.equal(breakpointForWidth(1024), "lg");
  assert.equal(breakpointForWidth(1440), "xl");
});

test("adapter harness is isolated and contains every required primitive", () => {
  const harness = readFileSync(join(desktopRoot, "adapter-harness/App.tsx"), "utf8");
  for (const primitive of [
    "Button", "IconButton", "Field", "Input", "Select", "Textarea", "Checkbox",
    "Card", "FormCard", "StatCard", "Badge", "Feedback", "Container", "PageHeader",
    "Eyebrow", "AccountLayout", "AdminLayout", "TopHeader", "LoadingState",
    "ErrorState", "NotFoundState", "TableWrapper", "EmptyState", "AdapterLink",
    "AdapterDesktopNavigation", "AdapterMobileNavigation", "AdapterSidebarNavigation",
  ]) {
    assert.match(harness, new RegExp(`\\b${primitive}\\b`), primitive);
  }
  const reactAdapter = readFileSync(join(desktopRoot, "src/design-adapter/react.tsx"), "utf8");
  for (const primitive of ["ButtonLink", "TextLink", "DesktopNavigation", "MobileNavigation", "SidebarNavigation", "Footer"]) {
    assert.match(reactAdapter, new RegExp(`\\b${primitive}\\b`), primitive);
  }
  assert.doesNotMatch(harness, /SWIPECHAIN|gift-card|cart|checkout|youtube/i);
  const desktopApp = readFileSync(join(desktopRoot, "src/App.tsx"), "utf8");
  // Phase 3 intentionally integrates the adapter into production; the
  // isolated harness itself must still never leak into the desktop entry.
  assert.match(desktopApp, /from "\.\/design-adapter"/);
  assert.doesNotMatch(desktopApp, /adapter-harness/);
});
