import { useState, type FormEvent } from "react";
import { Check, Lock } from "lucide-react";
import { Badge, Button, Card, Field, Input, PasswordInput, useToast } from "../components/ui";
import {
  AuthShell, Checkbox, Container, Feedback, FormCard, TopHeader,
} from "@tetherlab/design-system";
import { isValidEmail, passwordIssues } from "@tetherlab/shared";
import { errorMessage, useApp } from "../lib/core";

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
  const { login, register, forgotPassword, resetPassword, config, configError, sessionNotice, sessionNoticeTone } = useApp();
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
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [notice, setNotice] = useState<string | null>(null);

  const firebaseMode = config?.auth_mode === "firebase";

  // Switching auth views clears any stale error/notice from the last view.
  function switchView(next: View) {
    setError(null);
    setFieldErrors({});
    setNotice(null);
    setView(next);
  }

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    // Password-manager autofill may set DOM values without React onChange;
    // read the actual form fields so saved-password login submits them.
    const form = new FormData(e.currentTarget);
    const emailValue = String(form.get("email") ?? email);
    const passwordValue = String(form.get("password") ?? password);
    const confirmValue = String(form.get("confirm-password") ?? confirm);
    const fullNameValue = String(form.get("name") ?? fullName);
    setEmail(emailValue); setPassword(passwordValue); setConfirm(confirmValue); setFullName(fullNameValue);
    setError(null);
    setFieldErrors({});
    setNotice(null);
    if (view !== "reset" && !isValidEmail(emailValue)) {
      setFieldErrors({ email: "Enter a valid email address." });
      return;
    }
    if (view === "reset") {
      if (!resetToken.trim()) return setFieldErrors({ token: "Enter the reset token from your email." });
      const issues = passwordIssues(passwordValue);
      if (issues.length) return setFieldErrors({ password: `Password needs ${issues.join(", ")}.` });
      if (passwordValue !== confirmValue) return setFieldErrors({ confirm: "Passwords do not match." });
    }
    if (view === "register") {
      if (fullNameValue.trim().length < 2) return setFieldErrors({ name: "Enter your full name." });
      const issues = passwordIssues(passwordValue);
      if (issues.length) return setFieldErrors({ password: `Password needs ${issues.join(", ")}.` });
      if (passwordValue !== confirmValue) return setFieldErrors({ confirm: "Passwords do not match." });
      if (!terms) return setError("Accept the terms to create an account.");
    }
    setBusy(true);
    try {
      if (view === "login") {
        await login(emailValue.trim(), passwordValue);
        toast("success", "Signed in", "Welcome back to TETHERLAB.");
      } else if (view === "register") {
        await register(fullNameValue.trim(), emailValue.trim(), passwordValue);
        toast(
          "success",
          "Account created",
          firebaseMode
            ? "Check your inbox to verify your email."
            : "Your account starts empty — request credits from the Wallet page.",
        );
      } else if (view === "forgot") {
        const message = await forgotPassword(emailValue.trim());
        setNotice(message);
      } else {
        const message = await resetPassword(resetToken.trim(), passwordValue);
        setResetToken("");
        setPassword("");
        setConfirm("");
        switchView("login");
        setNotice(message);
      }
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="authx min-h-full bg-background text-text-primary">
      <TopHeader
        brand={
          <div className="flex items-center gap-3">
            <span className="flex h-10 w-10 items-center justify-center rounded-md bg-accent font-mono text-lg font-semibold text-white">₮</span>
            <span>
              <span className="block font-display text-lg font-bold text-text-primary">TETHERLAB</span>
              <span className="block font-mono text-xs font-semibold uppercase tracking-wider text-accent">F USDT</span>
            </span>
          </div>
        }
        actions={<Badge tone={firebaseMode ? "accent" : "warning"}>{firebaseMode ? "Firebase Auth" : "Local dev auth"}</Badge>}
      />
      <Container className="flex min-h-[calc(100vh-4rem)] items-center py-10 lg:py-14">
        <div className="mx-auto grid w-full max-w-6xl items-stretch gap-6 lg:grid-cols-[1.15fr_1fr]">
        <section aria-label="About TETHERLAB" className="authx-brand order-2 lg:order-1 rounded-3xl p-8 text-slate-900 sm:p-10">
          <div className="flex items-center gap-3">
            <span className="authx-logo flex h-12 w-12 items-center justify-center rounded-xl bg-accent font-display text-2xl font-bold text-white" aria-hidden>₮</span>
            <span>
              <span className="block font-display text-lg font-bold tracking-wide">TETHERLAB</span>
              <span className="block font-mono text-[11px] font-semibold uppercase tracking-widest text-teal-700">F USDT</span>
            </span>
          </div>
          <h1 className="authx-rise mt-10 font-display text-3xl font-bold leading-tight sm:text-4xl" style={{ "--d": "90ms" } as React.CSSProperties}>
            Learn how USDT transfers work — without risking a cent.
          </h1>
          <p className="authx-rise mt-4 max-w-lg text-sm leading-relaxed text-slate-700" style={{ "--d": "170ms" } as React.CSSProperties}>
            Run TRC20, ERC20 and BEP20 transfers locally with fictional
            values, then explore verified testnet configuration. USDT
            is never real, never redeemable, and never touches a blockchain.
          </p>
          <ul className="mt-8 space-y-4 text-sm">
            {[
              "Local mode with fictional credits",
              "Testnet mode: read-only network configuration, clearly separated",
              "No seed phrases, no private keys, no counterfeit tokens — ever",
            ].map((feature, i) => (
              <li key={feature} className="authx-rise flex items-start gap-3" style={{ "--d": `${250 + i * 90}ms` } as React.CSSProperties}>
                <span className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border border-teal-600/40 bg-white/70">
                  <Check className="h-3.5 w-3.5 text-teal-700" aria-hidden />
                </span>
                <span className="text-slate-800">{feature}</span>
              </li>
            ))}
          </ul>
          <p className="authx-rise mt-10 border-t border-teal-900/10 pt-5 text-xs leading-relaxed text-slate-600" style={{ "--d": "540ms" } as React.CSSProperties}>
            TETHERLAB is an F product. It is not affiliated with Tether
            and does not issue, sell or redeem USDT. Credits are fictional and have no cash value.
          </p>
        </section>

        <section className="authx-card order-1 lg:order-2 rounded-3xl border border-border bg-surface p-8 sm:p-10" aria-label="Account access">
        <AuthShell
          title={view === "login" ? "Welcome back" : view === "register" ? "Create your account" : view === "forgot" ? "Reset your password" : "Set a new password"}
          description={view === "login" ? "Sign in to access your fictional wallet and local history." : view === "register" ? "Start learning with a free account. No payment, no real assets." : view === "forgot" ? "Enter your email and we will send reset instructions." : "Choose a strong new password for your account."}
        >
          <div key={view} className="authx-view mt-6 space-y-4">
            {configError && (
              <Feedback tone="error">
                {configError}
                {configError.startsWith("Configuration error")
                  ? " Fix the deployment configuration and reload."
                  : <> Start the local API (<code className="font-mono">npm run dev:api</code>) and reload.</>}
              </Feedback>
            )}
            {sessionNotice && !error && <Feedback tone={sessionNoticeTone}>{sessionNotice}</Feedback>}
            {notice && <Feedback tone="success">{notice}</Feedback>}
            {error && <div key={error} className="authx-shake"><Feedback tone="error">{error}</Feedback></div>}

            <FormCard method="post" onSubmit={submit}>
              {view === "register" && (
                <Field label="Full name" error={fieldErrors.name}>
                  <Input id="auth-name" name="name" autoComplete="name" className="min-h-12 text-base" aria-invalid={!!fieldErrors.name} placeholder="Your name" value={fullName} onChange={(e) => setFullName(e.target.value)} />
                </Field>
              )}
              {view === "reset" ? (
                <Field label="Reset token" hint="Paste the one-time token from your password-reset email." error={fieldErrors.token}>
                  <Input type="text" autoComplete="one-time-code" className="min-h-12 text-base" aria-invalid={!!fieldErrors.token} placeholder="Reset token" value={resetToken} onChange={(e) => setResetToken(e.target.value)} />
                </Field>
              ) : (
                <Field label="Email address" error={fieldErrors.email}>
                  <Input id="auth-email" name="email" type="email" inputMode="email" autoComplete={view === "login" ? "username" : "email"} className="min-h-12 text-base" aria-invalid={!!fieldErrors.email} placeholder="you@example.com" value={email} onChange={(e) => setEmail(e.target.value)} />
                </Field>
              )}
              {view !== "forgot" && (
                <Field label={view === "reset" ? "New password" : "Password"} hint={view === "register" || view === "reset" ? "At least 10 characters with upper, lower and a number." : undefined} error={fieldErrors.password}>
                  <PasswordInput
                    id="auth-password"
                    name="password"
                    aria-invalid={!!fieldErrors.password}
                    autoComplete={view === "register" || view === "reset" ? "new-password" : "current-password"}
                    placeholder="Enter your password"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </Field>
              )}
              {view === "register" && (
                <>
                  <Field label="Confirm password" error={fieldErrors.confirm}>
                    <PasswordInput id="auth-confirm-password" name="confirm-password" autoComplete="new-password" aria-invalid={!!fieldErrors.confirm} placeholder="Re-enter your password" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
                  </Field>
                  <label className="flex items-start gap-3 text-sm leading-relaxed text-text-secondary">
                    <Checkbox className="mt-1" checked={terms} onChange={(e) => setTerms(e.target.checked)} />
                    I understand TETHERLAB is F:
                    USDT and credits are fictional, have no cash value, and
                    are not redeemable for real USDT.
                  </label>
                </>
              )}
              {view === "reset" && (
                <Field label="Confirm new password" error={fieldErrors.confirm}>
                  <PasswordInput id="auth-confirm-password" name="confirm-password" autoComplete="new-password" aria-invalid={!!fieldErrors.confirm} placeholder="Re-enter your password" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
                </Field>
              )}
              <Button variant="primary" size="auth" className="w-full" loading={busy} type="submit">
                {view === "login" ? "Sign in" : view === "register" ? "Create account" : view === "forgot" ? "Send reset instructions" : "Set new password"}
              </Button>
            </FormCard>

            {view === "login" && (
              <div className="flex justify-end">
                <button type="button" className="-mt-2 min-h-11 text-sm font-semibold text-text-secondary hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent" onClick={() => switchView("forgot")}>Forgot password?</button>
              </div>
            )}
            <div className="flex items-center justify-center gap-2 text-sm text-text-secondary">
              {view === "login" ? (
                <>
                  <span>New to TETHERLAB?</span>
                  <button type="button" className="min-h-11 font-semibold text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent" onClick={() => switchView("register")}>Create account</button>
                </>
              ) : (
                <>
                  <button type="button" className="font-semibold text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent" onClick={() => switchView("login")}>Back to sign in</button>
                  {view === "forgot" && (
                    <button type="button" className="font-semibold hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent" onClick={() => switchView("reset")}>Have a reset token?</button>
                  )}
                </>
              )}
            </div>

            <p className="flex items-center justify-center gap-2 border-t border-border pt-4 text-xs text-text-secondary">
              <Lock className="h-3.5 w-3.5 text-accent" aria-hidden />
              Your session stays signed in securely on this device.
            </p>
          </div>
        </AuthShell>
        </section>
        </div>
      </Container>
    </div>
  );
}
