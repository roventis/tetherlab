import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Check, Lock, LogOut, ShieldAlert } from "lucide-react";
import {
  AdminLayout, AuthShell, Eyebrow, Feedback, Footer, FormCard,
  LoadingState, MobileNavigation, NotFoundState, SidebarNavigation, TopHeader,
  type NavigationItem,
} from "@tetherlab/design-system";
import { Badge, Button, Card, Field, Input, PasswordInput, useToast } from "./components/ui";
import { errorMessage, useAdmin } from "./lib/core";
import {
  AdminAudit, AdminContent, AdminCredits, AdminDashboard, AdminPayments,
  AdminProducts, AdminSystem, AdminUsers,
} from "./pages/Admin";

const ROUTES = [
  { id: "dashboard", label: "Dashboard" },
  { id: "products", label: "Products" },
  { id: "users", label: "Users" },
  { id: "credits", label: "Credits" },
  { id: "payments", label: "Payments" },
  { id: "content", label: "Content" },
  { id: "system", label: "System" },
  { id: "audit", label: "Audit Log" },
] as const;


function routeFromHash(): string {
  return window.location.hash.replace(/^#\/?/, "").split("?")[0] || "dashboard";
}

function Brand() {
  return (
    <a href="#/dashboard" className="flex items-center gap-3" aria-label="TETHERLAB Admin dashboard">
      <span className="flex h-10 w-10 items-center justify-center rounded-md bg-accent font-mono text-lg font-bold text-white" aria-hidden>
        ₮
      </span>
      <span>
        <span className="block font-display text-base font-bold tracking-wide text-text-primary">TETHERLAB</span>
        <span className="block font-mono text-xs font-semibold uppercase tracking-wider text-text-secondary">Administration</span>
      </span>
    </a>
  );
}

function LoginPage() {
  const { login, config, configError, sessionNotice, connected } = useAdmin();
  const toast = useToast();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) {
      setFieldErrors({ email: "Enter a valid email address." });
      return;
    }
    if (!password) {
      setFieldErrors({ password: "Enter your password." });
      return;
    }
    setFieldErrors({});
    setBusy(true);
    try {
      await login(email.trim(), password);
      toast("success", "Signed in to TETHERLAB Admin");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="authx min-h-screen bg-background text-text-primary">
      <TopHeader
        brand={<Brand />}
        actions={(
          <Badge tone={connected ? "accent" : "danger"}>
            {connected ? "Connected to API" : "API offline"}
          </Badge>
        )}
      />
      <main className="mx-auto flex min-h-[calc(100vh-4rem)] w-full max-w-6xl items-center px-4 py-10 sm:px-6 lg:px-8">
        <div className="grid w-full items-stretch gap-6 lg:grid-cols-[1.15fr_1fr]">
        <section aria-label="About TETHERLAB Admin" className="order-2 lg:order-1 rounded-2xl authx-brand p-8 text-slate-900 shadow-xl sm:p-10">
          <div className="flex items-center gap-3">
            <span className="authx-logo flex h-12 w-12 items-center justify-center rounded-xl bg-accent font-display text-2xl font-bold text-white" aria-hidden>₮</span>
            <span>
              <span className="block font-display text-lg font-bold tracking-wide">TETHERLAB</span>
              <span className="block font-mono text-[11px] font-semibold uppercase tracking-widest text-teal-700">Administration</span>
            </span>
          </div>
          <h1 className="authx-rise mt-10 font-display text-3xl font-bold leading-tight sm:text-4xl">Run the platform. Every action verified server-side.</h1>
          <p className="mt-4 max-w-lg text-sm leading-relaxed text-slate-700">
            Catalogue, credits, users, payments and system settings — administrator
            role is verified by the API on every request.
          </p>
          <ul className="mt-8 space-y-4 text-sm">
            {[
              "Role-based access, checked on the server",
              "Full audit log for every admin action",
              "USDT and credits are fictional and nonredeemable",
            ].map((feature, i) => (
              <li key={feature} className="authx-rise flex items-start gap-3" style={{ "--d": `${250 + i * 90}ms` } as React.CSSProperties}>
                <span className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border border-teal-600/40 bg-white/70">
                  <Check className="h-3.5 w-3.5 text-teal-700" aria-hidden />
                </span>
                <span className="text-slate-800">{feature}</span>
              </li>
            ))}
          </ul>
          <p className="mt-10 border-t border-teal-900/10 pt-5 text-xs leading-relaxed text-slate-600">
            Hiding this page is not the security boundary. Sign in only with an
            account that holds an administrator role.
          </p>
        </section>
        <section className="order-1 lg:order-2 authx-card rounded-3xl border border-border bg-surface p-8 sm:p-10" aria-label="Administrator access">
        <AuthShell
          title="Welcome back"
          description="Sign in with your administrator account to continue."
          footer={(
            <p className="mt-5 flex items-center justify-center gap-2 border-t border-border pt-4 text-xs text-text-secondary">
              <Lock className="h-3.5 w-3.5 text-accent" aria-hidden />
              Administrator access only. User accounts are created and used in the TETHERLAB software.
            </p>
          )}
        >
          <div className="mt-6 flex items-center justify-between gap-3">
            <Eyebrow>Secure administration</Eyebrow>
            <Badge tone={config?.auth_mode === "firebase" ? "accent" : "warning"}>
              {config?.auth_mode === "firebase" ? "Firebase Auth" : "Local dev auth"}
            </Badge>
          </div>
          <FormCard className="mt-3" onSubmit={submit}>
            {configError ? (
              <div className="rounded-md border border-border bg-surface px-4 py-3">
                <Feedback>{configError}</Feedback>
              </div>
            ) : null}
            {sessionNotice && !error ? (
              <div className="rounded-md border border-border bg-surface px-4 py-3">
                <Feedback>{sessionNotice}</Feedback>
              </div>
            ) : null}
            {error ? (
              <div key={error} className="authx-shake rounded-md border border-border bg-surface px-4 py-3">
                <Feedback>{error}</Feedback>
              </div>
            ) : null}
            <Field label="Admin email" error={fieldErrors.email}>
              <Input
                type="email"
                inputMode="email"
                autoComplete="email"
                required
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                className="min-h-12 text-base"
                aria-invalid={!!fieldErrors.email}
                placeholder="you@example.com"
              />
            </Field>
            <Field label="Password" error={fieldErrors.password}>
              <PasswordInput
                autoComplete="current-password"
                required
                aria-invalid={!!fieldErrors.password}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="Enter your password"
              />
            </Field>
            <Button variant="primary" size="auth" className="min-h-12 w-full" loading={busy} type="submit">
              Sign in
            </Button>
          </FormCard>
        </AuthShell>
        </section>
        </div>
      </main>
      <Footer
        brand={<Brand />}
        description="Educational local testnet software administration. No asset is real or redeemable."
        bottomLeft="TETHERLAB Admin"
        bottomRight="LOCAL / TESTNET ONLY"
      />
    </div>
  );
}

export function App() {
  const { user, booting, connected, logout } = useAdmin();
  const [route, setRoute] = useState(routeFromHash);
  const navigate = useCallback((next: string) => {
    window.location.hash = `/${next}`;
    setRoute(next);
  }, []);

  useEffect(() => {
    const onHash = () => setRoute(routeFromHash());
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  if (booting) {
    return (
      <div className="min-h-screen bg-background text-text-primary">
        <TopHeader brand={<Brand />} />
        <main aria-label="Loading TETHERLAB Admin">
          <LoadingState label="Loading TETHERLAB Admin" />
        </main>
      </div>
    );
  }

  if (!user) return <LoginPage />;

  const isAdmin = user.role === "admin" || user.role === "super_admin";

  if (!isAdmin) {
    return (
      <div className="flex min-h-screen flex-col bg-background text-text-primary">
        <TopHeader brand={<Brand />} />
        <main className="flex flex-1 items-start justify-center px-4 py-12">
          <Card className="w-full max-w-lg p-8 text-center">
            <ShieldAlert className="mx-auto h-8 w-8 text-warning" />
            <h2 className="mt-3 font-display text-2xl font-bold text-text-primary">Administrator role required</h2>
            <p className="mx-auto mt-2 max-w-md text-sm leading-relaxed text-text-secondary">
              You are signed in as {user.email} with role “{user.role}”. The
              API rejects every admin operation for this account. Sign in
              with an administrator account to continue.
            </p>
            <Button className="mt-6" onClick={() => void logout()}>
              <LogOut className="h-4 w-4" /> Sign out
            </Button>
          </Card>
        </main>
        <Footer
          brand={<Brand />}
          description="Educational local testnet software administration. USDT and credits are fictional and nonredeemable."
          bottomLeft="TETHERLAB Admin"
          bottomRight="SERVER-ENFORCED RBAC"
        />
      </div>
    );
  }
  const active = ROUTES.find((r) => r.id === route);
  const navigationItems: NavigationItem[] = ROUTES.map((item) => ({
    label: item.label,
    href: `#/${item.id}`,
    active: route === item.id,
  }));
  const onNavigate = (item: NavigationItem) => navigate(item.href.replace(/^#\//, ""));

  const identityCard = (
    <Card className="mb-4 p-4">
      <Eyebrow>Administrator</Eyebrow>
      <p className="mt-2 truncate text-sm font-semibold text-text-primary">{user.full_name}</p>
      <p className="truncate text-sm text-text-secondary">{user.email}</p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <Badge tone="violet">{user.role.replaceAll("_", " ")}</Badge>
        <Badge tone={connected ? "accent" : "danger"}>{connected ? "API connected" : "API offline"}</Badge>
      </div>
      <Button variant="outline" className="mt-4 w-full justify-center" onClick={() => void logout()}>
        <LogOut className="h-4 w-4" /> Sign out
      </Button>
    </Card>
  );

  return (
    <div className="flex min-h-screen flex-col bg-background text-text-primary">
      <TopHeader
        brand={<Brand />}
        actions={(
          <>
            <span className="hidden items-center gap-2 text-sm text-text-secondary md:flex">
              <span className={`h-2 w-2 rounded-full ${connected ? "bg-success" : "bg-error"}`} aria-hidden />
              {connected ? "Connected to API" : "API offline"}
            </span>
            <span className="hidden max-w-48 truncate text-sm font-semibold text-text-primary xl:block">{user.email}</span>
          </>
        )}
        mobileNavigation={(
          <MobileNavigation
            items={navigationItems}
            ariaLabel="Admin navigation"
            onNavigate={onNavigate}
            footer={(
              <div className="space-y-3 px-3 py-2">
                <div>
                  <p className="truncate text-sm font-semibold text-text-primary">{user.full_name}</p>
                  <p className="truncate text-sm text-text-secondary">{user.email} · {user.role}</p>
                </div>
                <Button variant="outline" className="w-full justify-center" onClick={() => void logout()}>
                  <LogOut className="h-4 w-4" /> Sign out
                </Button>
              </div>
            )}
          />
        )}
      />

      <main key={route} className="flex-1">
        <AdminLayout
          navigation={(
            <div className="hidden lg:block">
              {identityCard}
              <SidebarNavigation
                items={navigationItems}
                variant="admin"
                eyebrow="Administration"
                ariaLabel="Admin"
                onNavigate={onNavigate}
              />
            </div>
          )}
        >
          <div className="min-w-0">
            {!active ? (
              <NotFoundState
                message="The requested administration page could not be located."
                action={<Button variant="primary" onClick={() => navigate("dashboard")}>Return to dashboard</Button>}
              />
            ) : (
              <>
                {route === "dashboard" && <AdminDashboard navigate={navigate} />}
                {route === "products" && <AdminProducts />}
                {route === "users" && <AdminUsers />}
                {route === "credits" && <AdminCredits />}
                {route === "payments" && <AdminPayments />}
                {route === "content" && <AdminContent />}
                {route === "system" && <AdminSystem />}
                {route === "audit" && <AdminAudit />}
              </>
            )}
          </div>
        </AdminLayout>
      </main>

      <Footer
        brand={<Brand />}
        description="Educational local testnet software administration. USDT and credits are fictional and nonredeemable."
        columns={[
          {
            title: "Administration",
            links: ROUTES.slice(0, 4).map((item) => ({ label: item.label, href: `#/${item.id}` })),
          },
          {
            title: "Control",
            links: ROUTES.slice(4).map((item) => ({ label: item.label, href: `#/${item.id}` })),
          },
        ]}
        bottomLeft="TETHERLAB Admin"
        bottomRight="SERVER-ENFORCED RBAC"
        onNavigate={onNavigate}
      />
    </div>
  );
}
