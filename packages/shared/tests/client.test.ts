import { test } from "node:test";
import assert from "node:assert/strict";
import { ApiError, TetherLabApi, resolveApiBase } from "../src/client.ts";

type Call = { url: string; init: RequestInit };

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function mockFetch(handler: (call: Call, n: number) => Response | Promise<Response>) {
  const calls: Call[] = [];
  const fetchImpl = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call = { url: String(input), init: init ?? {} };
    calls.push(call);
    return handler(call, calls.length);
  }) as typeof fetch;
  return { calls, fetchImpl };
}

const user = { id: "u1", email: "a@b.co" };

test("resolveApiBase: dev default, production fail-closed", () => {
  assert.equal(resolveApiBase(undefined, false, "http://127.0.0.1:8787"), "http://127.0.0.1:8787");
  assert.throws(() => resolveApiBase(undefined, false), /VITE_API_URL is not set/);
  assert.equal(resolveApiBase("https://api.example.invalid/", true), "https://api.example.invalid");
  assert.throws(() => resolveApiBase(undefined, true), /VITE_API_URL is not set/);
  assert.throws(() => resolveApiBase("http://127.0.0.1:8787", true), /non-loopback HTTPS/);
  assert.throws(() => resolveApiBase("https://localhost:8787", true), /non-loopback HTTPS/);
  assert.throws(() => resolveApiBase("http://api.example.com", true), /non-loopback HTTPS/);
  assert.throws(() => resolveApiBase("not a url", true), /not a valid URL/);
  assert.equal(resolveApiBase("/api", true), "/api");
  assert.equal(resolveApiBase("/api/", true), "/api");
  assert.throws(() => resolveApiBase("//evil.example/api", true), /not a valid URL|non-loopback/);
});

test("browser login sends client_type, includes credentials, token in memory", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(200, { token: "access-1", user, expires_in: 900 }),
  );
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  const res = await api.login("a@b.co", "pw");
  assert.equal(res.token, "access-1");
  assert.equal(api.getAccessToken(), "access-1");
  assert.equal(calls[0]?.init.credentials, "include");
  assert.deepEqual(JSON.parse(String(calls[0]?.init.body)), {
    email: "a@b.co",
    password: "pw",
    client_type: "browser",
  });
});

test("browser refresh uses cookie + CSRF header and no body token", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(200, { token: "access-2", user, expires_in: 900 }),
  );
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  await api.refresh();
  const headers = calls[0]?.init.headers as Record<string, string>;
  assert.equal(headers["x-tetherlab-csrf"], "1");
  assert.equal(headers["authorization"], undefined);
  assert.equal(calls[0]?.init.credentials, "include");
  assert.deepEqual(JSON.parse(String(calls[0]?.init.body)), {});
  assert.equal(api.getAccessToken(), "access-2");
});

test("tauri refresh sends refresh_token and omits credentials", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(200, { token: "access-3", user, expires_in: 900, refresh_token: "rotated" }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "tauri",
  });
  const res = await api.refresh("stored-refresh");
  assert.equal(res.refresh_token, "rotated");
  assert.equal(calls[0]?.init.credentials, "omit");
  assert.deepEqual(JSON.parse(String(calls[0]?.init.body)), {
    refresh_token: "stored-refresh",
  });
});

test("concurrent 401s share one refresh (single-flight) and retry GETs once", async () => {
  let refreshCalls = 0;
  const { calls, fetchImpl } = mockFetch((call) => {
    const auth = (call.init.headers as Record<string, string>)["authorization"];
    if (auth === "Bearer fresh") return jsonResponse(200, { ok: true });
    return jsonResponse(401, { error: { code: "unauthorized", message: "expired" } });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "stale",
    onRefresh: async () => {
      refreshCalls += 1;
      await new Promise((r) => setTimeout(r, 20));
      api.setAccessToken("fresh", 900);
      return true;
    },
  });
  const [a, b] = await Promise.all([api.me(), api.wallet()]);
  assert.deepEqual(a, { ok: true });
  assert.deepEqual(b, { ok: true });
  assert.equal(refreshCalls, 1);
  assert.equal(calls.length, 4); // 2 initial + 2 retries
});

test("mutation without idempotency key is never replayed after refresh", async () => {
  let refreshCalls = 0;
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(401, { error: { code: "unauthorized", message: "expired" } }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "stale",
    onRefresh: async () => {
      refreshCalls += 1;
      api.setAccessToken("fresh", 900);
      return true;
    },
  });
  await assert.rejects(
    () => api.updateMe("New Name"),
    (e: unknown) => e instanceof ApiError && e.status === 401,
  );
  assert.equal(refreshCalls, 1);
  assert.equal(calls.length, 1); // original only, no replay
  assert.equal(api.getAccessToken(), "fresh"); // session itself recovered
});

test("mutation with idempotency key is replayed once with the same key", async () => {
  const { calls, fetchImpl } = mockFetch((call) => {
    const auth = (call.init.headers as Record<string, string>)["authorization"];
    if (auth === "Bearer fresh") return jsonResponse(200, { ok: true });
    return jsonResponse(401, { error: { code: "unauthorized", message: "expired" } });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "stale",
    onRefresh: async () => {
      api.setAccessToken("fresh", 900);
      return true;
    },
  });
  const res = await api.requestCredits(100, "test", "idem-123");
  assert.deepEqual(res, { ok: true });
  assert.equal(calls.length, 2);
  for (const call of calls) {
    assert.equal(
      (call.init.headers as Record<string, string>)["idempotency-key"],
      "idem-123",
    );
  }
});

test("failed refresh clears token, notifies session-expired once per request, no loop", async () => {
  let expiredCalls = 0;
  const { calls, fetchImpl } = mockFetch((call) => {
    if (call.url.endsWith("/auth/refresh")) {
      return jsonResponse(401, { error: { code: "unauthorized", message: "no session" } });
    }
    return jsonResponse(401, { error: { code: "unauthorized", message: "expired" } });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "stale",
    onSessionExpired: () => {
      expiredCalls += 1;
    },
  });
  await assert.rejects(() => api.me(), (e: unknown) => e instanceof ApiError && e.status === 401);
  assert.equal(api.getAccessToken(), null);
  assert.equal(expiredCalls, 1);
  // /auth/me + exactly one /auth/refresh; refresh 401 does not recurse.
  assert.equal(calls.length, 2);
});

test("auth endpoints never trigger refresh retry", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(401, { error: { code: "unauthorized", message: "bad credentials" } }),
  );
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  await assert.rejects(() => api.login("a@b.co", "wrong"));
  assert.equal(calls.length, 1);
});

test("non-JSON success body is a safe invalid_response error", async () => {
  const { fetchImpl } = mockFetch(() => new Response("<html>oops</html>", { status: 200 }));
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  await assert.rejects(
    () => api.health(),
    (e: unknown) => e instanceof ApiError && e.code === "invalid_response",
  );
});

test("request timeout aborts with request_timeout", async () => {
  const fetchImpl = ((_input: RequestInfo | URL, init?: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init?.signal?.addEventListener("abort", () =>
        reject(new DOMException("aborted", "AbortError")),
      );
    })) as typeof fetch;
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    timeoutMs: 20,
  });
  await assert.rejects(
    () => api.health(),
    (e: unknown) => e instanceof ApiError && e.code === "request_timeout",
  );
});

test("SSE streams with Authorization header, parses events, no query token", async () => {
  const { calls, fetchImpl } = mockFetch(() => {
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(
          new TextEncoder().encode(": keepalive\n\nevent: update\ndata: {\"x\":1}\n\n"),
        );
        controller.close();
      },
    });
    return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-9",
  });
  const controller = new AbortController();
  const events: Array<[string, string]> = [];
  const done = api.subscribeEvents({
    signal: controller.signal,
    onEvent: (event, data) => {
      events.push([event, data]);
      controller.abort();
    },
  });
  await done;
  assert.deepEqual(events, [["update", "{\"x\":1}"]]);
  assert.equal(calls[0]?.url, "https://api.example.invalid/events");
  assert.equal(
    (calls[0]?.init.headers as Record<string, string>)["authorization"],
    "Bearer access-9",
  );
});

test("SSE short-lived clean stream keeps connected, no offline flap, poll cadence", async () => {
  // PHP shared hosting ends /events immediately after `connected`.
  const { calls, fetchImpl } = mockFetch(() => {
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(new TextEncoder().encode("event: connected\ndata: ok\n\n"));
        controller.close();
      },
    });
    return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
  });
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl, accessToken: "access-9" });
  const controller = new AbortController();
  const statuses: boolean[] = [];
  const done = api.subscribeEvents({
    signal: controller.signal,
    onEvent: () => undefined,
    onStatus: (c) => statuses.push(c),
  });
  await new Promise((r) => setTimeout(r, 300));
  controller.abort();
  await done;
  assert.deepEqual(statuses, [true]); // never flapped offline
  assert.equal(calls.length, 1); // 30s poll cadence, no 1s reconnect loop
});

test("SSE 401 refreshes once and reconnects with fresh token; second 401 stops", async () => {
  let refreshCalls = 0;
  let expiredCalls = 0;
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(401, { error: { code: "unauthorized", message: "expired" } }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "stale",
    onRefresh: async () => {
      refreshCalls += 1;
      api.setAccessToken("fresh", 900);
      return true;
    },
    onSessionExpired: () => {
      expiredCalls += 1;
    },
  });
  const controller = new AbortController();
  await api.subscribeEvents({ signal: controller.signal, onEvent: () => undefined });
  assert.equal(refreshCalls, 1);
  assert.equal(calls.length, 2);
  assert.equal(
    (calls[1]?.init.headers as Record<string, string>)["authorization"],
    "Bearer fresh",
  );
  assert.ok(expiredCalls >= 1);
  assert.equal(api.getAccessToken(), null);
});

test("logout/logoutAll/resetPassword hit the contract endpoints", async () => {
  const { calls, fetchImpl } = mockFetch(() => jsonResponse(200, { message: "ok" }));
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-1",
  });
  await api.resetPassword("tok", "NewPassword1");
  await api.logout();
  assert.equal(api.getAccessToken(), null);
  api.setAccessToken("access-2");
  await api.logoutAll();
  assert.deepEqual(
    calls.map((c) => new URL(c.url).pathname),
    ["/auth/reset-password", "/auth/logout", "/auth/logout-all"],
  );
  assert.deepEqual(JSON.parse(String(calls[0]?.init.body)), {
    token: "tok",
    new_password: "NewPassword1",
  });
  assert.equal(
    (calls[1]?.init.headers as Record<string, string>)["x-tetherlab-csrf"],
    "1",
  );
  // Desktop is the default app; session endpoints carry the app header.
  assert.equal(
    (calls[1]?.init.headers as Record<string, string>)["x-tetherlab-app"],
    "desktop",
  );
  assert.equal(
    (calls[2]?.init.headers as Record<string, string>)["x-tetherlab-app"],
    "desktop",
  );
});

test("admin-browser login/session send client_type; refresh/logout carry app=admin", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(200, { token: "access-1", user, expires_in: 900 }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "admin-browser",
    app: "admin",
  });
  await api.login("a@b.co", "pw", "admin-browser");
  await api.session("admin-browser", "firebase-id-token");
  await api.refresh();
  await api.logout();
  await api.logoutAll();
  assert.deepEqual(
    calls.map((c) => new URL(c.url).pathname),
    ["/auth/login", "/auth/session", "/auth/refresh", "/auth/logout", "/auth/logout-all"],
  );
  assert.equal(JSON.parse(String(calls[0]?.init.body)).client_type, "admin-browser");
  assert.equal(JSON.parse(String(calls[1]?.init.body)).client_type, "admin-browser");
  for (const call of calls) assert.equal(call.init.credentials, "include");
  for (const call of calls.slice(2)) {
    const headers = call.init.headers as Record<string, string>;
    assert.equal(headers["x-tetherlab-app"], "admin");
    assert.equal(headers["x-tetherlab-csrf"], "1");
    assert.deepEqual(JSON.parse(String(call.init.body)), {});
  }
});

test("app defaults from clientType; tauri session calls still carry app header", async () => {
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(200, { token: "access-1", user, expires_in: 900, refresh_token: "rotated" }),
  );
  const admin = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "admin-browser",
  });
  assert.equal(admin.app, "admin");
  const tauri = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "tauri",
    app: "desktop",
  });
  await tauri.refresh("stored-refresh");
  await tauri.logout("rotated");
  for (const call of calls) {
    const headers = call.init.headers as Record<string, string>;
    assert.equal(headers["x-tetherlab-app"], "desktop");
    assert.equal(headers["x-tetherlab-csrf"], undefined);
    assert.equal(call.init.credentials, "omit");
  }
});

test("change-password 401 never triggers refresh", async () => {
  let refreshCalls = 0;
  const { calls, fetchImpl } = mockFetch(() =>
    jsonResponse(401, { error: { code: "unauthorized", message: "wrong password" } }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-1",
    onRefresh: async () => {
      refreshCalls += 1;
      return true;
    },
  });
  await assert.rejects(
    () => api.changePassword("wrong", "NewPassword1"),
    (e: unknown) => e instanceof ApiError && e.status === 401,
  );
  assert.equal(refreshCalls, 0);
  assert.equal(calls.length, 1);
});

test("refresh 409 refresh_conflict retries once inside the single-flight", async () => {
  let refreshAttempts = 0;
  const { fetchImpl } = mockFetch((call) => {
    assert.ok(call.url.endsWith("/auth/refresh"));
    refreshAttempts += 1;
    if (refreshAttempts === 1) {
      return jsonResponse(409, {
        error: { code: "refresh_conflict", message: "another tab refreshed" },
      });
    }
    return jsonResponse(200, { token: "access-fresh", user, expires_in: 900 });
  });
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  const [a, b] = await Promise.all([
    api.refreshSession({ notifyExpired: false }),
    api.refreshSession({ notifyExpired: false }),
  ]);
  assert.equal(a, true);
  assert.equal(b, true);
  assert.equal(refreshAttempts, 2); // one attempt + one shared retry
  assert.equal(api.getAccessToken(), "access-fresh");
});

test("refresh 409 twice fails after exactly one retry; other 409 codes do not retry", async () => {
  let conflictAttempts = 0;
  const conflict = mockFetch(() => {
    conflictAttempts += 1;
    return jsonResponse(409, {
      error: { code: "refresh_conflict", message: "another tab refreshed" },
    });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl: conflict.fetchImpl,
  });
  assert.equal(await api.refreshSession({ notifyExpired: false }), false);
  assert.equal(conflictAttempts, 2);

  let otherAttempts = 0;
  const other = mockFetch(() => {
    otherAttempts += 1;
    return jsonResponse(409, { error: { code: "conflict", message: "nope" } });
  });
  const api2 = new TetherLabApi("https://api.example.invalid", {
    fetchImpl: other.fetchImpl,
  });
  assert.equal(await api2.refreshSession({ notifyExpired: false }), false);
  assert.equal(otherAttempts, 1);
});

test("logoutAll refreshes first when the access token is known-expired", async () => {
  const { calls, fetchImpl } = mockFetch((call) => {
    if (call.url.endsWith("/auth/refresh")) {
      return jsonResponse(200, { token: "access-fresh", user, expires_in: 900 });
    }
    return jsonResponse(200, { ok: true });
  });
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  api.setAccessToken("access-stale", -1); // already expired
  await api.logoutAll();
  assert.deepEqual(
    calls.map((c) => new URL(c.url).pathname),
    ["/auth/refresh", "/auth/logout-all"],
  );
  assert.equal(
    (calls[1]?.init.headers as Record<string, string>)["authorization"],
    "Bearer access-fresh",
  );
  assert.equal(api.getAccessToken(), null);
});

test("logoutAll on 401 refreshes and retries exactly once", async () => {
  let logoutAllAttempts = 0;
  const { calls, fetchImpl } = mockFetch((call) => {
    if (call.url.endsWith("/auth/refresh")) {
      return jsonResponse(200, { token: "access-fresh", user, expires_in: 900 });
    }
    logoutAllAttempts += 1;
    if (logoutAllAttempts === 1) {
      return jsonResponse(401, { error: { code: "unauthorized", message: "expired" } });
    }
    return jsonResponse(200, { ok: true });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-stale",
  });
  await api.logoutAll();
  assert.deepEqual(
    calls.map((c) => new URL(c.url).pathname),
    ["/auth/logout-all", "/auth/refresh", "/auth/logout-all"],
  );
  assert.equal(api.getAccessToken(), null);
});

test("logoutAll server failure surfaces and still clears the local token", async () => {
  // Refresh succeeds but the retried logout-all still fails.
  let logoutAllAttempts = 0;
  const { fetchImpl } = mockFetch((call) => {
    if (call.url.endsWith("/auth/refresh")) {
      return jsonResponse(200, { token: "access-fresh", user, expires_in: 900 });
    }
    logoutAllAttempts += 1;
    return jsonResponse(
      logoutAllAttempts === 1 ? 401 : 500,
      { error: { code: "http_error", message: "boom" } },
    );
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-stale",
  });
  await assert.rejects(
    () => api.logoutAll(),
    (e: unknown) => e instanceof ApiError && e.status === 500,
  );
  assert.equal(logoutAllAttempts, 2); // initial + one retry, no more
  assert.equal(api.getAccessToken(), null);

  // Refresh itself fails after a 401: original failure surfaces, no retry.
  const failing = mockFetch(() =>
    jsonResponse(401, { error: { code: "unauthorized", message: "expired" } }),
  );
  const api2 = new TetherLabApi("https://api.example.invalid", {
    fetchImpl: failing.fetchImpl,
    accessToken: "access-stale",
  });
  await assert.rejects(
    () => api2.logoutAll(),
    (e: unknown) => e instanceof ApiError && e.status === 401,
  );
  assert.deepEqual(
    failing.calls.map((c) => new URL(c.url).pathname),
    ["/auth/logout-all", "/auth/refresh"],
  );
  assert.equal(api2.getAccessToken(), null);
});

test("logoutAll after refresh uses the rotated tauri refresh token", async () => {
  const { calls, fetchImpl } = mockFetch(() => jsonResponse(200, { ok: true }));
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "tauri",
    app: "desktop",
    onRefresh: async () =>
      ({ token: "access-fresh", user, expires_in: 900, refresh_token: "rotated" }) as never,
  });
  api.setAccessToken("access-stale", -1);
  await api.logoutAll("stored-old");
  assert.equal(calls.length, 1); // handler refresh made no fetch; only logout-all
  assert.deepEqual(JSON.parse(String(calls[0]?.init.body)), {
    refresh_token: "rotated",
  });
});
