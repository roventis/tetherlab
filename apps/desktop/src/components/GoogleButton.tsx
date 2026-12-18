import { useEffect, useRef, useState } from "react";
import {
  googleLoginState, renderGoogleButton, type PublicConfig,
} from "@tetherlab/shared";

/**
 * Official Google Identity Services rendered button (Phase 6E).
 *
 * Renders only when the API config enables Google login with a web client
 * id; otherwise a clear disabled state is shown and the GIS script is
 * never loaded. No One Tap prompt, no auto sign-in. The credential is
 * handed to the parent exactly once and never logged or stored here.
 */
export function GoogleButton({
  config,
  configError,
  text,
  busy,
  onCredential,
  onError,
}: {
  config: PublicConfig | null;
  configError?: string | null;
  text: "signin_with" | "signup_with" | "continue_with";
  busy?: boolean;
  onCredential: (credential: string) => void;
  onError: (message: string) => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);
  const state = googleLoginState(config, configError);
  const handlerRef = useRef({ onCredential, onError });
  handlerRef.current = { onCredential, onError };

  useEffect(() => {
    if (state.status !== "enabled" || !hostRef.current) return;
    let cancelled = false;
    let cleanup: (() => void) | undefined;
    setLoadError(null);
    const width = Math.min(400, Math.max(240, hostRef.current.clientWidth || 320));
    renderGoogleButton({
      parent: hostRef.current,
      clientId: state.clientId,
      text,
      context: text === "signup_with" ? "signup" : text === "continue_with" ? "use" : "signin",
      width,
      onCredential: (credential) => handlerRef.current.onCredential(credential),
      onError: (message) => handlerRef.current.onError(message),
    })
      .then((fn) => {
        if (cancelled) fn();
        else cleanup = fn;
      })
      .catch((e: unknown) => {
        if (!cancelled) {
          setLoadError(e instanceof Error ? e.message : "Google sign-in failed to load.");
        }
      });
    return () => {
      cancelled = true;
      cleanup?.();
    };
    // Re-render when enablement/client/text changes or the user retries.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state.status, state.clientId, text, retryNonce]);

  if (state.status === "loading") {
    return (
      <p role="status" className="text-center text-sm text-text-secondary">
        Checking Google sign-in availability…
      </p>
    );
  }
  if (state.status === "disabled") {
    return (
      <p className="rounded-md border border-border bg-surface px-4 py-3 text-center text-sm text-text-secondary">
        {state.reason}
      </p>
    );
  }
  return (
    <div className="space-y-2">
      <div
        ref={hostRef}
        role="group"
        aria-label="Sign in with Google"
        aria-busy={busy || undefined}
        className={`flex min-h-11 justify-center ${busy ? "pointer-events-none opacity-60" : ""}`}
      />
      {busy && (
        <p role="status" className="text-center text-sm text-text-secondary">
          Signing in with Google…
        </p>
      )}
      {loadError && (
        <p role="alert" className="text-center text-sm text-error">
          {loadError}{" "}
          <button
            type="button"
            className="font-semibold underline focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => setRetryNonce((n) => n + 1)}
          >
            Retry
          </button>
        </p>
      )}
    </div>
  );
}
