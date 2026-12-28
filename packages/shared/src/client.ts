import type {
  AdminStats, AdminUserDetail, Announcement, AuditLogEntry, AuthResponse, ClientType, CreditRequest,
  DashboardStats, InvoiceStatus, LedgerEntry, NetworkConfig, NetworkId,
  NotificationItem, Paginated, PaymentInvoice, Product, PublicConfig,
  SimulationRun, SubscriptionPlan, SystemSettings, TestnetRecord, TetherLabApp,
  User, Wallet,
} from "./types.js";

export class ApiError extends Error {
  code: string;
  status: number;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

export interface QueryParams {
  [key: string]: string | number | boolean | undefined;
}

function qs(params?: QueryParams): string {
  if (!params) return "";
  const entries = Object.entries(params).filter(([, v]) => v !== undefined && v !== "");
  if (entries.length === 0) return "";
  return "?" + entries.map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(String(v))}`).join("&");
}

export function newIdempotencyKey(): string {
  const c = globalThis.crypto;
  if (c && typeof c.randomUUID === "function") return c.randomUUID();
  return `idem-${Date.now()}-${Math.random().toString(36).slice(2, 12)}`;
}

/* ------------------------------------------------------------------ */
/* API base configuration                                              */
/*                                                                     */
/* VITE_API_URL is explicit configuration. Development may default   */
/* to the loopback API, but a production build must never silently   */
/* fall back to loopback or plain HTTP: missing, loopback, or        */
/* non-HTTPS values are a visible configuration error (fail closed). */
/* For a local production-bundle scan, build with e.g.               */
/* VITE_API_URL=https://api.example.invalid                          */
/* ------------------------------------------------------------------ */

function isLoopbackHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  return (
    host === "localhost" ||
    host.endsWith(".localhost") ||
    host === "::1" ||
    host === "0.0.0.0" ||
    /^127(?:\.\d{1,3}){3}$/.test(host)
  );
}

export function resolveApiBase(
  configured: string | undefined,
  isProduction: boolean,
  devDefault?: string,
): string {
  const value = configured?.trim();
  if (!value) {
    if (isProduction || !devDefault) {
      throw new Error(
        "Configuration error: VITE_API_URL is not set. Production builds require an explicit HTTPS API URL.",
      );
    }
    return devDefault;
  }
  // Same-origin relative base (e.g. "/api" on InfinityFree hosting where the
  // PHP backend lives on the same domain): cookies stay first-party and no
  // placeholder domain is baked into the bundle.
  if (value.startsWith("/") && !value.startsWith("//")) {
    return value.replace(/\/$/, "");
  }
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw new Error("Configuration error: VITE_API_URL is not a valid URL.");
  }
  if (isProduction && (url.protocol !== "https:" || isLoopbackHost(url.hostname))) {
    throw new Error(
      "Configuration error: VITE_API_URL must be a non-loopback HTTPS URL in production builds.",
    );
  }
  return value.replace(/\/$/, "");
}

/** Returns a human-readable problem with a production API URL, or null. Used for build warnings. */
export function productionApiUrlProblem(configured: string | undefined): string | null {
  try {
    resolveApiBase(configured, true);
    return null;
  } catch (e) {
    return e instanceof Error ? e.message : "Invalid VITE_API_URL";
  }
}

/* ------------------------------------------------------------------ */
/* API client                                                          */
/* ------------------------------------------------------------------ */

/**
 * Refresh callback supplied by the host app. Return the fresh auth response,
 * `true` if the callback already installed a new access token via
 * `setAccessToken`, or `false`/`null` when no session can be restored.
 * The client serializes concurrent calls (single-flight).
 */
export type RefreshHandler = () => Promise<AuthResponse | boolean | null>;

export interface ApiClientOptions {
  clientType?: ClientType;
  /**
   * Which app this client serves ("admin" | "desktop"). Sent as the
   * `x-tetherlab-app` header on refresh/logout/logout-all so the server
   * selects the per-app refresh cookie. Defaults from `clientType`
   * ("admin-browser" → "admin", otherwise "desktop").
   */
  app?: TetherLabApp;
  /** Initial access token (memory only). */
  accessToken?: string | null;
  onRefresh?: RefreshHandler;
  /** Called once when a 401 cannot be recovered by refreshing. */
  onSessionExpired?: () => void;
  /** Injectable for tests. */
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
}

interface RequestOptions {
  idempotencyKey?: string;
  headers?: Record<string, string>;
  /** Bearer token for this request only (e.g. a Firebase ID token exchange). */
  bearerToken?: string;
  /** Auth endpoints opt out of the 401 refresh/retry machinery. */
  skipAuthRetry?: boolean;
  /** Do not attach the stored access token. */
  anonymous?: boolean;
}

const AUTH_PATHS = [
  "/auth/login",
  "/auth/admin-google",
  "/auth/register",
  "/auth/session",
  "/auth/refresh",
  "/auth/logout",
  "/auth/logout-all",
  "/auth/forgot-password",
  "/auth/reset-password",
  // A 401 here means the current password was wrong; refreshing and
  // replaying a password change would be wrong on both counts.
  "/auth/change-password",
];

/**
 * Typed client for the Rust Axum API. The API is authoritative for every
 * balance, catalogue and entitlement; clients never write Firestore directly
 * for privileged data.
 *
 * Session model (Phase 6C): the 15-minute access JWT lives in memory only
 * (this instance). Browser refresh uses an HttpOnly cookie
 * (`credentials: "include"` + CSRF header); Tauri refresh tokens live in the
 * OS credential store, managed by the desktop app through `onRefresh`.
 * Nothing here touches web storage.
 */
interface RefreshOutcome {
  ok: boolean;
  /** Rotated refresh token when the refresh response carried one (Tauri). */
  refreshToken?: string;
}

/** Delay before the single retry after a 409 refresh_conflict (multi-tab race). */
const REFRESH_CONFLICT_RETRY_MS = 250;

export class TetherLabApi {
  private baseUrl: string;
  private clientType: ClientType;
  private appKind: TetherLabApp;
  private accessToken: string | null;
  private accessExpiresAt: number | null = null;
  private refreshHandler: RefreshHandler | null;
  private sessionExpiredHandler: (() => void) | null;
  private fetchImpl: typeof fetch;
  private timeoutMs: number;
  private refreshInFlight: Promise<RefreshOutcome> | null = null;

  constructor(
    baseUrl: string,
    options: ApiClientOptions | (() => string | null) = {},
  ) {
    this.baseUrl = baseUrl.replace(/\/$/, "");
    // Legacy getter form kept for compatibility; new code passes options
    // and lets the client own the in-memory token.
    const opts: ApiClientOptions =
      typeof options === "function" ? { accessToken: options() } : options;
    this.clientType = opts.clientType ?? "browser";
    this.appKind = opts.app ?? (this.clientType === "admin-browser" ? "admin" : "desktop");
    this.accessToken = opts.accessToken ?? null;
    this.refreshHandler = opts.onRefresh ?? null;
    this.sessionExpiredHandler = opts.onSessionExpired ?? null;
    this.fetchImpl = opts.fetchImpl ?? ((...args) => globalThis.fetch(...args));
    this.timeoutMs = opts.timeoutMs ?? 15_000;
  }

  get base(): string {
    return this.baseUrl;
  }

  get client_type(): ClientType {
    return this.clientType;
  }

  get app(): TetherLabApp {
    return this.appKind;
  }

  /** Cookie-based clients (desktop browser + admin browser), vs Tauri token-in-body. */
  private get isBrowserClient(): boolean {
    return this.clientType === "browser" || this.clientType === "admin-browser";
  }

  /**
   * Headers for refresh/logout/logout-all: `x-tetherlab-app` lets the server
   * select the per-app refresh cookie; cookie clients also send the CSRF
   * header the server requires for cookie-authenticated mutations.
   */
  private sessionHeaders(): Record<string, string> {
    const headers: Record<string, string> = { "x-tetherlab-app": this.appKind };
    if (this.isBrowserClient) headers["x-tetherlab-csrf"] = "1";
    return headers;
  }

  setAccessToken(token: string | null, expiresInSeconds?: number): void {
    this.accessToken = token;
    this.accessExpiresAt =
      token && expiresInSeconds ? Date.now() + expiresInSeconds * 1000 : null;
  }

  getAccessToken(): string | null {
    return this.accessToken;
  }

  setRefreshHandler(handler: RefreshHandler | null): void {
    this.refreshHandler = handler;
  }

  setSessionExpiredHandler(handler: (() => void) | null): void {
    this.sessionExpiredHandler = handler;
  }

  private applyAuthResponse(res: AuthResponse): AuthResponse {
    if (res?.token) this.setAccessToken(res.token, res.expires_in);
    return res;
  }

  private async attemptRefresh(): Promise<RefreshOutcome> {
    if (this.refreshHandler) {
      const result = await this.refreshHandler();
      if (result && typeof result === "object") {
        this.applyAuthResponse(result);
        return { ok: Boolean(result.token), refreshToken: result.refresh_token };
      }
      return { ok: result === true };
    }
    const res = await this.refresh();
    return { ok: Boolean(res.token), refreshToken: res.refresh_token };
  }

  /**
   * Single-flight refresh: concurrent callers share one attempt (and its
   * outcome). A 409 `refresh_conflict` means another tab refreshed first
   * and rotated the cookie, so retry exactly once after a short delay —
   * inside the single-flight, so concurrent callers share that retry too
   * instead of each racing the server. Re-invoking the handler on retry
   * also re-reads the credential store for Tauri.
   */
  private refreshOnce(): Promise<RefreshOutcome> {
    if (!this.refreshInFlight) {
      this.refreshInFlight = (async (): Promise<RefreshOutcome> => {
        try {
          return await this.attemptRefresh();
        } catch (e) {
          if (
            !(e instanceof ApiError) ||
            e.status !== 409 ||
            e.code !== "refresh_conflict"
          ) {
            return { ok: false };
          }
          await new Promise((r) => setTimeout(r, REFRESH_CONFLICT_RETRY_MS));
          try {
            return await this.attemptRefresh();
          } catch {
            return { ok: false };
          }
        } finally {
          // Clear after settlement so the next expiry can refresh again;
          // concurrent callers already captured this promise.
          queueMicrotask(() => {
            this.refreshInFlight = null;
          });
        }
      })();
    }
    return this.refreshInFlight;
  }

  /**
   * Refresh the session exactly once even under concurrent 401s.
   * Resolves true when a fresh access token is installed.
   */
  refreshSession(options: { notifyExpired?: boolean } = {}): Promise<boolean> {
    const inFlight = this.refreshOnce();
    if (options.notifyExpired === false) return inFlight.then(({ ok }) => ok);
    return inFlight.then(({ ok }) => {
      if (!ok) this.handleSessionExpired();
      return ok;
    });
  }

  private handleSessionExpired(): void {
    this.setAccessToken(null);
    this.sessionExpiredHandler?.();
  }

  private async rawRequest<T>(
    method: string,
    path: string,
    body: unknown,
    options: RequestOptions,
  ): Promise<T> {
    const headers: Record<string, string> = { ...(options.headers ?? {}) };
    if (body !== undefined) headers["content-type"] = "application/json";
    const token = options.bearerToken ?? (options.anonymous ? null : this.accessToken);
    if (token) headers["authorization"] = `Bearer ${token}`;
    if (options.idempotencyKey) headers["idempotency-key"] = options.idempotencyKey;

    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), this.timeoutMs);
    let res: Response;
    try {
      res = await this.fetchImpl(`${this.baseUrl}${path}`, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        // Browser: send/receive the HttpOnly refresh cookie. Tauri uses a
        // credential-store refresh token instead, so cookies stay out.
        credentials: this.isBrowserClient ? "include" : "omit",
        signal: controller.signal,
      });
    } catch {
      if (controller.signal.aborted) {
        throw new ApiError(0, "request_timeout", "The TETHERLAB API did not respond in time. Try again.");
      }
      throw new ApiError(0, "network_unreachable", "Cannot reach the TETHERLAB API. Is the backend running?");
    } finally {
      clearTimeout(timer);
    }

    const text = await res.text().catch(() => "");
    let data: unknown = null;
    if (text) {
      try {
        data = JSON.parse(text) as unknown;
      } catch {
        if (res.ok) {
          throw new ApiError(res.status, "invalid_response", "The TETHERLAB API returned an unreadable response.");
        }
        throw new ApiError(res.status, "http_error", `Request failed (${res.status})`);
      }
    }
    if (!res.ok) {
      const err = data as { error?: { code?: string; message?: string } } | null;
      throw new ApiError(
        res.status,
        err?.error?.code ?? "http_error",
        err?.error?.message ?? `Request failed (${res.status})`,
      );
    }
    return data as T;
  }

  async request<T>(
    method: string,
    path: string,
    body?: unknown,
    idempotencyKey?: string,
  ): Promise<T> {
    return this.requestWithOptions<T>(method, path, body, { idempotencyKey });
  }

  private async requestWithOptions<T>(
    method: string,
    path: string,
    body: unknown,
    options: RequestOptions,
  ): Promise<T> {
    try {
      return await this.rawRequest<T>(method, path, body, options);
    } catch (e) {
      const isAuthPath = AUTH_PATHS.some((p) => path === p || path.startsWith(`${p}?`));
      if (
        !(e instanceof ApiError) ||
        e.status !== 401 ||
        options.skipAuthRetry ||
        isAuthPath
      ) {
        throw e;
      }
      // One refresh attempt (single-flight across concurrent 401s). The
      // refresh endpoint itself is excluded above, so this cannot loop.
      const refreshed = await this.refreshSession();
      if (!refreshed) throw e;
      // Retry the original request at most once, and only when replay is
      // safe: GET/HEAD, or a mutation carrying an Idempotency-Key. Other
      // mutations are never replayed; the caller decides whether to resubmit.
      const upper = method.toUpperCase();
      const replaySafe = upper === "GET" || upper === "HEAD" || Boolean(options.idempotencyKey);
      if (!replaySafe) throw e;
      return this.rawRequest<T>(method, path, body, options);
    }
  }

  /* ---------------- SSE (fetch streaming, Authorization header) ---------------- */

  /**
   * Stream `/events` with the access token in the Authorization header
   * (never a query token). Reconnects with backoff;
   * on 401 it refreshes once and reconnects with the fresh token, and
   * stops (notifying session-expired) if that refresh fails.
   * Resolves when `signal` aborts or the session is unrecoverable.
   *
   * Status hysteresis (2026-12-20 flap fix): the PHP host cannot hold an
   * SSE stream — `/events` sends `connected` + heartbeat then ends
   * immediately. Reporting offline on every clean stream end made the
   * admin badge flap offline→connected→offline every ~1s. Now: a clean
   * end keeps last-known "connected"; a short-lived stream (<15s) is
   * treated as poll mode and reconnects after 30s; "offline" is reported
   * only after 3 consecutive failures (fetch error / non-OK), with
   * exponential backoff capped at 30s.
   */
  async subscribeEvents(options: {
    signal: AbortSignal;
    onEvent: (event: string, data: string) => void;
    onStatus?: (connected: boolean) => void;
  }): Promise<void> {
    const { signal, onEvent, onStatus } = options;
    let refreshedForThisOutage = false;
    let consecutiveFailures = 0;
    let reconnectDelayMs = 1_000;

    const sleep = (ms: number) =>
      new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, ms);
        signal.addEventListener(
          "abort",
          () => {
            clearTimeout(timer);
            resolve();
          },
          { once: true },
        );
      });

    while (!signal.aborted) {
      // Proactively refresh when the access token is about to expire so a
      // long-lived stream reconnects with a fresh token.
      if (
        this.accessExpiresAt !== null &&
        this.accessExpiresAt - Date.now() < 30_000 &&
        !refreshedForThisOutage
      ) {
        refreshedForThisOutage = true;
        if (!(await this.refreshSession())) return;
      }

      const controller = new AbortController();
      const onAbort = () => controller.abort();
      signal.addEventListener("abort", onAbort, { once: true });
      const streamStartedAt = Date.now();
      try {
        const headers: Record<string, string> = { accept: "text/event-stream" };
        if (this.accessToken) headers["authorization"] = `Bearer ${this.accessToken}`;
        const res = await this.fetchImpl(`${this.baseUrl}/events`, {
          method: "GET",
          headers,
          credentials: this.isBrowserClient ? "include" : "omit",
          signal: controller.signal,
        });
        if (res.status === 401) {
          // Keep last-known status during token refresh; session-expired
          // handling reports offline if the refresh fails.
          if (refreshedForThisOutage) {
            this.handleSessionExpired();
            return;
          }
          refreshedForThisOutage = true;
          if (!(await this.refreshSession())) return;
          continue;
        }
        if (!res.ok || !res.body) {
          throw new ApiError(res.status, "events_unavailable", "Realtime updates unavailable");
        }
        onStatus?.(true);
        consecutiveFailures = 0;
        refreshedForThisOutage = false;

        const reader = res.body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true });
          let boundary: number;
          while ((boundary = buffer.indexOf("\n\n")) >= 0) {
            const block = buffer.slice(0, boundary);
            buffer = buffer.slice(boundary + 2);
            let event = "message";
            const dataLines: string[] = [];
            for (const line of block.split("\n")) {
              const trimmed = line.replace(/\r$/, "");
              if (!trimmed || trimmed.startsWith(":")) continue;
              if (trimmed.startsWith("event:")) event = trimmed.slice(6).trim();
              else if (trimmed.startsWith("data:")) dataLines.push(trimmed.slice(5).trim());
            }
            if (dataLines.length > 0 || event !== "message") {
              onEvent(event, dataLines.join("\n"));
            }
          }
        }
        // Clean stream end: keep last-known "connected" (no flicker).
        // Short-lived stream = host cannot hold SSE (PHP shared hosting
        // ends /events immediately) → poll cadence 30s. Long stream
        // (server-bounded ~15 min) → reconnect promptly.
        reconnectDelayMs = Date.now() - streamStartedAt < 15_000 ? 30_000 : 1_000;
      } catch {
        if (signal.aborted) return;
        consecutiveFailures += 1;
        // Hysteresis: offline only after 3 consecutive failures; a single
        // slow/failed poll on free hosting keeps last-known connected.
        if (consecutiveFailures >= 3) onStatus?.(false);
        reconnectDelayMs = Math.min(2_000 * 2 ** (consecutiveFailures - 1), 30_000);
      } finally {
        signal.removeEventListener("abort", onAbort);
      }
      if (signal.aborted) return;
      await sleep(reconnectDelayMs);
    }
  }

  /* ---------------- endpoints ---------------- */

  health = () => this.request<{ status: string; version: string }>("GET", "/health");
  publicConfig = () => this.request<PublicConfig>("GET", "/config/public");

  register = async (
    full_name: string,
    email: string,
    password: string,
    client_type: ClientType = this.clientType,
  ): Promise<AuthResponse> =>
    this.applyAuthResponse(
      await this.requestWithOptions<AuthResponse>(
        "POST",
        "/auth/register",
        { full_name, email, password, client_type },
        { skipAuthRetry: true, anonymous: true },
      ),
    );

  login = async (
    email: string,
    password: string,
    client_type: ClientType = this.clientType,
  ): Promise<AuthResponse> =>
    this.applyAuthResponse(
      await this.requestWithOptions<AuthResponse>(
        "POST",
        "/auth/login",
        { email, password, client_type },
        { skipAuthRetry: true, anonymous: true },
      ),
    );

  /**
   * Admin panel Google login: exchange a Supabase access token (held
   * in memory by the caller, sent once, never stored) for the normal
   * admin-browser session. Server-side, only the one allowlisted
   * admin Gmail mapped to the existing super_admin is accepted;
   * every other Google account gets 403 admin_not_allowed.
   */
  adminGoogleLogin = async (supabaseAccessToken: string): Promise<AuthResponse> =>
    this.applyAuthResponse(
      await this.requestWithOptions<AuthResponse>(
        "POST",
        "/auth/admin-google",
        { supabase_access_token: supabaseAccessToken, client_type: "admin-browser" },
        { skipAuthRetry: true, anonymous: true, headers: this.sessionHeaders() },
      ),
    );

  /**
   * Firebase mode: exchange a Firebase ID token (held in memory by the
   * caller, passed here for this request only) for a server session.
   */
  session = async (
    client_type: ClientType = this.clientType,
    firebaseIdToken?: string,
  ): Promise<AuthResponse> =>
    this.applyAuthResponse(
      await this.requestWithOptions<AuthResponse>(
        "POST",
        "/auth/session",
        { client_type },
        { skipAuthRetry: true, bearerToken: firebaseIdToken },
      ),
    );

  /**
   * Raw refresh call. Browser: HttpOnly cookie + CSRF header, no body token.
   * Tauri: caller supplies the credential-store refresh token; the rotated
   * token comes back in `refresh_token` and must be re-stored by the caller.
   * Prefer `refreshSession()` for the single-flight behaviour.
   */
  refresh = async (refresh_token?: string): Promise<AuthResponse> => {
    const browser = this.isBrowserClient;
    return this.applyAuthResponse(
      await this.requestWithOptions<AuthResponse>(
        "POST",
        "/auth/refresh",
        browser ? {} : { refresh_token },
        {
          skipAuthRetry: true,
          anonymous: true,
          headers: this.sessionHeaders(),
        },
      ),
    );
  };

  private logoutRequest = (
    path: "/auth/logout" | "/auth/logout-all",
    refresh_token?: string,
  ): Promise<{ ok?: boolean; message?: string }> =>
    this.requestWithOptions<{ ok?: boolean; message?: string }>(
      "POST",
      path,
      this.isBrowserClient ? {} : { refresh_token },
      { skipAuthRetry: true, headers: this.sessionHeaders() },
    );

  logout = async (refresh_token?: string): Promise<void> => {
    try {
      await this.logoutRequest("/auth/logout", refresh_token);
    } finally {
      this.setAccessToken(null);
    }
  };

  /**
   * Revoke every session. Logout-all needs a valid access token, so when
   * the access token is known-expired refresh first, and when the call
   * itself returns 401 refresh and retry exactly once (one refresh total).
   * A rotated Tauri refresh token from that refresh replaces the caller's
   * now-stale one in the retry body. Server failure propagates — callers
   * must surface it rather than claim success — but the local access
   * token is always cleared.
   */
  logoutAll = async (refresh_token?: string): Promise<void> => {
    let bodyToken = refresh_token;
    let refreshed = false;
    try {
      if (this.accessExpiresAt !== null && this.accessExpiresAt <= Date.now()) {
        refreshed = true;
        const outcome = await this.refreshOnce();
        if (outcome.refreshToken) bodyToken = outcome.refreshToken;
        // Fall through and attempt logout-all even if the refresh failed:
        // the cookie may still identify the session family server-side,
        // and a failure there surfaces to the caller.
      }
      try {
        await this.logoutRequest("/auth/logout-all", bodyToken);
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 401 || refreshed) throw e;
        refreshed = true;
        const outcome = await this.refreshOnce();
        if (!outcome.ok) throw e;
        if (outcome.refreshToken) bodyToken = outcome.refreshToken;
        await this.logoutRequest("/auth/logout-all", bodyToken);
      }
    } finally {
      this.setAccessToken(null);
    }
  };

  forgotPassword = (email: string) =>
    this.requestWithOptions<{ message: string }>(
      "POST",
      "/auth/forgot-password",
      { email },
      { skipAuthRetry: true, anonymous: true },
    );

  resetPassword = (token: string, new_password: string) =>
    this.requestWithOptions<{ message: string }>(
      "POST",
      "/auth/reset-password",
      { token, new_password },
      { skipAuthRetry: true, anonymous: true },
    );

  me = () => this.request<{ user: User }>("GET", "/auth/me");
  updateMe = (full_name: string) => this.request<{ user: User }>("PATCH", "/auth/me", { full_name });
  changePassword = (current_password: string, new_password: string) =>
    this.request<{ message: string }>("POST", "/auth/change-password", { current_password, new_password });

  products = (params?: QueryParams) => this.request<Paginated<Product>>("GET", `/catalogue/products${qs(params)}`);
  networks = () => this.request<{ items: NetworkConfig[] }>("GET", "/networks");
  dashboard = (range: "daily" | "weekly" | "monthly" = "daily") =>
    this.request<DashboardStats>("GET", `/dashboard${qs({ range })}`);
  announcements = () => this.request<{ items: Announcement[] }>("GET", "/announcements");
  /** Public, no auth: live announcements only (landing banner). */
  publicAnnouncements = () =>
    this.requestWithOptions<{ items: Announcement[] }>(
      "GET",
      "/public/announcements",
      undefined,
      { anonymous: true, skipAuthRetry: true },
    );

  runSimulation = (product_id: string, idempotencyKey: string, duration_days: 90 | 180 = 90) =>
    this.request<{ run: SimulationRun; wallet: Wallet }>("POST", "/simulations", { product_id, duration_days }, idempotencyKey);
  simulations = (params?: QueryParams) => this.request<Paginated<SimulationRun>>("GET", `/simulations${qs(params)}`);
  testnetRecords = () => this.request<{ items: TestnetRecord[] }>("GET", "/testnet/records");

  wallet = () => this.request<{ wallet: Wallet }>("GET", "/wallet");
  ledger = (params?: QueryParams) => this.request<Paginated<LedgerEntry>>("GET", `/wallet/ledger${qs(params)}`);
  creditRequests = (params?: QueryParams) =>
    this.request<Paginated<CreditRequest>>("GET", `/wallet/credit-requests${qs(params)}`);
  /**
   * Credit purchase (1 USDT = 1 credit). The server requires tx_hash +
   * screenshot evidence and snapshots the configured payment wallet;
   * credits are granted only by admin approval after verifying payment.
   */
  requestCredits = (
    amount: number,
    reason: string,
    idempotencyKey: string,
    purchase?: { tx_hash: string; screenshot_base64: string; screenshot_mime?: string },
  ) =>
    this.request<{ request: CreditRequest }>(
      "POST",
      "/wallet/credit-requests",
      { amount, reason, ...(purchase ?? {}) },
      idempotencyKey,
    );

  notifications = (params?: QueryParams) =>
    this.request<Paginated<NotificationItem>>("GET", `/notifications${qs(params)}`);
  markNotificationRead = (id: string) => this.request<{ ok: boolean }>("POST", `/notifications/${id}/read`, {});
  markAllNotificationsRead = () => this.request<{ ok: boolean }>("POST", "/notifications/read-all", {});

  plans = () => this.request<{ items: SubscriptionPlan[] }>("GET", "/payments/plans");
  invoices = (params?: QueryParams) => this.request<Paginated<PaymentInvoice>>("GET", `/payments/invoices${qs(params)}`);
  createInvoice = (plan_id: string, network: NetworkId, idempotencyKey: string) =>
    this.request<{ invoice: PaymentInvoice }>("POST", "/payments/invoices", { plan_id, network }, idempotencyKey);

  // ---- Admin (RBAC enforced server-side; super_admin-only actions return 403) ----
  adminStats = () => this.request<AdminStats>("GET", "/admin/stats");
  adminProducts = (params?: QueryParams) => this.request<Paginated<Product>>("GET", `/admin/products${qs(params)}`);
  adminCreateProduct = (body: Partial<Product>) => this.request<{ product: Product }>("POST", "/admin/products", body);
  adminUpdateProduct = (id: string, body: Partial<Product>) =>
    this.request<{ product: Product }>("PATCH", `/admin/products/${id}`, body);
  adminDeleteProduct = (id: string) => this.request<{ ok: boolean }>("DELETE", `/admin/products/${id}`);
  adminReorderProducts = (ids: string[]) => this.request<{ ok: boolean }>("POST", "/admin/products/reorder", { ids });
  adminUsers = (params?: QueryParams) => this.request<Paginated<User>>("GET", `/admin/users${qs(params)}`);
  adminUserDetail = (id: string) => this.request<AdminUserDetail>("GET", `/admin/users/${id}`);
  adminUpdateUser = (id: string, body: { status?: string; role?: string }) =>
    this.request<{ user: User }>("PATCH", `/admin/users/${id}`, body);
  /** Plain `user` accounts only; API rejects admin/super-admin/self (403). */
  adminNotifyUsers = (user_ids: string[], title: string, body: string) =>
    this.request<{ ok: boolean; notified: number }>("POST", "/admin/users/notify", { user_ids, title, body });
  adminDeleteUser = (id: string) =>
    this.request<{ ok: boolean; deleted_user: { id: string; email: string; full_name: string } }>(
      "DELETE", `/admin/users/${id}`);
  adminUserSimulations = (id: string, params?: QueryParams) =>
    this.request<Paginated<SimulationRun>>("GET", `/admin/users/${id}/simulations${qs(params)}`);
  adminAdjustCredits = (user_id: string, amount: number, reason: string, idempotencyKey: string) =>
    this.request<{ wallet: Wallet; entry: LedgerEntry }>("POST", "/admin/credits/adjust", { user_id, amount, reason }, idempotencyKey);
  adminCreditRequests = (params?: QueryParams) =>
    this.request<Paginated<CreditRequest>>("GET", `/admin/credit-requests${qs(params)}`);
  adminReviewCreditRequest = (id: string, approve: boolean, note: string) =>
    this.request<{ request: CreditRequest }>("POST", `/admin/credit-requests/${id}/review`, { approve, note });
  /**
   * Payment screenshot for a credit request (admin only). Fetched as a
   * blob with the Authorization header — there is no public URL. Caller
   * owns the object URL lifecycle (URL.createObjectURL/revokeObjectURL).
   */
  adminCreditRequestScreenshot = async (id: string): Promise<Blob> => {
    const attempt = async (): Promise<Response> => {
      const controller = new AbortController();
      const timer = setTimeout(
        () => controller.abort(),
        Math.max(this.timeoutMs, 30_000),
      );
      try {
        return await this.fetchImpl(
          `${this.baseUrl}/admin/credit-requests/${encodeURIComponent(id)}/screenshot`,
          {
            method: "GET",
            headers: this.accessToken
              ? { authorization: `Bearer ${this.accessToken}` }
              : {},
            credentials: this.isBrowserClient ? "include" : "omit",
            signal: controller.signal,
          },
        );
      } catch {
        if (controller.signal.aborted) {
          throw new ApiError(0, "request_timeout", "The TETHERLAB API did not respond in time. Try again.");
        }
        throw new ApiError(0, "network_unreachable", "Cannot reach the TETHERLAB API. Is the backend running?");
      } finally {
        clearTimeout(timer);
      }
    };
    let res = await attempt();
    if (res.status === 401 && (await this.refreshSession())) {
      res = await attempt();
    }
    if (!res.ok) {
      const data = (await res.json().catch(() => null)) as
        | { error?: { code?: string; message?: string } }
        | null;
      throw new ApiError(
        res.status,
        data?.error?.code ?? "http_error",
        data?.error?.message ?? `Request failed (${res.status})`,
      );
    }
    return res.blob();
  };
  adminInvoices = (params?: QueryParams & { status?: InvoiceStatus }) =>
    this.request<Paginated<PaymentInvoice>>("GET", `/admin/payments${qs(params)}`);
  adminReviewInvoice = (id: string, action: "reject" | "mark_refunded", note: string) =>
    this.request<{ invoice: PaymentInvoice }>("POST", `/admin/payments/${id}/review`, { action, note });
  adminSettings = () => this.request<{ settings: SystemSettings }>("GET", "/admin/settings");
  adminUpdateSettings = (body: Partial<SystemSettings>) =>
    this.request<{ settings: SystemSettings }>("PATCH", "/admin/settings", body);
  adminAnnouncements = () => this.request<{ items: Announcement[] }>("GET", "/admin/announcements");
  adminCreateAnnouncement = (
    title: string,
    body: string,
    schedule?: { starts_at: string | null; ends_at: string | null },
  ) =>
    this.request<{ announcement: Announcement }>("POST", "/admin/announcements", {
      title,
      body,
      ...(schedule ?? {}),
    });
  adminUpdateAnnouncement = (id: string, body: Partial<Announcement>) =>
    this.request<{ announcement: Announcement }>("PATCH", `/admin/announcements/${id}`, body);
  adminDeleteAnnouncement = (id: string) => this.request<{ ok: boolean }>("DELETE", `/admin/announcements/${id}`);
  adminNetworks = () => this.request<{ items: NetworkConfig[] }>("GET", "/admin/networks");
  adminUpdateNetwork = (id: NetworkId, enabled: boolean) =>
    this.request<{ network: NetworkConfig }>("PATCH", `/admin/networks/${id}`, { enabled });
  adminAuditLogs = (params?: QueryParams) => this.request<Paginated<AuditLogEntry>>("GET", `/admin/audit-logs${qs(params)}`);
  adminPlans = () => this.request<{ items: SubscriptionPlan[] }>("GET", "/admin/plans");
  adminUpdatePlan = (id: string, body: Partial<SubscriptionPlan>) =>
    this.request<{ plan: SubscriptionPlan }>("PATCH", `/admin/plans/${id}`, body);
}
