import { test } from "node:test";
import assert from "node:assert/strict";
import { formatSimulatedUsdt, formatDemoCredits, isValidEmail, passwordIssues } from "../src/format.ts";
import { newIdempotencyKey } from "../src/client.ts";

test("simulated amounts always carry the fictional qualifier", () => {
  assert.equal(formatSimulatedUsdt(1000), "1,000 simulated USDT");
  assert.equal(formatDemoCredits(60), "60 demo credits");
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
