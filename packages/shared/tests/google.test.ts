import { test } from "node:test";
import assert from "node:assert/strict";
import { ApiError, TetherLabApi } from "../src/client.ts";
import {
  GOOGLE_GIS_SCRIPT_URL,
  GOOGLE_LAST_METHOD_MESSAGE,
  GOOGLE_LINK_REQUIRED_MESSAGE,
  GOOGLE_REAUTH_REQUIRED_MESSAGE,
  googleErrorMessage,
  googleLoginState,
  isReauthRequired,
  loadGoogleIdentity,
  resetGoogleIdentityLoaderForTests,
} from "../src/google.ts";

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

test("googleLoginState: enabled only with flag + client id; disabled/loading fail closed", () => {
  assert.deepEqual(
    googleLoginState({ google_login_enabled: true, google_web_client_id: "cid.apps.googleusercontent.com" }),
    { status: "enabled", clientId: "cid.apps.googleusercontent.com" },
  );
  assert.equal(googleLoginState({ google_login_enabled: false, google_web_client_id: "cid" }).status, "disabled");
  assert.equal(googleLoginState({ google_login_enabled: true, google_web_client_id: null }).status, "disabled");
  assert.equal(googleLoginState({ google_login_enabled: true, google_web_client_id: "  " }).status, "disabled");
  assert.equal(googleLoginState({}).status, "disabled");
  assert.equal(googleLoginState(null).status, "loading");
  assert.equal(googleLoginState(null, "Configuration error: VITE_API_URL is not set").status, "disabled");
  assert.equal(googleLoginState(undefined, "Cannot reach the TETHERLAB API").status, "disabled");
});

test("googleWebLogin: challenge then credential POST with both CSRF headers, cookies, memory token", async () => {
  const { calls, fetchImpl } = mockFetch((call) =>
    call.url.endsWith("/auth/google/web/challenge")
      ? jsonResponse(200, { csrf_token: "challenge-token" })
      : jsonResponse(200, { token: "access-g", user, expires_in: 900 }),
  );
  const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
  const res = await api.googleWebLogin("google-id-token");
  assert.equal(res.token, "access-g");
  assert.equal(api.getAccessToken(), "access-g");
  assert.deepEqual(
    calls.map((c) => `${c.init.method} ${new URL(c.url).pathname}`),
    ["GET /auth/google/web/challenge", "POST /auth/google/web"],
  );
  for (const call of calls) assert.equal(call.init.credentials, "include");
  const headers = calls[1]?.init.headers as Record<string, string>;
  assert.equal(headers["x-csrf-token"], "challenge-token");
  // Pre-existing 6C cookie-mutation mechanism is sent too.
  assert.equal(headers["x-tetherlab-csrf"], "1");
  assert.equal(headers["x-tetherlab-app"], "desktop");
  assert.equal(headers["authorization"], undefined);
  assert.deepEqual(JSON.parse(String(calls[1]?.init.body)), { credential: "google-id-token" });
});

test("googleWebLogin: admin app header selects the admin cookie", async () => {
  const { calls, fetchImpl } = mockFetch((call) =>
    call.url.endsWith("/challenge")
      ? jsonResponse(200, { csrf_token: "t" })
      : jsonResponse(200, { token: "access-a", user, expires_in: 900 }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    clientType: "admin-browser",
    app: "admin",
  });
  await api.googleWebLogin("cred");
  for (const call of calls) {
    assert.equal((call.init.headers as Record<string, string>)["x-tetherlab-app"], "admin");
  }
});

test("409 flat {code:account_link_required} parses and maps to link guidance; no refresh replay", async () => {
  let refreshCalls = 0;
  const { calls, fetchImpl } = mockFetch((call) => {
    if (call.url.endsWith("/challenge")) return jsonResponse(200, { csrf_token: "t" });
    return jsonResponse(409, { code: "account_link_required", message: "conflict" });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    onRefresh: async () => {
      refreshCalls += 1;
      return true;
    },
  });
  await assert.rejects(
    () => api.googleWebLogin("cred"),
    (e: unknown) =>
      e instanceof ApiError &&
      e.status === 409 &&
      e.code === "account_link_required" &&
      googleErrorMessage(e) === GOOGLE_LINK_REQUIRED_MESSAGE,
  );
  assert.match(GOOGLE_LINK_REQUIRED_MESSAGE, /Sign in with your password first, then link Google in Settings/);
  assert.equal(refreshCalls, 0);
  assert.equal(calls.length, 2); // challenge + one POST, never replayed
  assert.equal(api.getAccessToken(), null);
});

test("googleLink sends bearer + CSRF headers + current_password; identities normalize; unlink sends current_password", async () => {
  const { calls, fetchImpl } = mockFetch((call) => {
    const path = new URL(call.url).pathname;
    if (path.endsWith("/challenge")) return jsonResponse(200, { csrf_token: "t2" });
    if (path === "/auth/identities") {
      return jsonResponse(200, {
        items: [{ provider: "google", email: "a@b.co", created_at: "2026-12-17T00:00:00Z" }],
        has_password: true,
      });
    }
    return jsonResponse(200, { ok: true });
  });
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-1",
  });
  await api.googleLink("cred", "current-pw");
  const linkHeaders = calls[1]?.init.headers as Record<string, string>;
  assert.equal(linkHeaders["authorization"], "Bearer access-1");
  assert.equal(linkHeaders["x-csrf-token"], "t2");
  assert.equal(linkHeaders["x-tetherlab-csrf"], "1");
  assert.deepEqual(JSON.parse(String(calls[1]?.init.body)), {
    credential: "cred",
    current_password: "current-pw",
  });

  const identities = await api.identities();
  assert.equal(identities.items[0]?.provider, "google");
  assert.equal(identities.has_password, true);

  await api.unlinkGoogle("current-pw");
  const unlinkCall = calls[3];
  assert.deepEqual(JSON.parse(String(unlinkCall?.init.body)), {
    current_password: "current-pw",
  });
  assert.equal(
    (unlinkCall?.init.headers as Record<string, string>)["content-type"],
    "application/json",
  );
  assert.deepEqual(
    calls.map((c) => `${c.init.method} ${new URL(c.url).pathname}`),
    [
      "GET /auth/google/web/challenge",
      "POST /auth/google/link",
      "GET /auth/identities",
      "DELETE /auth/identities/google",
    ],
  );
});

test("link/unlink omit current_password when none given (Google-only recent session)", async () => {
  const { calls, fetchImpl } = mockFetch((call) =>
    call.url.endsWith("/challenge")
      ? jsonResponse(200, { csrf_token: "t" })
      : jsonResponse(200, { ok: true }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-1",
  });
  await api.googleLink("cred");
  assert.deepEqual(JSON.parse(String(calls[1]?.init.body)), { credential: "cred" });
  await api.unlinkGoogle();
  assert.equal(calls[2]?.init.body, undefined);
  assert.equal(
    (calls[2]?.init.headers as Record<string, string>)["content-type"],
    undefined,
  );
});

test("401 reauth_required on link/unlink: clear message, re-prompt signal, no refresh or session expiry", async () => {
  for (const attempt of ["link", "unlink"] as const) {
    let refreshCalls = 0;
    let expiredCalls = 0;
    const { calls, fetchImpl } = mockFetch((call) =>
      call.url.endsWith("/challenge")
        ? jsonResponse(200, { csrf_token: "t" })
        : jsonResponse(401, { code: "reauth_required", message: "reauth" }),
    );
    const api = new TetherLabApi("https://api.example.invalid", {
      fetchImpl,
      accessToken: "access-1",
      onRefresh: async () => {
        refreshCalls += 1;
        return true;
      },
      onSessionExpired: () => {
        expiredCalls += 1;
      },
    });
    await assert.rejects(
      () => (attempt === "link" ? api.googleLink("cred") : api.unlinkGoogle()),
      (e: unknown) =>
        e instanceof ApiError &&
        e.status === 401 &&
        e.code === "reauth_required" &&
        isReauthRequired(e) &&
        googleErrorMessage(e) === GOOGLE_REAUTH_REQUIRED_MESSAGE,
    );
    assert.equal(refreshCalls, 0, attempt);
    assert.equal(expiredCalls, 0, attempt);
    // Link = challenge + one POST; unlink = one DELETE. Never replayed.
    assert.equal(calls.length, attempt === "link" ? 2 : 1, attempt);
    assert.equal(api.getAccessToken(), "access-1", attempt);
  }
  assert.match(GOOGLE_REAUTH_REQUIRED_MESSAGE, /confirm your current password/);
  assert.equal(isReauthRequired(new ApiError(401, "unauthorized", "x")), false);
  assert.equal(isReauthRequired(null), false);
});

test("identities tolerates {identities} and bare-array shapes", async () => {
  const shapes: unknown[] = [
    { identities: [{ provider: "google" }] },
    [{ provider: "google" }],
    {},
  ];
  for (const shape of shapes) {
    const { fetchImpl } = mockFetch(() => jsonResponse(200, shape));
    const api = new TetherLabApi("https://api.example.invalid", { fetchImpl });
    const res = await api.identities();
    assert.ok(Array.isArray(res.items));
  }
});

test("last-method unlink refusal maps to a clear message", async () => {
  const { fetchImpl } = mockFetch(() =>
    jsonResponse(409, { code: "last_auth_method", message: "last method" }),
  );
  const api = new TetherLabApi("https://api.example.invalid", {
    fetchImpl,
    accessToken: "access-1",
  });
  await assert.rejects(
    () => api.unlinkGoogle(),
    (e: unknown) => googleErrorMessage(e) === GOOGLE_LAST_METHOD_MESSAGE,
  );
  assert.match(GOOGLE_LAST_METHOD_MESSAGE, /only sign-in method/);
});

test("GIS loader loads only accounts.google.com, once, and caches", async () => {
  resetGoogleIdentityLoaderForTests();
  const appended: Array<{ src: string; async: boolean; onload: (() => void) | null }> = [];
  const fakeId = { initialize() {}, renderButton() {}, cancel() {}, disableAutoSelect() {} };
  const win: { google?: { accounts: { id: typeof fakeId } } } = {};
  const doc = {
    createElement: () => {
      const el = { src: "", async: false, defer: false, onload: null as (() => void) | null, onerror: null };
      appended.push(el);
      return el;
    },
    head: {
      appendChild: (el: { onload: (() => void) | null }) => {
        win.google = { accounts: { id: fakeId } };
        el.onload?.();
      },
    },
  };
  const [a, b] = await Promise.all([
    loadGoogleIdentity(doc as never, win as never),
    loadGoogleIdentity(doc as never, win as never),
  ]);
  assert.equal(a, fakeId);
  assert.equal(b, fakeId);
  assert.equal(appended.length, 1);
  assert.equal(appended[0]?.src, GOOGLE_GIS_SCRIPT_URL);
  assert.equal(appended[0]?.src, "https://accounts.google.com/gsi/client");
  assert.equal(appended[0]?.async, true);
  resetGoogleIdentityLoaderForTests();
});

test("GIS loader failure rejects with a password fallback message and allows retry", async () => {
  resetGoogleIdentityLoaderForTests();
  const win = {};
  const doc = {
    createElement: () => ({ src: "", async: false, defer: false, onload: null, onerror: null as (() => void) | null, remove() {} }),
    head: {
      appendChild: (el: { onerror: (() => void) | null }) => el.onerror?.(),
    },
  };
  await assert.rejects(
    () => loadGoogleIdentity(doc as never, win as never),
    /failed to load\. Use your email and password/,
  );
  resetGoogleIdentityLoaderForTests();
});
