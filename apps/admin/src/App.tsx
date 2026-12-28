import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Bell, Check, Lock, LogOut, Search, ShieldAlert } from "lucide-react";
import {
  AdminLayout, AuthShell, Eyebrow, Feedback, Footer, FormCard,
  LoadingState, MobileNavigation, NotFoundState, SidebarNavigation, TopHeader,
  type NavigationItem,
} from "@tetherlab/design-system";
import { Badge, Button, Card, Field, Input, Modal, PasswordInput, useToast } from "./components/ui";
import { errorMessage, useAdmin } from "./lib/core";
import {
  AdminAudit, AdminContent, AdminCredits, AdminDashboard, AdminPayments,
  AdminProducts, AdminSystem, AdminUsers,
} from "./pages/Admin";
import { AdminSubscriptions } from "./pages/Subscriptions";
import { AdminMessages } from "./pages/Messages";
import { extraApi } from "./lib/extraApi";

const ROUTES = [
  { id: "dashboard", label: "Dashboard" },
  { id: "products", label: "Products" },
  { id: "users", label: "Users" },
  { id: "credits", label: "Credits" },
  { id: "payments", label: "Payments" },
  { id: "content", label: "Content" },
  { id: "system", label: "System" },
  { id: "audit", label: "Audit Log" },
  { id: "subscriptions", label: "Subscriptions" },
  { id: "messages", label: "Messages" },
] as const;


function routeFromHash(): string {
  return window.location.hash.replace(/^#\/?/, "").split("?")[0] || "dashboard";
}

function Brand() {
  return (
    <a href="#/dashboard" className="flex items-center gap-3" aria-label="TETHERLAB Admin dashboard">
      <img src={`${import.meta.env.BASE_URL}tetherlab-icon.svg`} alt="" aria-hidden className="h-10 w-10 rounded-full" />
      <span>
        <span className="block font-display text-base font-bold tracking-wide text-text-primary">TETHERLAB</span>
        <span className="block font-mono text-xs font-semibold uppercase tracking-wider text-text-secondary">Administration</span>
      </span>
    </a>
  );
}

function LoginPage() {
  const { login, loginWithGoogle, googleBusy, config, configError, sessionNotice, connected } = useAdmin();
  const toast = useToast();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    setError(null);
    // Browser password-manager autofill can set the DOM values without
    // firing React onChange, leaving controlled state empty/stale.
    // Always submit what is actually in the form fields.
    const form = new FormData(e.currentTarget);
    const emailValue = String(form.get("email") ?? email);
    const passwordValue = String(form.get("password") ?? password);
    setEmail(emailValue);
    setPassword(passwordValue);
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(emailValue.trim())) {
      setFieldErrors({ email: "Enter a valid email address." });
      return;
    }
    if (!passwordValue) {
      setFieldErrors({ password: "Enter your password." });
      return;
    }
    setFieldErrors({});
    setBusy(true);
    try {
      await login(emailValue.trim(), passwordValue);
      toast("success", "Signed in to TETHERLAB Admin");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="authx admin-scroll h-dvh bg-background text-text-primary">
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
        <section aria-label="About TETHERLAB Admin" className="order-2 lg:order-1 rounded-2xl authx-brand p-8 text-text-primary shadow-xl shadow-black/50 sm:p-10">
          <div className="flex items-center gap-3">
            <img src={`${import.meta.env.BASE_URL}tetherlab-icon.svg`} alt="" aria-hidden className="authx-logo h-12 w-12 rounded-full" />
            <span>
              <span className="block font-display text-lg font-bold tracking-wide">TETHERLAB</span>
              <span className="block font-mono text-[11px] font-semibold uppercase tracking-widest text-accent">Administration</span>
            </span>
          </div>
          <h1 className="authx-rise mt-10 font-display text-3xl font-bold leading-tight sm:text-4xl">Run the platform. Every action verified server-side.</h1>
          <p className="mt-4 max-w-lg text-sm leading-relaxed text-text-secondary">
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
                <span className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border border-accent/40 bg-accent/15">
                  <Check className="h-3.5 w-3.5 text-accent" aria-hidden />
                </span>
                <span className="text-secondary">{feature}</span>
              </li>
            ))}
          </ul>
          <p className="mt-10 border-t border-border pt-5 text-xs leading-relaxed text-text-secondary">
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
          <div className="mt-4">
            <Button
              variant="primary"
              size="auth"
              className="min-h-12 w-full"
              loading={googleBusy}
              disabled={busy}
              type="button"
              onClick={() => void loginWithGoogle()}
            >
              <svg viewBox="0 0 24 24" className="h-5 w-5 shrink-0" aria-hidden>
                <path fill="#4285F4" d="M23.5 12.3c0-.9-.1-1.5-.3-2.2H12v4.3h6.5c-.1 1.1-.8 2.7-2.4 3.8l3.7 2.9c2.3-2.1 3.7-5.1 3.7-8.8z"/>
                <path fill="#34A853" d="M12 24c3.2 0 5.9-1.1 7.9-2.9l-3.7-2.9c-1 .7-2.4 1.2-4.2 1.2-3.2 0-5.9-2.1-6.8-5L1.3 17.2C3.3 21.2 7.3 24 12 24z"/>
                <path fill="#FBBC05" d="M5.2 14.4c-.2-.7-.4-1.5-.4-2.4s.1-1.7.4-2.4L1.3 6.8C.5 8.4 0 10.1 0 12s.5 3.6 1.3 5.2l3.9-2.8z"/>
                <path fill="#EA4335" d="M12 4.7c1.8 0 3 .8 3.7 1.4l3.3-3.2C17.9 1.1 15.2 0 12 0 7.3 0 3.3 2.8 1.3 6.8l3.9 2.8c.9-2.8 3.6-4.9 6.8-4.9z"/>
              </svg>
              {googleBusy ? "Signing in with Google…" : "Continue with Google"}
            </Button>
            <p className="mt-2 text-center text-xs text-text-secondary">
              Only roventistechnologies@gmail.com can sign in to admin with Google.
            </p>
            <div className="my-5 flex items-center gap-3" aria-hidden>
              <span className="h-px flex-1 bg-border" />
              <span className="text-xs font-medium uppercase tracking-wider text-text-secondary">or sign in with email</span>
              <span className="h-px flex-1 bg-border" />
            </div>
          </div>
          <FormCard className="mt-3" method="post" onSubmit={submit}>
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
                id="admin-email"
                name="email"
                type="email"
                inputMode="email"
                autoComplete="username"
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
                id="admin-password"
                name="password"
                autoComplete="current-password"
                required
                aria-invalid={!!fieldErrors.password}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="Enter your password"
              />
            </Field>
            <Button variant="secondary" size="auth" className="min-h-12 w-full" loading={busy} disabled={googleBusy} type="submit">
              Sign in
            </Button>
          </FormCard>
        </AuthShell>
        </section>
        </div>
      </main>
      <Footer
        brand={<Brand />}
        description="F local testnet software administration. No asset is real or redeemable."
        bottomLeft="TETHERLAB Admin"
        bottomRight="LOCAL / TESTNET ONLY"
      />
    </div>
  );
}

export function App() {
  const { user, booting, connected, logout, api, refreshTick } = useAdmin();
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQ, setSearchQ] = useState("");
  const [searchHits, setSearchHits] = useState<Array<{ label: string; sub: string; route: string }>>([]);
  const [notifOpen, setNotifOpen] = useState(false);
  const [notifs, setNotifs] = useState<Array<{ label: string; sub: string; route: string }>>([]);
  const [helpOpen, setHelpOpen] = useState(false);
  const [unreadMessages, setUnreadMessages] = useState(0);
  const [route, setRoute] = useState(routeFromHash);
  const navigate = useCallback((next: string) => {
    window.location.hash = `/${next}`;
    setRoute(next.split("?")[0] ?? next);
  }, []);

  useEffect(() => {
    const onHash = () => setRoute(routeFromHash());
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setSearchOpen(true); }
      else if (e.altKey && /^[0-9]$/.test(e.key)) { const r = ROUTES[e.key === "0" ? 9 : Number(e.key) - 1]; if (r) navigate(r.id); }
      else if (e.key === "?" && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLTextAreaElement)) setHelpOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [navigate]);
  useEffect(() => {
    if (!searchOpen) return;
    const q = searchQ.trim().toLowerCase();
    const routes = ROUTES.filter((r) => !q || r.label.toLowerCase().includes(q))
      .map((r) => ({ label: r.label, sub: "Page", route: r.id }));
    if (!q) { setSearchHits(routes); return; }
    let live = true;
    const t = window.setTimeout(() => {
      void Promise.allSettled([
        api.adminUsers({ search: q, page_size: 5 }),
        api.adminCreditRequests({ page_size: 20 }),
        api.adminAuditLogs({ search: q, page_size: 5 }),
      ]).then(([u, c, a]) => {
        if (!live) return;
        const hits: Array<{ label: string; sub: string; route: string }> = [...routes];
        if (u.status === "fulfilled") for (const x of u.value.items)
          hits.push({ label: x.full_name, sub: `${x.email} · ${x.last_login_ip ?? x.geo_country ?? "user"}`, route: "users" });
        if (c.status === "fulfilled") for (const x of c.value.items.filter((r) =>
          `${r.user_email ?? ""} ${r.tx_hash ?? ""} ${r.status}`.toLowerCase().includes(q)).slice(0, 5))
          hits.push({ label: `Credit request ${x.amount}`, sub: `${x.status} · ${x.user_email ?? ""}`, route: "credits" });
        if (a.status === "fulfilled") for (const x of a.value.items)
          hits.push({ label: x.action, sub: x.detail, route: "audit" });
        setSearchHits(hits.slice(0, 12));
      });
    }, 250);
    return () => { live = false; window.clearTimeout(t); };
  }, [searchOpen, searchQ, api]);
  useEffect(() => {
    if (!notifOpen) return;
    void Promise.allSettled([
      api.adminCreditRequests({ status: "pending", page_size: 10 }),
      api.adminAuditLogs({ page_size: 8 }),
      api.adminAnnouncements(),
    ]).then(([c, a, ann]) => {
      const out: Array<{ label: string; sub: string; route: string }> = [];
      if (c.status === "fulfilled") for (const x of c.value.items)
        out.push({ label: `Pending credit request: ${x.amount} credits`, sub: x.user_email ?? x.user_id, route: "credits" });
      if (ann.status === "fulfilled") for (const x of ann.value.items.slice(0, 3))
        out.push({ label: x.title, sub: "Announcement", route: "content" });
      if (a.status === "fulfilled") for (const x of a.value.items)
        out.push({ label: x.action, sub: x.detail, route: "audit" });
      setNotifs(out);
    });
  }, [notifOpen, api, refreshTick]);

  useEffect(() => {
    if (!user || (user.role !== "admin" && user.role !== "super_admin")) return;
    let live = true;
    const load = () => extraApi.threads(api)
      .then((t) => { if (live) setUnreadMessages(t.reduce((n, x) => n + (x.unread ?? 0), 0)); })
      .catch(() => { if (live) setUnreadMessages(0); });
    void load();
    const timer = window.setInterval(load, 30_000);
    return () => { live = false; window.clearInterval(timer); };
  }, [api, user, refreshTick, route]);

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
          description="F local testnet software administration. USDT and credits are fictional and nonredeemable."
          bottomLeft="TETHERLAB Admin"
          bottomRight="SERVER-ENFORCED RBAC"
        />
      </div>
    );
  }
  const active = ROUTES.find((r) => r.id === route);
  const navigationItems: NavigationItem[] = ROUTES.map((item) => ({
    label: item.id === "messages" && unreadMessages > 0 ? (
      <span className="flex items-center gap-2">{item.label}
        <span aria-label={`${unreadMessages} unread messages`}
          className="flex h-5 min-w-5 items-center justify-center rounded-full bg-accent px-1 font-mono text-[11px] font-bold text-white">
          {unreadMessages}
        </span>
      </span>
    ) : item.label,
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
    <div className="flex h-dvh flex-col overflow-hidden bg-background text-text-primary">
      <TopHeader
        brand={<Brand />}
        actions={(
          <>
            <Button variant="outline" className="px-2.5 py-1.5 text-xs" onClick={() => setSearchOpen(true)} aria-label="Global search (Ctrl+K)"><Search size={14} /> Search <span className="font-mono text-[10px]">Ctrl+K</span></Button>
            <Button variant="outline" className="px-2.5 py-1.5 text-xs" onClick={() => setNotifOpen(true)} aria-label="Notifications center"><Bell size={14} /></Button>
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

      <main key={route} className="admin-main flex-1">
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
          <div className="h-full min-w-0">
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
                {route === "subscriptions" && <AdminSubscriptions />}
                {route === "messages" && <AdminMessages navigate={navigate} />}
              </>
            )}
          </div>
        </AdminLayout>
      </main>

      {searchOpen && (
        <Modal title="Global search" subtitle="Pages, users (name/email/IP/country), credit requests, audit" onClose={() => setSearchOpen(false)} wide>
          <Input type="search" autoFocus aria-label="Global search" placeholder="Type to search…" value={searchQ} onChange={(e) => setSearchQ(e.target.value)} />
          <ul className="admin-scroll mt-3 max-h-[50vh] space-y-1">
            {searchHits.map((h, i) => (
              <li key={`${h.route}-${i}`}>
                <button type="button" className="w-full rounded-md px-3 py-2 text-left hover:bg-surface-elevated"
                  onClick={() => { setSearchOpen(false); navigate(h.route); }}>
                  <span className="block text-sm font-medium">{h.label}</span>
                  <span className="block truncate text-xs text-text-secondary">{h.sub}</span>
                </button>
              </li>
            ))}
            {searchHits.length === 0 && <li className="px-3 py-4 text-sm text-text-secondary">No matches.</li>}
          </ul>
        </Modal>
      )}
      {notifOpen && (
        <Modal title="Notifications" subtitle="Pending credit requests, announcements, recent audit" onClose={() => setNotifOpen(false)} wide>
          <ul className="admin-scroll max-h-[55vh] space-y-1">
            {notifs.map((n, i) => (
              <li key={i}>
                <button type="button" className="w-full rounded-md px-3 py-2 text-left hover:bg-surface-elevated"
                  onClick={() => { setNotifOpen(false); navigate(n.route); }}>
                  <span className="block text-sm font-medium">{n.label}</span>
                  <span className="block truncate text-xs text-text-secondary">{n.sub}</span>
                </button>
              </li>
            ))}
            {notifs.length === 0 && <li className="px-3 py-4 text-sm text-text-secondary">Nothing pending.</li>}
          </ul>
        </Modal>
      )}
      {helpOpen && (
        <Modal title="Keyboard shortcuts" onClose={() => setHelpOpen(false)}>
          <ul className="space-y-2 text-sm text-text-secondary">
            <li><span className="font-mono text-text-primary">Ctrl+K</span> — global search</li>
            <li><span className="font-mono text-text-primary">Alt+1…9,0</span> — Dashboard, Products, Users, Credits, Payments, Content, System, Audit, Subscriptions, Messages</li>
            <li><span className="font-mono text-text-primary">?</span> — this help</li>
            <li><span className="font-mono text-text-primary">Esc</span> — close dialog/drawer</li>
          </ul>
        </Modal>
      )}
    </div>
  );
}
