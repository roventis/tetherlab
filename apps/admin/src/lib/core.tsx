import {
  createContext, useCallback, useContext, useEffect, useMemo, useRef, useState,
  type ReactNode,
} from "react";
import {
  ApiError, TetherLabApi, resolveApiBase, type PublicConfig, type User,
} from "@tetherlab/shared";

/**
 * Explicit API configuration. Development defaults to the loopback API;
 * production builds fail closed (visible configuration error) when
 * VITE_API_URL is missing, loopback, or non-HTTPS — never a silent fallback.
 * Local production-bundle scans should build with
 * VITE_API_URL=https://api.example.invalid
 */
let resolvedApiBase: string;
let apiConfigError: string | null = null;
try {
  resolvedApiBase = resolveApiBase(
    (import.meta.env.VITE_API_BASE_URL ?? import.meta.env.VITE_API_URL) as string | undefined,
    import.meta.env.PROD,
    // Dev-only loopback default; eliminated from production bundles.
    import.meta.env.DEV ? "http://127.0.0.1:8787" : undefined,
  );
} catch (e) {
  resolvedApiBase = "https://api.invalid";
  apiConfigError = e instanceof Error ? e.message : "Invalid API configuration";
}
export const API_BASE = resolvedApiBase;

interface AdminContextValue {
  api: TetherLabApi;
  config: PublicConfig | null;
  configError: string | null;
  /** Non-sensitive notice shown on the sign-in screen (e.g. session expired). */
  sessionNotice: string | null;
  user: User | null;
  booting: boolean;
  connected: boolean;
  refreshTick: number;
  refresh: () => void;
  login: (email: string, password: string) => Promise<void>;
  loginWithGoogle: (credential: string) => Promise<void>;
  logout: () => Promise<void>;
  logoutAll: () => Promise<void>;
}

const AdminContext = createContext<AdminContextValue | null>(null);

export function useAdmin(): AdminContextValue {
  const ctx = useContext(AdminContext);
  if (!ctx) throw new Error("useAdmin outside provider");
  return ctx;
}

/**
 * Browser session model: 15-minute access token in memory only (inside the
 * API client), refresh via the HttpOnly cookie. Nothing is written to web
 * storage. Firebase ID tokens are memory-only and exchanged for a server
 * session; Firebase refresh tokens are never stored.
 */
export function AdminProvider({ children }: { children: ReactNode }) {
  const [config, setConfig] = useState<PublicConfig | null>(null);
  const [configError, setConfigError] = useState<string | null>(apiConfigError);
  const [sessionNotice, setSessionNotice] = useState<string | null>(null);
  const [user, setUser] = useState<User | null>(null);
  const [booting, setBooting] = useState(true);
  const [connected, setConnected] = useState(false);
  const [refreshTick, setRefreshTick] = useState(0);
  const bootedRef = useRef(false);
  const api = useMemo(
    // "admin-browser" + app "admin": the server issues/selects a per-app
    // refresh cookie separate from the desktop browser session.
    () => new TetherLabApi(API_BASE, { clientType: "admin-browser", app: "admin" }),
    [],
  );
  const refresh = useCallback(() => setRefreshTick((t) => t + 1), []);

  useEffect(() => {
    api.setRefreshHandler(async () => {
      const res = await api.refresh();
      setUser(res.user);
      return res;
    });
    api.setSessionExpiredHandler(() => {
      // Preserve the current hash route so sign-in returns to the same page.
      setUser(null);
      setConnected(false);
      setSessionNotice("Your session expired. Sign in again to continue.");
    });
    return () => {
      api.setRefreshHandler(null);
      api.setSessionExpiredHandler(null);
    };
  }, [api]);

  useEffect(() => {
    if (bootedRef.current) return;
    bootedRef.current = true;
    // No cancellation flag: boot runs once (guarded above) and must complete
    // even under StrictMode's dev double-effect, or the session never restores.
    (async () => {
      if (apiConfigError) {
        setBooting(false);
        return;
      }
      try {
        const cfg = await api.publicConfig();
        setConfig(cfg);
        setConnected(true);
        // Restore from the HttpOnly refresh cookie, then verify with /auth/me.
        const restored = await api.refreshSession({ notifyExpired: false });
        if (restored) {
          const { user: me } = await api.me();
          setUser(me);
        }
      } catch (e) {
        if (e instanceof ApiError && e.status === 401) {
          setUser(null);
        } else {
          setConfigError(e instanceof Error ? e.message : "Cannot reach the TETHERLAB API");
          setConnected(false);
        }
      } finally {
        setBooting(false);
      }
    })();
  }, [api]);

  /* Realtime: fetch-streamed SSE with Authorization header (no query token),
     reconnecting with backoff and a fresh token; stops on logout/expiry. */
  useEffect(() => {
    if (!user) return;
    const controller = new AbortController();
    void api.subscribeEvents({
      signal: controller.signal,
      onStatus: setConnected,
      onEvent: (event) => {
        if (event !== "update") return;
        setConnected(true);
        refresh();
      },
    });
    return () => controller.abort();
  }, [api, user, refresh]);

  const login = useCallback(async (email: string, password: string) => {
    try {
      if (config?.auth_mode === "firebase" && config.firebase) {
        const controller = new AbortController();
        const timer = setTimeout(() => controller.abort(), 15_000);
        let data: { idToken?: string };
        try {
          const res = await fetch(
            `https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword?key=${config.firebase.api_key}`,
            {
              method: "POST",
              headers: { "content-type": "application/json" },
              body: JSON.stringify({ email, password, returnSecureToken: true }),
              signal: controller.signal,
            },
          );
          data = (await res.json().catch(() => ({}))) as { idToken?: string };
          if (!res.ok || !data.idToken) {
            throw new ApiError(401, "firebase_auth", "Sign-in failed");
          }
        } finally {
          clearTimeout(timer);
        }
        // ID token in memory only, exchanged for a server session.
        const res = await api.session("admin-browser", data.idToken);
        api.setAccessToken(res.token, res.expires_in);
        setSessionNotice(null);
        setUser(res.user);
        return;
      }
      const res = await api.login(email, password, "admin-browser");
      api.setAccessToken(res.token, res.expires_in);
      setSessionNotice(null);
      setUser(res.user);
    } catch (e) {
      // Generic credential error: never reveal which part failed or whether
      // the account exists / has an admin role.
      if (e instanceof ApiError && e.status === 0) throw e;
      throw new ApiError(401, "sign_in_failed", "Sign-in failed. Check your credentials and try again.");
    }
  }, [api, config]);

  /**
   * Google web sign-in for the admin app. Same account model as the
   * website: Google proves identity only and grants no admin role —
   * RBAC is still enforced by the API on every request. Errors stay
   * generic except the account-link conflict, which the user must act on.
   */
  const loginWithGoogle = useCallback(async (credential: string) => {
    try {
      const res = await api.googleWebLogin(credential);
      api.setAccessToken(res.token, res.expires_in);
      try {
        const { user: me } = await api.me();
        setSessionNotice(null);
        setUser(me);
      } catch {
        setSessionNotice(null);
        setUser(res.user);
      }
    } catch (e) {
      if (e instanceof ApiError && (e.status === 0 || e.code === "account_link_required")) throw e;
      throw new ApiError(401, "sign_in_failed", "Sign-in failed. Check your credentials and try again.");
    }
  }, [api]);

  const doLogout = useCallback(
    async (all: boolean) => {
      let notice: string | null = null;
      try {
        if (all) await api.logoutAll();
        else await api.logout();
      } catch {
        // Local session is cleared regardless. A failed logout-all must
        // not silently claim every session was revoked: surface it on
        // the sign-in screen.
        if (all) {
          notice =
            "Signed out here, but the server could not confirm sign-out everywhere. Other sessions may still be active.";
        }
      } finally {
        api.setAccessToken(null);
        setUser(null);
        setConnected(false);
        setSessionNotice(notice);
      }
    },
    [api],
  );

  const logout = useCallback(() => doLogout(false), [doLogout]);
  const logoutAll = useCallback(() => doLogout(true), [doLogout]);

  return (
    <AdminContext.Provider
      value={{
        api, config, configError, sessionNotice, user, booting, connected,
        refreshTick, refresh, login, loginWithGoogle, logout, logoutAll,
      }}
    >
      {children}
    </AdminContext.Provider>
  );
}

export function useAsync<T>(
  loader: () => Promise<T>,
  deps: unknown[],
): { data: T | null; error: string | null; loading: boolean; reload: () => void } {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [nonce, setNonce] = useState(0);
  const loaderRef = useRef(loader);
  loaderRef.current = loader;
  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    loaderRef.current()
      .then((result) => {
        if (!cancelled) {
          setData(result);
          setError(null);
        }
      })
      .catch((e: unknown) => {
        if (!cancelled) setError(e instanceof Error ? e.message : "Request failed");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce]);
  return { data, error, loading, reload: () => setNonce((n) => n + 1) };
}

export function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : "Something went wrong";
}
