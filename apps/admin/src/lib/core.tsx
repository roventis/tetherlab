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
    import.meta.env.VITE_API_URL as string | undefined,
    import.meta.env.PROD,
    // Dev-only loopback default; eliminated from production bundles.
    import.meta.env.DEV ? "http://127.0.0.1:8787" : undefined,
  );
} catch (e) {
  resolvedApiBase = "https://api.invalid";
  apiConfigError = e instanceof Error ? e.message : "Invalid API configuration";
}
export const API_BASE = resolvedApiBase;

/* Admin Google login (single allowlisted Gmail, enforced server-side).
   Supabase project + publishable key are public client config, same as
   the app/software clients. The Supabase access token is held in
   memory only and sent once to /auth/admin-google; nothing Google is
   written to web storage except the PKCE verifier in sessionStorage
   for the duration of the redirect (cleared on return). */
const SUPABASE_URL = "https://xgnihnwkkwfukhvmxerz.supabase.co";
const SUPABASE_PUBLISHABLE_KEY = "sb_publishable_hmsC5MlMb2ah_wXnwgJ6eg__R47ZVNt";
const ADMIN_GOOGLE_EMAIL = "roventistechnologies@gmail.com";
const PKCE_VERIFIER_KEY = "tetherlab_admin_pkce_verifier";

function base64Url(bytes: Uint8Array): string {
  let bin = "";
  bytes.forEach((b) => { bin += String.fromCharCode(b); });
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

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
  /** Start Google sign-in (full-page redirect to Supabase/Google). */
  loginWithGoogle: () => Promise<void>;
  /** True while the Google redirect callback is being exchanged. */
  googleBusy: boolean;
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
  const [googleBusy, setGoogleBusy] = useState(false);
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
        // Google OAuth callback: Supabase redirects back to /admin/
        // with ?code=... (PKCE). Exchange it for a Supabase token in
        // memory, then for the normal admin session. The server
        // accepts only the one allowlisted admin Gmail.
        const params = new URLSearchParams(window.location.search);
        const code = params.get("code");
        const oauthError = params.get("error_description") ?? params.get("error");
        if (code || oauthError) {
          // Clean the URL first so the code never sits in history.
          window.history.replaceState(null, "", window.location.pathname + window.location.hash);
          const verifier = sessionStorage.getItem(PKCE_VERIFIER_KEY);
          sessionStorage.removeItem(PKCE_VERIFIER_KEY);
          if (oauthError || !code || !verifier) {
            setSessionNotice("Google sign-in was cancelled or expired. Try again.");
          } else {
            setGoogleBusy(true);
            try {
              const tokenRes = await fetch(`${SUPABASE_URL}/auth/v1/token?grant_type=pkce`, {
                method: "POST",
                headers: {
                  apikey: SUPABASE_PUBLISHABLE_KEY,
                  "content-type": "application/json",
                },
                body: JSON.stringify({ auth_code: code, code_verifier: verifier }),
              });
              const tokenData = (await tokenRes.json().catch(() => ({}))) as { access_token?: string };
              if (!tokenRes.ok || !tokenData.access_token) {
                throw new ApiError(401, "google_exchange_failed", "Google sign-in could not be verified. Try again.");
              }
              // Supabase token in memory only, exchanged once.
              const res = await api.adminGoogleLogin(tokenData.access_token);
              api.setAccessToken(res.token, res.expires_in);
              setSessionNotice(null);
              setUser(res.user);
              setConnected(true);
              const cfg = await api.publicConfig().catch(() => null);
              if (cfg) setConfig(cfg);
              return;
            } catch (e) {
              if (e instanceof ApiError && e.code === "admin_not_allowed") {
                setSessionNotice(
                  `This Google account is not allowed for admin. Sign in with ${ADMIN_GOOGLE_EMAIL}.`,
                );
              } else if (e instanceof ApiError && e.status === 429) {
                setSessionNotice("Too many sign-in attempts. Wait one minute, then try again.");
              } else {
                setSessionNotice("Google sign-in could not be completed. Try again.");
              }
            } finally {
              setGoogleBusy(false);
            }
          }
        }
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
      // Generic credential error for 401 only: never reveal which part
      // failed or whether the account exists / has an admin role.
      // Non-credential failures must not masquerade as wrong credentials:
      // rate limiting (429) and server errors get their own message, or
      // the admin keeps retyping a correct password into a lockout.
      if (e instanceof ApiError && e.status === 0) throw e;
      if (e instanceof ApiError && e.status === 429) {
        throw new ApiError(429, "rate_limited", "Too many sign-in attempts. Wait one minute, then try again.");
      }
      if (e instanceof ApiError && e.status !== 401) {
        throw new ApiError(e.status, "sign_in_unavailable", "Sign-in could not be completed right now. Wait a minute and try again.");
      }
      throw new ApiError(401, "sign_in_failed", "Sign-in failed. Check your credentials and try again.");
    }
  }, [api, config]);

  const loginWithGoogle = useCallback(async () => {
    setGoogleBusy(true);
    try {
      const verifier = base64Url(crypto.getRandomValues(new Uint8Array(32)));
      const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
      const challenge = base64Url(new Uint8Array(digest));
      sessionStorage.setItem(PKCE_VERIFIER_KEY, verifier);
      const redirectTo = window.location.origin + window.location.pathname;
      const url =
        `${SUPABASE_URL}/auth/v1/authorize?provider=google&flow_type=pkce` +
        `&redirect_to=${encodeURIComponent(redirectTo)}` +
        `&code_challenge=${challenge}&code_challenge_method=S256` +
        `&login_hint=${encodeURIComponent(ADMIN_GOOGLE_EMAIL)}`;
      window.location.assign(url);
    } catch {
      sessionStorage.removeItem(PKCE_VERIFIER_KEY);
      setGoogleBusy(false);
      setSessionNotice("Google sign-in could not start in this browser. Use email and password below.");
    }
  }, []);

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
        refreshTick, refresh, login, loginWithGoogle, googleBusy, logout, logoutAll,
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
