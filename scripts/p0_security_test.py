#!/usr/bin/env python3
"""Phase 6B P0 adversarial checks against a locally running API.

Usage:
  API_BASE=http://127.0.0.1:8799 python3 scripts/p0_security_test.py default
  API_BASE=... P0_EMAIL=... P0_PASSWORD=... python3 scripts/p0_security_test.py register
  API_BASE=... P0_EMAIL=... P0_PASSWORD=... python3 scripts/p0_security_test.py login

`default` expects a fresh store started with NO dev/test opt-ins (production
defaults): seeded logins must fail, test-payment simulation must be
unavailable, and webhook verification must fail closed. Optional env
P0_OLD_WEBHOOK_SECRET / P0_SEEDED_ADMIN_PASSWORD / P0_SEEDED_DEMO_PASSWORD
let a harness replay the exact pre-fix values without hard-coding them here.
Secret values are never printed.
"""
import hashlib
import hmac
import json
import os
import sys
import urllib.error
import urllib.request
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
        try:
            return e.code, json.loads(e.read() or b"{}")
        except Exception:
            return e.code, {}


def check(name, condition, detail=""):
    global passed, failed
    if condition:
        passed += 1
        print(f"PASS {name}")
    else:
        failed += 1
        print(f"FAIL {name} {detail}")


def sign(secret, raw):
    return hmac.new(secret.encode(), raw, hashlib.sha256).hexdigest()


def default_checks():
    status, health = call("GET", "/health")
    check("health ok", status == 200, str(status))
    status, cfg = call("GET", "/config/public")
    check("test payments reported disabled", cfg.get("test_payments_enabled") is False, str(cfg.get("test_payments_enabled")))

    # Seeded known accounts must not exist under production defaults.
    for label, email, pw_env in [
        ("admin", "admin@tetherlab.local", "P0_SEEDED_ADMIN_PASSWORD"),
        ("demo", "demo@tetherlab.local", "P0_SEEDED_DEMO_PASSWORD"),
    ]:
        pw = os.environ.get(pw_env, "not-the-password-1")
        status, _ = call("POST", "/auth/login", {"email": email, "password": pw})
        check(f"seeded {label} login rejected", status in (401, 403), str(status))

    # Register ordinary user; role-escalation fields must be ignored.
    email = f"p0-{uuid.uuid4().hex[:8]}@example.com"
    status, reg = call("POST", "/auth/register", {
        "full_name": "P0 Tester", "email": email, "password": "P0-Test-Pass-1",
        "role": "super_admin", "subscription_tier": "pro",
    })
    check("register ordinary user", status == 200, str(status))
    check("no role escalation via register", reg.get("user", {}).get("role") == "user")
    check("no pro via register", reg.get("user", {}).get("subscription_tier") == "free")
    check("password hash not in register response", "password_hash" not in json.dumps(reg))
    token = reg.get("token", "")

    status, _ = call("GET", "/admin/stats", token=token)
    check("ordinary user blocked from admin", status == 403, str(status))

    # Invoice + attempts to self-grant Pro.
    status, plans = call("GET", "/payments/plans", token=token)
    plan = plans["items"][0]
    status, inv = call("POST", "/payments/invoices",
                       {"plan_id": plan["id"], "network": "trc20"},
                       token=token, headers={"idempotency-key": str(uuid.uuid4())})
    check("invoice created", status == 200, str(status))
    invoice = inv["invoice"]
    check("no fabricated payment address", invoice["payment_address"] is None)

    status, _ = call("POST", f"/payments/invoices/{invoice['id']}/simulate-verified-webhook",
                     {}, token=token)
    check("test-payment simulation unavailable by default", status in (403, 404), str(status))

    payload = json.dumps({"reference": invoice["reference"], "status": "paid",
                          "amount": invoice["amount"], "currency": invoice["currency"]}).encode()
    status, _ = call("POST", "/payments/webhook/local_test_double", raw=payload)
    check("unsigned webhook rejected", status in (401, 503), str(status))
    status, _ = call("POST", "/payments/webhook/local_test_double", raw=payload,
                     headers={"x-tetherlab-signature": sign("wrong-secret", payload)})
    check("wrong-secret webhook rejected", status in (401, 503), str(status))
    old = os.environ.get("P0_OLD_WEBHOOK_SECRET")
    if old:
        status, _ = call("POST", "/payments/webhook/local_test_double", raw=payload,
                         headers={"x-tetherlab-signature": sign(old, payload)})
        check("old fallback secret no longer verifies", status in (401, 503), str(status))

    status, me = call("GET", "/auth/me", token=token)
    check("still free tier after all attempts", me["user"]["subscription_tier"] == "free")


def register():
    email, pw = os.environ["P0_EMAIL"], os.environ["P0_PASSWORD"]
    status, reg = call("POST", "/auth/register",
                       {"full_name": "Restart Tester", "email": email, "password": pw})
    check("register for restart test", status == 200, str(status))
    check("hash absent from response", "password_hash" not in json.dumps(reg))


def login():
    email, pw = os.environ["P0_EMAIL"], os.environ["P0_PASSWORD"]
    status, res = call("POST", "/auth/login", {"email": email, "password": pw})
    check("login after restart with correct password", status == 200, str(status))
    check("hash absent from login response", "password_hash" not in json.dumps(res))
    status, _ = call("POST", "/auth/login", {"email": email, "password": pw + "-wrong"})
    check("wrong password rejected after restart", status == 401, str(status))


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "default"
    {"default": default_checks, "register": register, "login": login}[mode]()
    print(f"\n{passed} passed, {failed} failed")
    sys.exit(1 if failed else 0)
