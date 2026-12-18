import {
  createContext, useCallback, useContext, useEffect, useMemo, useRef, useState,
  type ReactNode,
} from "react";
import {
  ApiError, TetherLabApi, resolveApiBase,
  type AuthResponse, type ClientType, type PublicConfig, type User,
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

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const CLIENT_TYPE: ClientType = isTauri() ? "tauri" : "browser";

/**
 * Refresh-token storage (Tauri only): OS credential store via the existing
 * Tauri IPC commands. The access token is memory-only in the API client and
 * the browser build relies on the HttpOnly refresh cookie, so nothing is
 * written to web storage. Credential-store failures throw — there is no
 * web-storage fallback.
 */
async function storeRefreshToken(token: string | null): Promise<void> {
  const { invoke } = await import("@tauri-apps/api/core");
  if (token) await invoke("store_session_token", { token });
  else await invoke("clear_session_token");
}

async function loadRefreshToken(): Promise<string | null> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string | null>("get_session_token");
}

/* Firebase Auth REST (used only when the API reports auth_mode=firebase).
   The web API key is a public client identifier, not a secret; privileged
   operations still go through the Rust API. The Firebase ID token is held
   in memory only and exchanged for a server session; the Firebase refresh
   token is never stored. */
async function firebaseAuthRequest(
  apiKey: string, endpoint: string, body: Record<string, unknown>,
): Promise<Record<string, string>> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 15_000);
  try {
    const res = await fetch(
      `https://identitytoolkit.googleapis.com/v1/accounts:${endpoint}?key=${apiKey}`,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
        signal: controller.signal,
      },
    );
    const data = (await res.json().catch(() => ({}))) as Record<string, string> & {
      error?: { message?: string };
    };
    if (!res.ok) {
      throw new ApiError(res.status, "firebase_auth", data.error?.message ?? "Firebase authentication failed");
    }
    return data;
  } catch (e) {
    if (e instanceof ApiError) throw e;
    throw new ApiError(0, "network_unreachable", "Cannot reach the authentication service.");
  } finally {
    clearTimeout(timer);
  }
}

const FORGOT_GENERIC =
  "If an account exists for this email, password-reset instructions will be sent.";

interface AppContextValue {
  api: TetherLabApi;
  config: PublicConfig | null;
  configError: string | null;
  /** Non-sensitive notice shown on the sign-in screen (e.g. session expired). */
  sessionNotice: string | null;
  user: User | null;
  booting: boolean;
  connected: boolean;
  /** Increments on SSE updates / polling tick; pages refetch on change. */
  refreshTick: number;
  refresh: () => void;
  login: (email: string, password: string) => Promise<void>;
  loginWithGoogle: (credential: string) => Promise<void>;
  register: (fullName: string, email: string, password: string) => Promise<void>;
  forgotPassword: (email: string) => Promise<string>;
  resetPassword: (token: string, newPassword: string) => Promise<string>;
  logout: () => Promise<void>;
  logoutAll: () => Promise<void>;
  setUser: (user: User) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("useApp outside provider");
  return ctx;
}

export function AppProvider({ children }: { children: ReactNode }) {
  const [config, setConfig] = useState<PublicConfig | null>(null);
  const [configError, setConfigError] = useState<string | null>(apiConfigError);
  const [sessionNotice, setSessionNotice] = useState<string | null>(null);
  const [user, setUser] = useState<User | null>(null);
  const [booting, setBooting] = useState(true);
  const [connected, setConnected] = useState(false);
  const [refreshTick, setRefreshTick] = useState(0);
  const bootedRef = useRef(false);

  const api = useMemo(
    // app "desktop" for both the browser ("browser") and Tauri ("tauri")
    // builds, so session endpoints select the desktop refresh cookie.
    () => new TetherLabApi(API_BASE, { clientType: CLIENT_TYPE, app: "desktop" }),
    [],
  );
  const refresh = useCallback(() => setRefreshTick((t) => t + 1), []);

  /**
   * Install a server session: access token stays in client memory; a Tauri
   * refresh token goes to the OS credential store (failure is surfaced and
   * the session is not kept). Browser refresh tokens are cookie-only.
   */
  const applySession = useCallback(
    async (res: AuthResponse) => {
      api.setAccessToken(res.token, res.expires_in);
      if (CLIENT_TYPE === "tauri") {
        if (!res.refresh_token) {
          api.setAccessToken(null);
          throw new ApiError(0, "session_error", "The server did not return a refresh token for the desktop app.");
        }
        try {
          await storeRefreshToken(res.refresh_token);
        } catch {
          api.setAccessToken(null);
          await api.logout(res.refresh_token).catch(() => undefined);
          throw new ApiError(
            0,
            "credential_store",
            "Could not store the session in the operating-system credential store. Sign-in was not kept.",
          );
        }
      }
      setSessionNotice(null);
      setUser(res.user);
    },
    [api],
  );

  /* Single-flight refresh handler used by the client on 401 / SSE expiry. */
  useEffect(() => {
    api.setRefreshHandler(async () => {
      if (CLIENT_TYPE === "tauri") {
        const stored = await loadRefreshToken();
        if (!stored) return false;
        const res = await api.refresh(stored);
        // Rotation: persist the replacement before trusting the session.
        if (res.refresh_token) {
          try {
            await storeRefreshToken(res.refresh_token);
          } catch {
            api.setAccessToken(null);
            throw new ApiError(
              0,
              "credential_store",
              "Could not update the session in the operating-system credential store.",
            );
          }
        }
        setUser(res.user);
        return res;
      }
      const res = await api.refresh();
      setUser(res.user);
      return res;
    });
    api.setSessionExpiredHandler(() => {
      // Preserve the current hash route so sign-in returns to the same page.
      setUser(null);
      setConnected(false);
      setSessionNotice("Your session expired. Sign in again to continue.");
      if (CLIENT_TYPE === "tauri") {
        void storeRefreshToken(null).catch(() =>
          setSessionNotice(
            "Your session expired. Sign in again to continue. The stored session could not be cleared from the credential store.",
          ),
        );
      }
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
        // Restore the session from the refresh cookie (browser) or the
        // credential-store refresh token (Tauri), then verify with /auth/me.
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
     reconnecting with backoff and a fresh token; 30s health polling. */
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
        api.publicConfig().then(setConfig).catch(() => undefined);
      },
    });
    const poll = window.setInterval(() => {
      api.health()
        .then(() => setConnected(true))
        .catch(() => setConnected(false));
    }, 30_000);
    return () => {
      controller.abort();
      window.clearInterval(poll);
    };
  }, [api, user, refresh]);

  const login = useCallback(async (email: string, password: string) => {
    if (config?.auth_mode === "firebase" && config.firebase) {
      const data = await firebaseAuthRequest(config.firebase.api_key, "signInWithPassword", {
        email, password, returnSecureToken: true,
      });
      if (!data.idToken) throw new ApiError(401, "firebase_auth", "Sign-in failed. Check your credentials and try again.");
      // ID token in memory only; exchanged for a server session. The
      // Firebase refresh token in the response is deliberately discarded.
      const res = await api.session(CLIENT_TYPE, data.idToken);
      await applySession(res);
      return;
    }
    const res = await api.login(email, password, CLIENT_TYPE);
    await applySession(res);
  }, [api, applySession, config]);

  /**
   * Google web sign-in (browser build only; GIS does not run in Tauri).
   * The credential goes straight to the API; the session then follows the
   * same model as password login (access token in memory, HttpOnly
   * refresh cookie), and /auth/me reloads the authoritative user/role.
   */
  const loginWithGoogle = useCallback(async (credential: string) => {
    if (CLIENT_TYPE === "tauri") {
      throw new ApiError(0, "google_unavailable", "Google sign-in is available in the web version. Use your email and password in the desktop app.");
    }
    const res = await api.googleWebLogin(credential);
    await applySession(res);
    try {
      const { user: me } = await api.me();
      setUser(me);
    } catch {
      // Session response already carried the user; /auth/me is a refresh.
    }
  }, [api, applySession]);

  const register = useCallback(async (fullName: string, email: string, password: string) => {
    if (config?.auth_mode === "firebase" && config.firebase) {
      const data = await firebaseAuthRequest(config.firebase.api_key, "signUp", {
        email, password, returnSecureToken: true,
      });
      if (!data.idToken) throw new ApiError(401, "firebase_auth", "Registration failed. Try again.");
      await firebaseAuthRequest(config.firebase.api_key, "sendOobCode", {
        requestType: "VERIFY_EMAIL", idToken: data.idToken,
      }).catch(() => undefined);
      const res = await api.session(CLIENT_TYPE, data.idToken);
      await applySession(res);
      return;
    }
    const res = await api.register(fullName, email, password, CLIENT_TYPE);
    await applySession(res);
  }, [api, applySession, config]);

  const forgotPassword = useCallback(async (email: string): Promise<string> => {
    // Generic response either way: never reveal whether the account exists.
    try {
      if (config?.auth_mode === "firebase" && config.firebase) {
        await firebaseAuthRequest(config.firebase.api_key, "sendOobCode", {
          requestType: "PASSWORD_RESET", email,
        });
      } else {
        await api.forgotPassword(email);
      }
    } catch (e) {
      if (e instanceof ApiError && e.status === 0) throw e;
      // Swallow account-specific errors behind the generic message.
    }
    return FORGOT_GENERIC;
  }, [api, config]);

  const resetPassword = useCallback(async (token: string, newPassword: string): Promise<string> => {
    if (config?.auth_mode === "firebase" && config.firebase) {
      await firebaseAuthRequest(config.firebase.api_key, "resetPassword", {
        oobCode: token, newPassword,
      });
      return "Password updated. Sign in with your new password.";
    }
    const res = await api.resetPassword(token, newPassword);
    return res.message || "Password updated. Sign in with your new password.";
  }, [api, config]);

  const doLogout = useCallback(
    async (all: boolean) => {
      let stored: string | undefined;
      if (CLIENT_TYPE === "tauri") {
        stored = (await loadRefreshToken().catch(() => null)) ?? undefined;
      }
      const notices: string[] = [];
      try {
        if (all) await api.logoutAll(stored);
        else await api.logout(stored);
      } catch {
        // Local session is cleared regardless. A failed logout-all must
        // not silently claim every session was revoked: surface it on
        // the sign-in screen.
        if (all) {
          notices.push(
            "Signed out here, but the server could not confirm sign-out everywhere. Other sessions may still be active.",
          );
        }
      } finally {
        api.setAccessToken(null);
        setUser(null);
        setConnected(false);
        if (CLIENT_TYPE === "tauri") {
          await storeRefreshToken(null).catch(() =>
            notices.push(
              "Signed out, but the stored session could not be cleared from the credential store.",
            ),
          );
        }
        setSessionNotice(notices.length ? notices.join(" ") : null);
      }
    },
    [api],
  );

  const logout = useCallback(() => doLogout(false), [doLogout]);
  const logoutAll = useCallback(() => doLogout(true), [doLogout]);

  const value: AppContextValue = {
    api, config, configError, sessionNotice, user, booting, connected,
    refreshTick, refresh, login, loginWithGoogle, register, forgotPassword, resetPassword,
    logout, logoutAll, setUser,
  };
  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

/* ---------------- data hook ---------------- */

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
