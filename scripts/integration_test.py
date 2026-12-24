#!/usr/bin/env python3
"""TETHERLAB API integration tests against a locally running API.

Usage: API_BASE=http://127.0.0.1:8799 python3 scripts/integration_test.py
Expects a fresh empty store started in explicit test mode
(TETHERLAB_ENV=test, ALLOW_TEST_PAYMENTS=1, PAYMENT_WEBHOOK_SECRET set)
with the first admin created via offline bootstrap and
TEST_ADMIN_EMAIL/TEST_ADMIN_PASSWORD matching it. No credentials are
hard-coded here.
"""
import json
import os
import sys
import urllib.request
import urllib.error
import uuid

BASE = os.environ.get("API_BASE", "http://127.0.0.1:8799")
passed = failed = 0


def call(method, path, body=None, token=None, headers=None, raw=None):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(BASE + path, data=data, method=method)
    req.add_header("content-type", "application/json")
    if token:
        req.add_header("authorization", f"Bearer {token}")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=10) as res:
            return res.status, json.loads(res.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def check(name, condition, detail=""):
    global passed, failed
    if condition:
        passed += 1
        print(f"PASS {name}")
    else:
        failed += 1
        print(f"FAIL {name} {detail}")


# Health + public config
status, health = call("GET", "/health")
check("health ok", status == 200 and health["status"] == "ok", str(health))
check("payment provider is labelled test double",
      health["payment_provider_is_test_double"] is True)
status, cfg = call("GET", "/config/public")
check("public config networks=3", len(cfg["networks"]) == 3)
check("broadcast unavailable on every network",
      all(n["broadcast_available"] is False for n in cfg["networks"]))
check("no invented Sepolia/BSC USDT contract",
      all(n["official_test_token_contract"] is None
          for n in cfg["networks"] if n["id"] in ("erc20", "bep20")))

# Register a fresh user
email = f"itest-{uuid.uuid4().hex[:8]}@example.com"
status, reg = call("POST", "/auth/register",
                   {"full_name": "Integration Tester", "email": email,
                    "password": "Integration-1"})
check("register", status == 200 and reg["token"], str(reg))
token = reg["token"]
check("new account starts at 0 credits",
      call("GET", "/wallet", token=token)[1]["wallet"]["demo_credit_balance"] == 0)
status, dash = call("GET", "/dashboard", token=token)
check("new account dashboard is empty",
      dash["total_simulation_runs"] == 0
      and dash["total_simulated_usdt_volume"] == 0
      and dash["recent_simulations"] == [])
status, notifs = call("GET", "/notifications", token=token)
check("new account has no notifications", notifs["total"] == 0, str(notifs))
status, anns = call("GET", "/announcements", token=token)
check("no seeded announcements", anns["items"] == [], str(anns))

# Weak password + duplicate email rejected
status, _ = call("POST", "/auth/register",
                 {"full_name": "X Y", "email": f"w-{uuid.uuid4().hex[:6]}@example.com",
                  "password": "short"})
check("weak password rejected", status == 400)
status, _ = call("POST", "/auth/register",
                 {"full_name": "Dup User", "email": email, "password": "Integration-1"})
check("duplicate email rejected generically", status == 400)

# Catalogue: no demo data seeded; admin creates real products.
status, products = call("GET", "/catalogue/products?page_size=50", token=token)
check("no demo products", products["total"] == 0, str(products["total"]))

# Admin (offline-bootstrap account) grants test credits: accounts start
# empty, so a run needs an explicit grant first.
admin_email = os.environ.get("TEST_ADMIN_EMAIL", "")
admin_password = os.environ.get("TEST_ADMIN_PASSWORD", "")
if not admin_email or not admin_password:
    print("FAIL TEST_ADMIN_EMAIL/TEST_ADMIN_PASSWORD must be set")
    sys.exit(1)
status, admin = call("POST", "/auth/login",
                     {"email": admin_email, "password": admin_password})
check("admin login", status == 200 and admin["user"]["role"] == "super_admin")
atoken = admin["token"]
status, granted = call("POST", "/admin/credits/adjust",
                       {"user_id": reg["user"]["id"], "amount": 500,
                        "reason": "integration test grant"}, token=atoken,
                       headers={"Idempotency-Key": str(uuid.uuid4())})
check("admin grants credits to empty account",
      status == 200 and granted["wallet"]["demo_credit_balance"] == 500,
      str(granted))

status, created = call("POST", "/admin/products",
                       {"name": "Integration Pack", "network": "trc20",
                        "simulated_usdt_amount": 1000, "demo_credit_cost": 60,
                        "description": "admin-created", "icon": "zap"}, token=atoken)
check("admin creates product", status == 200, str(created))
product = created["product"]
# + idempotency
key = str(uuid.uuid4())
status, run1 = call("POST", "/simulations", {"product_id": product["id"]},
                    token=token, headers={"idempotency-key": key})
check("runs", status == 200 and run1["run"]["mode"] == "local_simulation")
check("reference is not a hash", run1["run"]["reference"].startswith("TL-"))
balance_after = run1["wallet"]["demo_credit_balance"]
status, run2 = call("POST", "/simulations", {"product_id": product["id"]},
                    token=token, headers={"idempotency-key": key})
check("idempotent replay: same run, no double debit",
      run2["run"]["id"] == run1["run"]["id"]
      and run2["wallet"]["demo_credit_balance"] == balance_after)
status, _ = call("POST", "/simulations", {"product_id": product["id"]}, token=token)
check("missing idempotency key rejected", status == 400)

# RBAC: normal user cannot use admin API
status, _ = call("GET", "/admin/stats", token=token)
check("user blocked from admin API", status == 403)
status, _ = call("GET", "/dashboard")
check("unauthenticated blocked", status == 401)

# Admin flow
status, stats = call("GET", "/admin/stats", token=atoken)
check("admin stats", status == 200 and stats["product_count"] == 1)

# Remote catalogue control: edit cost, verify user sees it, restore
status, edited = call("PATCH", f"/admin/products/{product['id']}",
                      {"demo_credit_cost": 61}, token=atoken)
check("admin edits product", status == 200 and edited["product"]["demo_credit_cost"] == 61)
status, seen = call("GET", "/catalogue/products?page_size=50", token=token)
check("desktop catalogue reflects admin edit without rebuild",
      any(p["id"] == product["id"] and p["demo_credit_cost"] == 61 for p in seen["items"]))
call("PATCH", f"/admin/products/{product['id']}",
     {"demo_credit_cost": product["demo_credit_cost"]}, token=atoken)

# Credit purchase -> approve -> ledger (1 USDT = 1 credit; admin sets the
# payment wallet first, user submits tx hash + screenshot evidence)
status, settings = call("PATCH", "/admin/settings",
                        {"payment_wallet_address": "TIntegrationTestWalletAddress123456",
                         "payment_wallet_network": "TRC20"},
                        token=atoken)
check("payment wallet configured", status == 200
      and settings["settings"]["payment_wallet_network"] == "TRC20")
PNG_1X1 = ("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1s"
           "AAAAASUVORK5CYII=")
status, req = call("POST", "/wallet/credit-requests",
                   {"amount": 300, "reason": "integration test top-up",
                    "tx_hash": "a" * 64, "screenshot_base64": PNG_1X1,
                    "screenshot_mime": "image/png"},
                   token=token, headers={"idempotency-key": str(uuid.uuid4())})
check("credit request created", status == 200 and req["request"]["status"] == "pending"
      and req["request"]["usdt_amount"] == 300 and req["request"]["has_screenshot"])
status, reviewed = call("POST", f"/admin/credit-requests/{req['request']['id']}/review",
                        {"approve": True, "note": "ok"}, token=atoken)
check("credit request approved", reviewed["request"]["status"] == "approved")
status, wallet = call("GET", "/wallet", token=token)
check("balance increased by approved amount",
      wallet["wallet"]["demo_credit_balance"] == balance_after + 300)

# Payments: invoice, no invented address, manual approve impossible,
# bad webhook signature rejected, signed test webhook grants Pro.
status, plans = call("GET", "/payments/plans", token=token)
check("no demo plans", plans["items"] == [], str(plans))
status, created_plan = call("POST", "/admin/subscription-plans",
                            {"name": "Integration Pro", "duration_days": 30,
                             "price_credits": 10}, token=atoken)
plan = created_plan["plan"]
status, plans = call("GET", "/payments/plans", token=token)
status, inv = call("POST", "/payments/invoices",
                   {"plan_id": plan["id"], "network": "trc20"},
                   token=token, headers={"idempotency-key": str(uuid.uuid4())})
invoice = inv["invoice"]
check("invoice created via test double", status == 200 and invoice["provider_is_test_double"])
check("no fabricated payment address", invoice["payment_address"] is None)
status, _ = call("POST", f"/admin/payments/{invoice['id']}/review",
                 {"action": "approve", "note": "manual"}, token=atoken)
check("admin manual approve is impossible", status == 400)
payload = json.dumps({"reference": invoice["reference"], "status": "paid",
                      "amount": invoice["amount"],
                      "currency": invoice["currency"]}).encode()
status, _ = call("POST", "/payments/webhook/local_test_double", raw=payload,
                 headers={"x-tetherlab-signature": "00"})
check("bad webhook signature rejected", status == 401)
status, me = call("GET", "/auth/me", token=token)
check("still free tier before verified payment", me["user"]["subscription_tier"] == "free")
status, sim = call("POST", f"/payments/invoices/{invoice['id']}/simulate-verified-webhook",
                   {}, token=token)
check("signed test webhook verifies", status == 200 and sim["invoice"]["status"] == "verified_paid")
status, me = call("GET", "/auth/me", token=token)
check("Pro granted only after verification", me["user"]["subscription_tier"] == "pro")

# Suspension blocks login + existing token use is checked per request
status, users = call("GET", f"/admin/users?search={email}", token=atoken)
uid = users["items"][0]["id"]
call("PATCH", f"/admin/users/{uid}", {"status": "suspended"}, token=atoken)
status, _ = call("POST", "/auth/login", {"email": email, "password": "Integration-1"})
check("suspended user cannot log in", status == 403)
status, _ = call("GET", "/auth/me", token=token)
check("suspended user's token rejected", status in (401, 403))
call("PATCH", f"/admin/users/{uid}", {"status": "active"}, token=atoken)

# Audit log captured privileged actions
status, audit = call("GET", "/admin/audit-logs?page_size=50", token=atoken)
actions = {e["action"] for e in audit["items"]}
check("audit log records admin + payment events",
      {"admin.product_update", "admin.credit_request_review",
       "payment.verified_paid"} <= actions, str(actions))

print(f"\n{passed} passed, {failed} failed")
sys.exit(1 if failed else 0)
