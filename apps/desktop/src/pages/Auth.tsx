import { useState, type FormEvent } from "react";
import { FlaskConical, ShieldCheck, TestTube2 } from "lucide-react";
import { Badge, Button, Card, Field, Input, useToast } from "../components/ui";
import {
  AuthShell, Checkbox, Container, Feedback, FormCard, TopHeader,
} from "@tetherlab/design-system";
import { googleErrorMessage, isValidEmail, passwordIssues } from "@tetherlab/shared";
import { CLIENT_TYPE, errorMessage, useApp } from "../lib/core";
import { GoogleButton } from "../components/GoogleButton";

type View = "login" | "register" | "forgot" | "reset";

/**
 * Read a one-time reset token from the hash (e.g. #/reset?reset_token=…)
 * exactly once, then scrub it from the URL/history so it is not retained
 * in browser history or copied links. Tokens are never generated into URLs
 * by this app; manual entry is always available.
 */
function takeResetTokenFromHash(): string {
  if (typeof window === "undefined") return "";
  const hash = window.location.hash;
  const queryStart = hash.indexOf("?");
  if (queryStart < 0) return "";
  const params = new URLSearchParams(hash.slice(queryStart + 1));
  const token = params.get("reset_token") ?? params.get("token") ?? "";
  if (!token) return "";
  params.delete("reset_token");
  params.delete("token");
  const route = hash.slice(0, queryStart);
  const rest = params.toString();
  window.history.replaceState(
    null,
    "",
    `${window.location.pathname}${window.location.search}${route}${rest ? `?${rest}` : ""}`,
  );
  return token;
}

export function AuthPage() {
  const { login, loginWithGoogle, register, forgotPassword, resetPassword, config, configError, sessionNotice } = useApp();
  const toast = useToast();
  const [initialResetToken] = useState(takeResetTokenFromHash);
  const [view, setView] = useState<View>(initialResetToken ? "reset" : "login");
  const [resetToken, setResetToken] = useState(initialResetToken);
  const [fullName, setFullName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [terms, setTerms] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const firebaseMode = config?.auth_mode === "firebase";

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    setNotice(null);
    if (view !== "reset" && !isValidEmail(email)) {
      setError("Enter a valid email address.");
      return;
    }
    if (view === "reset") {
      if (!resetToken.trim()) return setError("Enter the reset token from your email.");
      const issues = passwordIssues(password);
      if (issues.length) return setError(`Password needs ${issues.join(", ")}.`);
      if (password !== confirm) return setError("Passwords do not match.");
    }
    if (view === "register") {
      if (fullName.trim().length < 2) return setError("Enter your full name.");
      const issues = passwordIssues(password);
      if (issues.length) return setError(`Password needs ${issues.join(", ")}.`);
      if (password !== confirm) return setError("Passwords do not match.");
      if (!terms) return setError("Accept the terms to create an account.");
    }
    setBusy(true);
    try {
      if (view === "login") {
        await login(email.trim(), password);
        toast("success", "Signed in", "Welcome back to TETHERLAB.");
      } else if (view === "register") {
        await register(fullName.trim(), email.trim(), password);
        toast(
          "success",
          "Account created",
          firebaseMode
            ? "Check your inbox to verify your email."
            : "500 fictional demo credits were added to your demo wallet.",
        );
      } else if (view === "forgot") {
        const message = await forgotPassword(email.trim());
        setNotice(message);
      } else {
        const message = await resetPassword(resetToken.trim(), password);
        setResetToken("");
        setPassword("");
        setConfirm("");
        setNotice(message);
        setView("login");
      }
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function googleCredential(credential: string) {
    setError(null);
    setNotice(null);
    setBusy(true);
    try {
      await loginWithGoogle(credential);
      toast("success", "Signed in", "Welcome to TETHERLAB.");
    } catch (err) {
      // Includes the 409 account-link-required guidance.
      setError(googleErrorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="min-h-full bg-background text-text-primary">
      <TopHeader
        brand={
          <div className="flex items-center gap-3">
            <span className="flex h-10 w-10 items-center justify-center rounded-md bg-accent font-mono text-lg font-semibold text-white">₮</span>
            <span>
              <span className="block font-display text-lg font-bold text-text-primary">TETHERLAB</span>
              <span className="block font-mono text-xs font-semibold uppercase tracking-wider text-accent">Educational USDT simulator</span>
            </span>
          </div>
        }
        actions={<Badge tone={firebaseMode ? "accent" : "warning"}>{firebaseMode ? "Firebase Auth" : "Local dev auth"}</Badge>}
      />
      <Container className="grid gap-8 py-10 lg:grid-cols-2 lg:py-16">
        <section className="max-w-xl">
          <p className="font-mono text-xs font-semibold uppercase tracking-wider text-accent">Local simulation · testnet education</p>
          <h1 className="mt-2 font-display text-3xl font-bold text-text-primary sm:text-4xl">
            Learn how USDT transfers work — without risking a cent.
          </h1>
          <p className="mt-4 text-sm leading-relaxed text-text-secondary">
            Simulate TRC20, ERC20 and BEP20 transfer flows locally with fictional
            values, then explore verified testnet configuration. Simulated USDT
            is never real, never redeemable, and never touches a blockchain.
          </p>
          <div className="mt-8 space-y-3 text-sm text-text-primary">
            <p className="flex items-center gap-3"><FlaskConical className="h-5 w-5 text-info" /> Local simulation mode with fictional demo credits</p>
            <p className="flex items-center gap-3"><TestTube2 className="h-5 w-5 text-warning" /> Testnet mode: read-only network configuration, clearly separated</p>
            <p className="flex items-center gap-3"><ShieldCheck className="h-5 w-5 text-accent" /> No seed phrases, no private keys, no counterfeit tokens — ever</p>
          </div>
          <p className="mt-8 text-xs leading-relaxed text-text-secondary">
            TETHERLAB is an educational product. It is not affiliated with Tether
            and does not issue, sell or redeem USDT.
          </p>
        </section>

        <AuthShell
          title={view === "login" ? "Sign in" : view === "register" ? "Create account" : view === "forgot" ? "Reset password" : "Set a new password"}
          description="Access your fictional demo wallet and local simulation history."
        >
          <div className="mt-6 space-y-4">
            {configError && (
              <Feedback tone="error">
                {configError}
                {configError.startsWith("Configuration error")
                  ? " Fix the deployment configuration and reload."
                  : <> Start the local API (<code className="font-mono">npm run dev:api</code>) and reload.</>}
              </Feedback>
            )}
            {sessionNotice && !error && <Feedback tone="error">{sessionNotice}</Feedback>}
            {notice && <Feedback tone="success">{notice}</Feedback>}
            {error && <Feedback tone="error">{error}</Feedback>}

            <FormCard onSubmit={submit}>
              {view === "register" && (
                <Field label="Full name">
                  <Input autoComplete="name" placeholder="Your name" value={fullName} onChange={(e) => setFullName(e.target.value)} />
                </Field>
              )}
              {view === "reset" ? (
                <Field label="Reset token" hint="Paste the one-time token from your password-reset email.">
                  <Input type="text" autoComplete="one-time-code" placeholder="Reset token" value={resetToken} onChange={(e) => setResetToken(e.target.value)} />
                </Field>
              ) : (
                <Field label="Email">
                  <Input type="text" inputMode="email" autoComplete="email" placeholder="you@example.com" value={email} onChange={(e) => setEmail(e.target.value)} />
                </Field>
              )}
              {view !== "forgot" && (
                <Field label={view === "reset" ? "New password" : "Password"} hint={view === "register" || view === "reset" ? "At least 10 characters with upper, lower and a number." : undefined}>
                  <Input
                    type="password"
                    autoComplete={view === "register" || view === "reset" ? "new-password" : "current-password"}
                    placeholder="••••••••••"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </Field>
              )}
              {view === "register" && (
                <>
                  <Field label="Confirm password">
                    <Input type="password" autoComplete="new-password" placeholder="••••••••••" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
                  </Field>
                  <label className="flex items-start gap-3 text-sm leading-relaxed text-text-secondary">
                    <Checkbox className="mt-1" checked={terms} onChange={(e) => setTerms(e.target.checked)} />
                    I understand TETHERLAB is an educational simulator: simulated
                    USDT and demo credits are fictional, have no cash value, and
                    are not redeemable for real USDT.
                  </label>
                </>
              )}
              {view === "reset" && (
                <Field label="Confirm new password">
                  <Input type="password" autoComplete="new-password" placeholder="••••••••••" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
                </Field>
              )}
              <Button variant="primary" size="auth" className="w-full" loading={busy} type="submit">
                {view === "login" ? "Sign in" : view === "register" ? "Create account" : view === "forgot" ? "Send reset instructions" : "Set new password"}
              </Button>
            </FormCard>

            {(view === "login" || view === "register") && CLIENT_TYPE !== "tauri" && (
              <div className="space-y-3">
                <div className="flex items-center gap-3 text-xs font-semibold uppercase tracking-wider text-text-secondary" aria-hidden>
                  <span className="h-px flex-1 bg-border" /> or <span className="h-px flex-1 bg-border" />
                </div>
                <GoogleButton
                  config={config}
                  configError={configError}
                  text={view === "register" ? "signup_with" : "signin_with"}
                  busy={busy}
                  onCredential={(credential) => void googleCredential(credential)}
                  onError={setError}
                />
                {view === "register" && (
                  <p className="text-center text-xs leading-relaxed text-text-secondary">
                    Continuing with Google creates an account for the educational
                    simulator: simulated USDT and demo credits are fictional, have
                    no cash value, and are not redeemable for real USDT.
                  </p>
                )}
              </div>
            )}

            <div className="flex items-center justify-between text-sm text-text-secondary">
              {view === "login" ? (
                <>
                  <button type="button" className="font-semibold hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent" onClick={() => setView("forgot")}>Forgot password?</button>
                  <button type="button" className="font-semibold text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent" onClick={() => setView("register")}>Create account</button>
                </>
              ) : (
                <>
                  <button type="button" className="font-semibold text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent" onClick={() => setView("login")}>Back to sign in</button>
                  {view === "forgot" && (
                    <button type="button" className="font-semibold hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent" onClick={() => setView("reset")}>Have a reset token?</button>
                  )}
                </>
              )}
            </div>

            {import.meta.env.DEV && !firebaseMode && view === "login" && (
              <Card className="p-4">
                <p className="text-sm font-semibold text-text-primary">Local development accounts</p>
                <p className="mt-2 font-mono text-xs leading-relaxed text-text-secondary">
                  demo@tetherlab.local / TetherLab-Demo-1<br />
                  admin@tetherlab.local / TetherLab-Dev-Admin-1
                </p>
                <p className="mt-2 text-xs text-text-secondary">Seeded demonstration data only. Change these before any shared use.</p>
              </Card>
            )}
          </div>
        </AuthShell>
      </Container>
    </div>
  );
}
