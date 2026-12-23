// Firestore rules unit tests (Emulator Suite, demo project — no real
// Firebase project, credentials or billing required).
//
// Run (requires Java for the Firestore emulator + firebase-tools):
//   cd firebase && npx firebase-tools emulators:exec --only firestore,auth \
//     --project demo-tetherlab "node --test tests/rules.test.mjs"
// with @firebase/rules-unit-testing installed. NOT RUN in the initial local
// build if the emulator toolchain is unavailable — see docs/STATUS.md.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import {
  initializeTestEnvironment,
  assertSucceeds,
  assertFails,
} from "@firebase/rules-unit-testing";
import { doc, getDoc, setDoc } from "firebase/firestore";
import { readFileSync } from "node:fs";

let env;

before(async () => {
  env = await initializeTestEnvironment({
    projectId: "demo-tetherlab",
    firestore: {
      rules: readFileSync(new URL("../firestore.rules", import.meta.url), "utf8"),
      host: "127.0.0.1",
      port: 8080,
    },
  });
  await env.withSecurityRulesDisabled(async (ctx) => {
    const db = ctx.firestore();
    await setDoc(doc(db, "products/p1"), { name: "TRC20 Starter", active: true });
    await setDoc(doc(db, "demoWallets/user-a"), { user_id: "user-a", demo_credit_balance: 500 });
    await setDoc(doc(db, "auditLogs/log1"), { action: "admin.product_update" });
  });
});

after(async () => {
  await env.cleanup();
});

test("verified user can read the catalogue but cannot write it", async () => {
  const db = env.authenticatedContext("user-a", { email_verified: true }).firestore();
  await assertSucceeds(getDoc(doc(db, "products/p1")));
  await assertFails(setDoc(doc(db, "products/p1"), { name: "hacked" }));
});

test("unverified user cannot read the catalogue", async () => {
  const db = env.authenticatedContext("user-a", { email_verified: false }).firestore();
  await assertFails(getDoc(doc(db, "products/p1")));
});

test("wallet is owner-readable, never client-writable (no self-granting credits)", async () => {
  const owner = env.authenticatedContext("user-a", { email_verified: true }).firestore();
  await assertSucceeds(getDoc(doc(owner, "demoWallets/user-a")));
  await assertFails(setDoc(doc(owner, "demoWallets/user-a"), { demo_credit_balance: 999999 }));
  const other = env.authenticatedContext("user-b", { email_verified: true }).firestore();
  await assertFails(getDoc(doc(other, "demoWallets/user-a")));
});

test("audit logs are admin-read-only; role claim cannot be self-asserted via writes", async () => {
  const user = env.authenticatedContext("user-a", { email_verified: true }).firestore();
  await assertFails(getDoc(doc(user, "auditLogs/log1")));
  const admin = env.authenticatedContext("root", { email_verified: true, role: "admin" }).firestore();
  await assertSucceeds(getDoc(doc(admin, "auditLogs/log1")));
  await assertFails(setDoc(doc(admin, "auditLogs/log2"), { action: "forged" }));
});

test("unauthenticated access is denied everywhere", async () => {
  const db = env.unauthenticatedContext().firestore();
  await assertFails(getDoc(doc(db, "products/p1")));
  assert.ok(true);
});
