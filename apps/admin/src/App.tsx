import { useCallback, useEffect, useState, type FormEvent } from "react";
import { LogOut, ShieldAlert } from "lucide-react";
import {
  AdminLayout, AuthShell, Eyebrow, Feedback, Footer, FormCard,
  LoadingState, MobileNavigation, NotFoundState, SidebarNavigation, TopHeader,
  type NavigationItem,
} from "@tetherlab/design-system";
import { Badge, Button, Card, Field, Input, useToast } from "./components/ui";
import { googleErrorMessage } from "@tetherlab/shared";
import { errorMessage, useAdmin } from "./lib/core";
import { GoogleButton } from "./components/GoogleButton";
import {
  AdminAudit, AdminContent, AdminCredits, AdminDashboard, AdminPayments,
  AdminProducts, AdminSystem, AdminUsers,
} from "./pages/Admin";

const ROUTES = [
  { id: "dashboard", label: "Dashboard" },
  { id: "products", label: "Products" },
  { id: "users", label: "Users" },
  { id: "credits", label: "Demo Credits" },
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
  const { login, loginWithGoogle, config, configError, sessionNotice, connected } = useAdmin();
  const toast = useToast();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await login(email.trim(), password);
      toast("success", "Signed in to TETHERLAB Admin");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function googleCredential(credential: string) {
    setBusy(true);
    setError(null);
    try {
      await loginWithGoogle(credential);
      toast("success", "Signed in to TETHERLAB Admin");
    } catch (err) {
      setError(googleErrorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="min-h-screen bg-background text-text-primary">
      <TopHeader
        brand={<Brand />}
        actions={(
          <Badge tone={connected ? "accent" : "danger"}>
            {connected ? "Connected to API" : "API offline"}
          </Badge>
        )}
      />
      <main>
        <AuthShell
          title="Administrator sign in"
          description="Remote control for the educational USDT simulator. Administrator role is verified by the Rust API on every request."
          footer={(
            <p className="mt-4 text-center text-sm leading-relaxed text-text-secondary">
              Hiding this page is not the security boundary. Simulated USDT and demo credits are fictional and nonredeemable.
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
              <div className="rounded-md border border-border bg-surface px-4 py-3">
                <Feedback>{error}</Feedback>
              </div>
            ) : null}
            <Field label="Admin email">
              <Input
                type="email"
                inputMode="email"
                autoComplete="email"
                required
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="you@example.com"
              />
            </Field>
            <Field label="Password">
              <Input
                type="password"
                autoComplete="current-password"
                required
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="••••••••••"
              />
            </Field>
            <Button variant="primary" className="w-full" loading={busy} type="submit">
              Sign in
            </Button>
          </FormCard>
          <div className="mt-4 space-y-3">
            <div className="flex items-center gap-3 text-xs font-semibold uppercase tracking-wider text-text-secondary" aria-hidden>
              <span className="h-px flex-1 bg-border" /> or <span className="h-px flex-1 bg-border" />
            </div>
            <GoogleButton
              config={config}
              configError={configError}
              text="signin_with"
              busy={busy}
              onCredential={(credential) => void googleCredential(credential)}
              onError={setError}
            />
            <p className="text-center text-xs leading-relaxed text-text-secondary">
              Google sign-in proves identity only; it does not grant an
              administrator role. The API enforces RBAC on every request.
            </p>
          </div>
        </AuthShell>
      </main>
      <Footer
        brand={<Brand />}
        description="Educational local-simulation and testnet software administration. No simulated asset is real or redeemable."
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
        <Badge tone="violet">{user.role}</Badge>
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
            <Button variant="ghost" className="hidden sm:inline-flex" onClick={() => void logout()}>
              <LogOut className="h-4 w-4" /> Sign out
            </Button>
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
          eyebrow="TETHERLAB Admin"
          identity={active ? `${active.label} · Server-enforced RBAC and audit logging` : "Unknown route · Server-enforced RBAC and audit logging"}
          badge={<Badge tone={connected ? "accent" : "danger"}>{connected ? "Connected to API" : "API offline"}</Badge>}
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
            {!isAdmin ? (
              <Card className="p-8 text-center">
                <ShieldAlert className="mx-auto h-8 w-8 text-warning" />
                <h2 className="mt-3 font-display text-2xl font-bold text-text-primary">Administrator role required</h2>
                <p className="mx-auto mt-2 max-w-md text-sm leading-relaxed text-text-secondary">
                  You are signed in as {user.email} with role “{user.role}”. The
                  API rejects every admin operation for this account. Sign in
                  with an administrator account to continue.
                </p>
                <Button className="mt-6" onClick={() => void logout()}>Sign out</Button>
              </Card>
            ) : !active ? (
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
        description="Educational local-simulation and testnet software administration. Simulated USDT and demo credits are fictional and nonredeemable."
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
