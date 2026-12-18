import type { PublicConfig } from "./types.js";

/**
 * Google Identity Services (GIS) web sign-in helpers (Phase 6E).
 *
 * The GIS script is loaded only from https://accounts.google.com and only
 * when the API reports Google login enabled with a web client id. The ID
 * token ("credential") handed to the callback is passed straight to the
 * API for server-side verification; it is never logged or stored here.
 * No silent/auto sign-in: `auto_select` stays false and One Tap is not
 * prompted — only the official rendered button starts a flow.
 */

export const GOOGLE_GIS_SCRIPT_URL = "https://accounts.google.com/gsi/client";

export const GOOGLE_LINK_REQUIRED_MESSAGE =
  "An account with this email already exists. Sign in with your password first, then link Google in Settings.";

export const GOOGLE_LAST_METHOD_MESSAGE =
  "Google is your only sign-in method, so it cannot be unlinked. Add a password first, then unlink Google.";

export const GOOGLE_DISABLED_MESSAGE =
  "Google sign-in is not available on this deployment. Use your email and password.";

export const GOOGLE_REAUTH_REQUIRED_MESSAGE =
  "For your security, confirm your current password to continue. If you signed in with Google only, sign in again and retry within 10 minutes.";

/**
 * True when link/unlink was refused pending recent reauthentication
 * (401 `reauth_required`): password accounts must supply their current
 * password; Google-only accounts must have signed in within 10 minutes.
 * Callers re-prompt for the password instead of treating this as a
 * session expiry.
 */
export function isReauthRequired(e: unknown): boolean {
  const apiError = e as { status?: unknown; code?: unknown } | null;
  return apiError?.status === 401 && apiError?.code === "reauth_required";
}

export type GoogleLoginState =
  | { status: "enabled"; clientId: string }
  | { status: "loading"; clientId: null }
  | { status: "disabled"; clientId: null; reason: string };

/**
 * Decide whether the Google button may render. Fails closed: a missing
 * config (API unreachable / not loaded yet is "loading" only when there is
 * no config error), a disabled flag, or a missing/blank client id all keep
 * the GIS script unloaded and the button unrendered.
 */
export function googleLoginState(
  config: Pick<PublicConfig, "google_login_enabled" | "google_web_client_id"> | null | undefined,
  configError?: string | null,
): GoogleLoginState {
  if (!config) {
    if (configError) return { status: "disabled", clientId: null, reason: GOOGLE_DISABLED_MESSAGE };
    return { status: "loading", clientId: null };
  }
  const clientId = config.google_web_client_id?.trim();
  if (config.google_login_enabled !== true || !clientId) {
    return { status: "disabled", clientId: null, reason: GOOGLE_DISABLED_MESSAGE };
  }
  return { status: "enabled", clientId };
}

/** Map Google-flow API errors to clear, non-leaking user messages. */
export function googleErrorMessage(e: unknown): string {
  // Duck-typed ApiError (status/code/message) to avoid a runtime import cycle.
  const apiError = e as { status?: unknown; code?: unknown; message?: unknown } | null;
  if (apiError && typeof apiError.status === "number" && typeof apiError.code === "string") {
    const e = { status: apiError.status, code: apiError.code, message: String(apiError.message ?? "") };
    if (e.status === 409 && e.code === "account_link_required") {
      return GOOGLE_LINK_REQUIRED_MESSAGE;
    }
    if (e.status === 401 && e.code === "reauth_required") {
      return GOOGLE_REAUTH_REQUIRED_MESSAGE;
    }
    if (
      e.code === "last_auth_method" ||
      e.code === "last_sign_in_method" ||
      e.code === "cannot_unlink_last_method" ||
      e.code === "last_identity" ||
      /last.*(sign-in|auth|identity|method)/i.test(e.message)
    ) {
      return GOOGLE_LAST_METHOD_MESSAGE;
    }
    if (e.code === "google_login_disabled" || e.code === "google_disabled") {
      return GOOGLE_DISABLED_MESSAGE;
    }
    if (e.status === 0) return e.message;
    if (e.message && e.message !== `Request failed (${e.status})`) return e.message;
    return "Google sign-in failed. Try again, or use your email and password.";
  }
  return e instanceof Error ? e.message : "Google sign-in failed. Try again.";
}

/* ---------------- GIS typings (minimal, official surface only) ---------------- */

export interface GoogleCredentialResponse {
  /** Google ID token. Memory only; send to the API, never store/log. */
  credential?: string;
  select_by?: string;
}

export interface GoogleAccountsId {
  initialize(config: {
    client_id: string;
    callback: (response: GoogleCredentialResponse) => void;
    auto_select?: boolean;
    cancel_on_tap_outside?: boolean;
    context?: "signin" | "signup" | "use";
    itp_support?: boolean;
    use_fedcm_for_prompt?: boolean;
  }): void;
  renderButton(
    parent: HTMLElement,
    options: {
      type?: "standard" | "icon";
      theme?: "outline" | "filled_blue" | "filled_black";
      size?: "large" | "medium" | "small";
      text?: "signin_with" | "signup_with" | "continue_with" | "signin";
      shape?: "rectangular" | "pill" | "circle" | "square";
      logo_alignment?: "left" | "center";
      width?: number;
      locale?: string;
    },
  ): void;
  cancel(): void;
  disableAutoSelect(): void;
}

declare global {
  interface Window {
    google?: { accounts: { id: GoogleAccountsId } };
  }
}

/* ---------------- script loading ---------------- */

interface ScriptElementLike {
  src: string;
  async: boolean;
  defer: boolean;
  referrerPolicy?: string;
  onload: (() => void) | null;
  onerror: (() => void) | null;
  remove?: () => void;
}

interface DocumentLike {
  createElement(tag: "script"): ScriptElementLike;
  head: { appendChild(el: ScriptElementLike): void };
  querySelector?(selector: string): unknown;
}

let gisLoadPromise: Promise<GoogleAccountsId> | null = null;

/**
 * Load the GIS client exactly once per page, from accounts.google.com only.
 * Injectable document/window for tests. A failed load clears the cache so a
 * later explicit retry can try again.
 */
export function loadGoogleIdentity(
  doc: DocumentLike = document as unknown as DocumentLike,
  win: { google?: { accounts: { id: GoogleAccountsId } } } = window,
): Promise<GoogleAccountsId> {
  if (win.google?.accounts?.id) return Promise.resolve(win.google.accounts.id);
  if (gisLoadPromise) return gisLoadPromise;
  gisLoadPromise = new Promise<GoogleAccountsId>((resolve, reject) => {
    const script = doc.createElement("script");
    script.src = GOOGLE_GIS_SCRIPT_URL;
    script.async = true;
    script.defer = true;
    script.referrerPolicy = "strict-origin-when-cross-origin";
    script.onload = () => {
      const id = win.google?.accounts?.id;
      if (id) resolve(id);
      else {
        gisLoadPromise = null;
        reject(new Error("Google sign-in failed to load. Use your email and password."));
      }
    };
    script.onerror = () => {
      gisLoadPromise = null;
      script.remove?.();
      reject(new Error("Google sign-in failed to load. Use your email and password."));
    };
    doc.head.appendChild(script);
  });
  return gisLoadPromise;
}

/** Test hook: forget the cached load promise. */
export function resetGoogleIdentityLoaderForTests(): void {
  gisLoadPromise = null;
}

/* ---------------- button rendering ---------------- */

let initializedClientId: string | null = null;
let credentialHandler: ((credential: string) => void) | null = null;
let credentialErrorHandler: ((message: string) => void) | null = null;

/**
 * Initialize GIS (once per client id) with a dispatcher to the currently
 * mounted button's handler, then render the official button into `parent`.
 * Scopes are implicit to the ID token flow (openid/email/profile); no
 * access token or extra scope is requested. Returns a cleanup function
 * that detaches this button's handler.
 */
export async function renderGoogleButton(options: {
  parent: HTMLElement;
  clientId: string;
  text: "signin_with" | "signup_with" | "continue_with";
  context: "signin" | "signup" | "use";
  width?: number;
  onCredential: (credential: string) => void;
  onError: (message: string) => void;
}): Promise<() => void> {
  const id = await loadGoogleIdentity();
  credentialHandler = options.onCredential;
  credentialErrorHandler = options.onError;
  if (initializedClientId !== options.clientId) {
    id.initialize({
      client_id: options.clientId,
      callback: (response) => {
        if (response.credential) credentialHandler?.(response.credential);
        else credentialErrorHandler?.("Google sign-in was cancelled or returned no credential. Try again.");
      },
      auto_select: false,
      cancel_on_tap_outside: true,
      context: options.context,
      itp_support: true,
    });
    initializedClientId = options.clientId;
  }
  options.parent.replaceChildren();
  id.renderButton(options.parent, {
    type: "standard",
    theme: "outline",
    size: "large",
    text: options.text,
    shape: "rectangular",
    logo_alignment: "left",
    width: options.width ?? 320,
  });
  return () => {
    if (credentialHandler === options.onCredential) credentialHandler = null;
    if (credentialErrorHandler === options.onError) credentialErrorHandler = null;
  };
}
