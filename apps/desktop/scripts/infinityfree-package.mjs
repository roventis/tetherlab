#!/usr/bin/env node
/**
 * Phase 6E InfinityFree packaging for the TETHERLAB website (apps/desktop).
 *
 * Builds the production bundle, scans it for material that must never ship
 * (loopback API URLs, seeded dev credentials, test-payment simulation,
 * private keys / client secrets), and writes a sha256 manifest.
 * It performs NO upload. Upload is a manual owner step (see the deploy doc
 * in the Phase 6E evidence folder).
 *
 * Usage:
 *   VITE_API_BASE_URL=https://api.your-domain.example \
 *     node scripts/infinityfree-package.mjs [--evidence <dir>] [--skip-build]
 *
 * The API URL must be explicit, HTTPS and non-loopback (fail closed).
 * For a local scan-only run, https://api.example.invalid is accepted and
 * clearly labelled as a placeholder in the manifest.
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const appRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const distDir = join(appRoot, "dist");
const args = process.argv.slice(2);
const skipBuild = args.includes("--skip-build");
const evidenceIdx = args.indexOf("--evidence");
const evidenceDir = evidenceIdx >= 0 ? args[evidenceIdx + 1] : null;

const apiUrl = (process.env.VITE_API_BASE_URL ?? process.env.VITE_API_URL ?? "").trim();
function fail(message) {
  console.error(`[infinityfree] ERROR: ${message}`);
  process.exit(1);
}
if (!apiUrl) fail("VITE_API_BASE_URL is not set. Production packaging requires an explicit HTTPS API URL.");
let parsed;
try {
  parsed = new URL(apiUrl);
} catch {
  fail("VITE_API_BASE_URL is not a valid URL.");
}
const host = parsed.hostname.toLowerCase();
const loopback =
  host === "localhost" || host.endsWith(".localhost") || host === "::1" ||
  host === "0.0.0.0" || /^127(?:\.\d{1,3}){3}$/.test(host);
if (parsed.protocol !== "https:" || loopback) {
  fail("VITE_API_BASE_URL must be a non-loopback HTTPS URL for production packaging.");
}
const placeholder = host.endsWith(".invalid");

if (!skipBuild) {
  console.log(`[infinityfree] building with VITE_API_BASE_URL=${apiUrl}${placeholder ? " (PLACEHOLDER)" : ""}`);
  execFileSync("npm", ["run", "build"], {
    cwd: appRoot,
    stdio: "inherit",
    env: { ...process.env, VITE_API_BASE_URL: apiUrl },
  });
}
if (!existsSync(join(distDir, "index.html"))) fail("dist/index.html missing; build first.");
if (!existsSync(join(distDir, ".htaccess"))) {
  fail("dist/.htaccess missing; public/.htaccess must be copied by the build.");
}

function walk(dir) {
  return readdirSync(dir).flatMap((entry) => {
    const path = join(dir, entry);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}
const files = walk(distDir).sort();

/* Scan: patterns that must never appear in a shipped bundle. Educational
 * copy mentioning "seed phrase" is expected and is NOT a hit; actual key
 * material / secrets / dev credentials are. */
const SCAN = [
  ["loopback-url", /https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])/i],
  ["seeded-dev-credential", /TetherLab-(?:Demo|Dev-Admin)-1|demo@tetherlab\.local|admin@tetherlab\.local/],
  ["test-payment-simulation", /simulate-verified-webhook|Simulate verified test webhook/],
  ["private-key-material", /-----BEGIN (?:RSA |EC )?PRIVATE KEY-----/],
  ["google-client-secret", /GOCSPX-[A-Za-z0-9_-]+/],
  ["aws-style-secret", /AKIA[0-9A-Z]{16}/],
  ["web-storage-token", /(?:localStorage|sessionStorage)\.(?:getItem|setItem)/],
];
const hits = [];
for (const file of files) {
  if (!/\.(?:js|css|html|json|txt|map)$/.test(file) && !file.endsWith(".htaccess")) continue;
  const text = readFileSync(file, "utf8");
  for (const [name, pattern] of SCAN) {
    if (pattern.test(text)) hits.push(`${name}: ${relative(distDir, file)}`);
  }
}

let total = 0;
const lines = files.map((file) => {
  const bytes = readFileSync(file);
  total += bytes.length;
  const sha = createHash("sha256").update(bytes).digest("hex");
  return `${sha}  ${String(bytes.length).padStart(9)}  ${relative(distDir, file)}`;
});
const manifest = [
  "TETHERLAB website — InfinityFree upload manifest (Phase 6E)",
  `built: ${new Date().toISOString()}`,
  `api_base_url: ${apiUrl}${placeholder ? "  <-- PLACEHOLDER, rebuild with the real API origin before upload" : ""}`,
  `files: ${files.length}`,
  `total_bytes: ${total}`,
  `scan: ${hits.length === 0 ? "PASS (no loopback/dev-credential/test-payment/secret hits)" : "FAIL"}`,
  ...hits.map((h) => `scan_hit: ${h}`),
  "",
  "sha256  bytes  path (relative to dist/, upload contents to document root)",
  ...lines,
  "",
].join("\n");

console.log(manifest);
if (evidenceDir) {
  mkdirSync(evidenceDir, { recursive: true });
  const out = join(evidenceDir, "infinityfree-upload-manifest.txt");
  writeFileSync(out, manifest);
  console.log(`[infinityfree] manifest written to ${out}`);
}
if (hits.length > 0) fail(`bundle scan failed with ${hits.length} hit(s); do not upload.`);
console.log("[infinityfree] OK — no upload performed.");
