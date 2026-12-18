import { test } from "node:test";
import assert from "node:assert/strict";
import { formatSimulatedUsdt, formatDemoCredits, isValidEmail, passwordIssues } from "../src/format.ts";
import { newIdempotencyKey } from "../src/client.ts";

test("amounts always carry the fictional qualifier", () => {
  assert.equal(formatSimulatedUsdt(1000), "1,000 USDT");
  assert.equal(formatDemoCredits(60), "60 credits");
});

test("email validation", () => {
  assert.equal(isValidEmail("a@b.co"), true);
  assert.equal(isValidEmail("nope"), false);
  assert.equal(isValidEmail("a@b"), false);
});

test("password policy", () => {
  assert.deepEqual(passwordIssues("Short1"), ["at least 10 characters"]);
  assert.deepEqual(passwordIssues("LongEnough1"), []);
  assert.ok(passwordIssues("alllowercase1").includes("an uppercase letter"));
});

test("idempotency keys are unique", () => {
  const keys = new Set(Array.from({ length: 100 }, () => newIdempotencyKey()));
  assert.equal(keys.size, 100);
});

import {
  auditTargetLabel, avatarInitials, ledgerEntryLabel, pluralize, verificationLabel,
} from "../src/format.ts";

test("avatar initials strip non-letters, max two", () => {
  assert.equal(avatarInitials("User (data)"), "U");
  assert.equal(avatarInitials("Ada Lovelace Byron"), "AL");
  assert.equal(avatarInitials("  (ada)  lovelace "), "L");
  assert.equal(avatarInitials(""), "");
});

test("ledger, audit and verification labels are friendly", () => {
  assert.equal(ledgerEntryLabel("simulation_spend"), "Run spend");
  assert.equal(ledgerEntryLabel("admin_grant"), "Admin grant");
  assert.equal(ledgerEntryLabel("admin_deduct"), "Admin deduction");
  assert.equal(ledgerEntryLabel("refund_simulation"), "Run refund");
  assert.equal(auditTargetLabel("demo_wallet"), "wallet");
  assert.equal(verificationLabel("unverified"), "Unverified");
  assert.equal(verificationLabel("webhook_verified"), "Webhook verified");
});

test("pluralize handles one vs many", () => {
  assert.equal(pluralize(1, "run"), "1 run");
  assert.equal(pluralize(2, "run"), "2 runs");
  assert.equal(pluralize(0, "run"), "0 runs");
});
