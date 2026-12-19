import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  badgeClasses,
  buttonClasses,
  cardClasses,
  containerClass,
  inputClasses,
  navigationClasses,
  tableClasses,
} from "../src/classes.ts";
import { breakpointTokens, colorTokens, fontTokens, iconTokens } from "../src/tokens.ts";

const packageRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const styles = readFileSync(join(packageRoot, "src/styles.css"), "utf8");
const fonts = readFileSync(join(packageRoot, "src/fonts.css"), "utf8");
const provenance = JSON.parse(
  readFileSync(join(packageRoot, "src/provenance.json"), "utf8"),
);

test("light and OS-dark tokens match the original globals.css", () => {
  assert.equal(colorTokens.light.accent, "#0d9488");
  assert.equal(colorTokens.light.background, "#f8fafc");
  assert.equal(colorTokens.dark.accent, "#14b8a6");
  assert.equal(colorTokens.dark.background, "#090d16");
  assert.match(styles, /@media \(prefers-color-scheme: dark\)/);
  assert.doesNotMatch(styles, /data-theme|manual|theme-toggle/);
  for (const value of [
    ...Object.values(colorTokens.light),
    ...Object.values(colorTokens.dark),
  ]) {
    assert.ok(styles.includes(value), `missing token value ${value}`);
  }
});

test("Tailwind theme mapping and body rules are preserved", () => {
  for (const fragment of [
    "@theme inline",
    "--color-surface-elevated: var(--surface-elevated);",
    "--font-display: var(--font-space-grotesk);",
    "--font-sans: var(--font-plus-jakarta-sans);",
    "--font-mono: var(--font-jetbrains-mono);",
    "font-family: var(--font-plus-jakarta-sans), system-ui, sans-serif;",
  ]) {
    assert.ok(styles.includes(fragment), `missing CSS fragment ${fragment}`);
  }
});

test("exact font families, weights, files, hashes, and licenses are bundled", () => {
  assert.deepEqual(fontTokens.display.weights, [600, 700]);
  assert.deepEqual(fontTokens.sans.weights, [400, 500, 600]);
  assert.deepEqual(fontTokens.mono.weights, [600]);

  for (const family of provenance.fonts.families) {
    family.files.forEach((file: string, index: number) => {
      const path = join(packageRoot, file);
      assert.ok(existsSync(path), `missing font ${file}`);
      const hash = createHash("sha256").update(readFileSync(path)).digest("hex");
      assert.equal(hash, family.sha256[index]);
      assert.ok(fonts.includes(file.replace("assets/fonts/", "../assets/fonts/")));
    });
  }
  for (const license of provenance.fonts.licenses) {
    assert.ok(existsSync(join(packageRoot, license)), `missing license ${license}`);
    assert.match(readFileSync(join(packageRoot, license), "utf8"), /SIL OPEN FONT LICENSE/);
  }
});

test("component class patterns match original repeated classes", () => {
  assert.equal(containerClass, "mx-auto max-w-7xl px-4 sm:px-6 lg:px-8");
  assert.match(buttonClasses.primary, /rounded-md bg-accent/);
  assert.match(buttonClasses.primary, /hover:opacity-90 disabled:opacity-50/);
  assert.match(inputClasses.surface, /rounded-md border border-border bg-surface px-3 py-2 text-sm/);
  assert.match(inputClasses.backgroundMono, /bg-background.*font-mono/);
  assert.equal(cardClasses.form, "space-y-4 rounded-lg border border-border bg-surface p-6");
  assert.equal(tableClasses.wrapper, "overflow-x-auto rounded-lg border border-border bg-surface");
  assert.equal(tableClasses.head, "border-b border-border text-xs uppercase text-text-secondary");
  assert.match(navigationClasses.header, /sticky top-0 z-40.*bg-surface\/95 backdrop-blur/);
  assert.match(navigationClasses.mobileDrawer, /top-16 z-50.*shadow-lg/);
  assert.match(badgeClasses.warning, /font-mono text-xs text-warning/);
});

test("responsive breakpoints and icon conventions are recorded", () => {
  assert.deepEqual(breakpointTokens, {
    sm: "40rem",
    md: "48rem",
    lg: "64rem",
    xl: "80rem",
    "2xl": "96rem",
  });
  assert.equal(iconTokens.library, "lucide-react");
  assert.equal(iconTokens.originalVersion, "0.468.0");
  assert.equal(iconTokens.defaultSizeClass, "h-5 w-5");
  assert.equal(iconTokens.compactSizeClass, "h-4 w-4");
});

test("marketplace and SWIPECHAIN brand assets are excluded", () => {
  const packageJson = readFileSync(join(packageRoot, "package.json"), "utf8");
  const index = readFileSync(join(packageRoot, "src/index.tsx"), "utf8");
  assert.doesNotMatch(index, /SWIPECHAIN|gift-card|ShoppingBag|youtube/i);
  assert.doesNotMatch(packageJson, /swipechain/i);
  assert.ok(provenance.excludedAssets.some((asset: string) => asset.includes("public/brand")));
});
