// Seed the six catalogue packages + network config into Firestore.
// Emulator-first: defaults to the local Firestore emulator with a demo
// project id (no real Firebase project, credentials or billing).
//
//   FIRESTORE_EMULATOR_HOST=127.0.0.1:8080 FIRESTORE_PROJECT_ID=demo-tetherlab \
//     node scripts/seed-firestore.mjs
//
// Production use requires a real project + server-side credentials and is
// NOT authorized by the local build. All seeded values are fictional
// demonstration data (simulated USDT / demo credits).
const host = process.env.FIRESTORE_EMULATOR_HOST;
const project = process.env.FIRESTORE_PROJECT_ID ?? "demo-tetherlab";
if (!host) {
  console.error("Refusing to seed without FIRESTORE_EMULATOR_HOST (local emulator only in this build).");
  process.exit(2);
}
const base = `http://${host}/v1/projects/${project}/databases/(default)/documents`;

function value(v) {
  if (v === null) return { nullValue: null };
  if (typeof v === "boolean") return { booleanValue: v };
  if (typeof v === "number") return Number.isInteger(v) ? { integerValue: String(v) } : { doubleValue: v };
  return { stringValue: String(v) };
}
async function put(collection, id, fields) {
  const body = { fields: Object.fromEntries(Object.entries(fields).map(([k, v]) => [k, value(v)])) };
  const res = await fetch(`${base}/${collection}/${id}`, {
    method: "PATCH",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(`${collection}/${id}: ${res.status} ${await res.text()}`);
  console.log(`seeded ${collection}/${id}`);
}

const products = [
  ["trc20-starter", "TRC20 Starter Simulation", "trc20", 1000, 60, 1],
  ["trc20-volume", "TRC20 Volume Simulation", "trc20", 5000, 250, 2],
  ["erc20-starter", "ERC20 Starter Simulation", "erc20", 1000, 75, 3],
  ["erc20-volume", "ERC20 Volume Simulation", "erc20", 5000, 320, 4],
  ["bep20-starter", "BEP20 Starter Simulation", "bep20", 1000, 55, 5],
  ["bep20-volume", "BEP20 Volume Simulation", "bep20", 5000, 230, 6],
];
for (const [id, name, network, amount, cost, sort] of products) {
  await put("products", id, {
    name, network, simulated_usdt_amount: amount, demo_credit_cost: cost,
    description: "Local simulation package. Fictional values, no blockchain interaction.",
    icon: "zap", active: true, sort_order: sort,
  });
}
console.log("Done. Demonstration data only — simulated USDT and demo credits are fictional.");
