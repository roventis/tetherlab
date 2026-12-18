import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  Bell, BookOpen, CreditCard, FlaskConical, History, LayoutDashboard,
  LifeBuoy, LogOut, Network, ReceiptText, Search, Settings, Wallet,
} from "lucide-react";
import { AccountLayout, Container, Footer, IconButton, TopHeader } from "@tetherlab/design-system";
import { Badge, Button, Input, Modal } from "./ui";
import { useApp } from "../lib/core";
import {
  AdapterDesktopNavigation, AdapterMobileNavigation, AdapterSidebarNavigation,
  TETHERLAB_SECTIONS, type DesktopRouteId, type RouteLocation,
} from "../design-adapter";

export interface RouteDef { id: DesktopRouteId; label: string; icon: ReactNode; shortcut?: string; }
const ICONS: Record<DesktopRouteId, ReactNode> = {
  overview: <LayoutDashboard className="h-5 w-5" />, simulator: <FlaskConical className="h-5 w-5" />,
  networks: <Network className="h-5 w-5" />, wallet: <Wallet className="h-5 w-5" />,
  payments: <CreditCard className="h-5 w-5" />, transactions: <History className="h-5 w-5" />,
  deposits: <ReceiptText className="h-5 w-5" />, notifications: <Bell className="h-5 w-5" />,
  docs: <BookOpen className="h-5 w-5" />, settings: <Settings className="h-5 w-5" />,
  support: <LifeBuoy className="h-5 w-5" />,
};
const SHORTCUTS: Partial<Record<DesktopRouteId, string>> = {
  overview: "Ctrl+1", simulator: "Ctrl+2", transactions: "Ctrl+3", settings: "Ctrl+,",
};
export const ROUTES: RouteDef[] = TETHERLAB_SECTIONS.map((section) => ({
  id: section.id,
  label: section.id === "support" ? "Help and Support" : section.label,
  icon: ICONS[section.id],
  shortcut: SHORTCUTS[section.id],
}));

export function ModeBadge({ mode }: { mode: "local_simulation" | "testnet" }) {
  return mode === "local_simulation"
    ? <Badge tone="violet">LOCAL SIMULATION · fictional</Badge>
    : <Badge tone="warning">TESTNET · read-only</Badge>;
}
export function StatusBadge({ status }: { status: string }) {
  const tone = ["completed", "verified_paid", "approved", "active"].includes(status) ? "accent"
    : ["pending", "awaiting_payment", "confirming"].includes(status) ? "warning"
    : ["rejected", "failed", "suspended", "expired"].includes(status) ? "danger" : "neutral";
  return <Badge tone={tone}>{status.replaceAll("_", " ")}</Badge>;
}
export function NetworkBadge({ network }: { network: string }) {
  return <Badge tone={network === "trc20" ? "accent" : network === "erc20" ? "violet" : "warning"}>{network.toUpperCase()}</Badge>;
}

export function Shell({ route, navigate, unread, children }: {
  route: RouteLocation;
  navigate: (route: DesktopRouteId) => void;
  unread: number;
  children: ReactNode;
}) {
  const { user, config, connected, logout } = useApp();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey)) return;
      const key = event.key.toLowerCase();
      if (key === "k") { event.preventDefault(); setPaletteOpen(true); }
      else if (key === "1") navigate("overview");
      else if (key === "2") navigate("simulator");
      else if (key === "3") navigate("transactions");
      else if (key === ",") navigate("settings");
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [navigate]);
  const paletteResults = useMemo(
    () => ROUTES.filter((item) => item.label.toLowerCase().includes(paletteQuery.trim().toLowerCase())),
    [paletteQuery],
  );
  const active = ROUTES.find((item) => item.id === route.id) ?? ROUTES[0]!;
  const banner = config?.settings.announcement_banner;
  const maintenance = config?.settings.maintenance_mode;
  const appName = config?.settings.app_name ?? "TETHERLAB";
  const accountFooter = (
    <div className="space-y-3 px-3 py-2">
      {user && (
        <div>
          <p className="truncate text-sm font-semibold text-text-primary">{user.full_name}</p>
          <p className="truncate text-xs text-text-secondary">{user.email}</p>
          <div className="mt-2 flex flex-wrap gap-2">
            <StatusBadge status={user.status} />
            <Badge tone={user.subscription_tier === "pro" ? "accent" : "neutral"}>{user.subscription_tier === "pro" ? "Pro" : "Free"}</Badge>
            {unread > 0 && <Badge tone="warning">{unread} unread</Badge>}
          </div>
        </div>
      )}
      <Button variant="ghost" className="w-full justify-start" onClick={() => void logout()}>
        <LogOut className="h-5 w-5" /> Sign out
      </Button>
    </div>
  );

  return (
    <div className="flex min-h-full flex-col bg-background text-text-primary">
      <TopHeader
        brand={(
          <button type="button" onClick={() => navigate("overview")} className="flex shrink-0 items-center gap-3 text-left focus-visible:outline-2 focus-visible:outline-accent" aria-label={`${appName} overview`}>
            <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-md bg-accent font-mono text-lg font-semibold text-white">₮</span>
            <span className="hidden whitespace-nowrap sm:block">
              <span className="block font-display text-lg font-bold text-text-primary">{appName}</span>
              <span className="block font-mono text-xs font-semibold uppercase tracking-wider text-accent">Educational simulator</span>
            </span>
          </button>
        )}
        navigation={<AdapterDesktopNavigation route={route} navigate={navigate} ids={["overview", "simulator", "networks", "wallet", "payments"]} />}
        actions={(
          <>
            <span className="hidden shrink-0 xl:inline-flex"><ModeBadge mode="local_simulation" /></span>
            <span className="hidden shrink-0 items-center gap-2 text-sm text-text-secondary md:flex" title={connected ? "Connected to the TETHERLAB API" : "API unreachable"}>
              <span className={`h-2 w-2 rounded-full ${connected ? "bg-success" : "bg-error"}`} />
              <span className="hidden xl:inline">{connected ? "Connected" : "Offline"}</span>
            </span>
            <IconButton variant="plain" onClick={() => setPaletteOpen(true)} aria-label="Search pages" title="Search pages (Ctrl+K)"><Search className="h-5 w-5" /></IconButton>
            <span className="relative">
              <IconButton variant="plain" onClick={() => navigate("notifications")} aria-label="Notifications" title="Notifications"><Bell className="h-5 w-5" /></IconButton>
              {unread > 0 && <span className="absolute right-1.5 top-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 font-mono text-[10px] font-semibold text-white">{unread}</span>}
            </span>
            {user && (
              <span className="hidden h-10 w-10 shrink-0 items-center justify-center rounded-full bg-surface-elevated font-mono text-xs font-semibold text-accent xl:flex" title={`${user.full_name} (${user.email})`} aria-label={user.full_name}>
                {user.full_name.split(" ").map((part) => part[0]).slice(0, 2).join("").toUpperCase()}
              </span>
            )}
          </>
        )}
        mobileNavigation={<AdapterMobileNavigation route={route} navigate={navigate} footer={accountFooter} />}
      />

      {(banner || maintenance) && (
        <Container className="space-y-3 pt-4">
          {banner && <p role="status" className="rounded-lg border border-border bg-surface px-4 py-3 text-sm text-warning">{banner}</p>}
          {maintenance && <p role="alert" className="rounded-lg border border-border bg-surface px-4 py-3 text-sm text-error">Maintenance mode: {config?.settings.maintenance_message}</p>}
        </Container>
      )}

      <main key={route.id ?? "not-found"} className="flex-1">
        <AccountLayout navigation={(
          <div className="space-y-4">
            <div className="hidden lg:block">
              <p className="font-mono text-xs font-semibold uppercase tracking-wider text-accent">TetherLab / {active.label}</p>
              <p className="mt-2 text-sm text-text-secondary">Fictional local simulation and read-only testnet education.</p>
            </div>
            <div className="hidden lg:block"><AdapterSidebarNavigation route={route} navigate={navigate} variant="account" ariaLabel="TetherLab sections" /></div>
            <div className="hidden rounded-lg border border-border bg-surface lg:block">{accountFooter}</div>
          </div>
        )}>
          <div className="min-w-0">{children}</div>
        </AccountLayout>
      </main>

      <Footer
        brand={<p className="font-display text-lg font-bold text-text-primary">{appName}</p>}
        description="Educational USDT simulator. Simulated USDT and demo credits are fictional, nonredeemable, and never touch a blockchain."
        columns={[
          { title: "Simulator", links: [{ label: "Overview", href: "#/overview" }, { label: "USDT Simulator", href: "#/simulator" }, { label: "Networks", href: "#/networks" }] },
          { title: "Account", links: [{ label: "Demo Wallet", href: "#/wallet" }, { label: "Transactions", href: "#/transactions" }, { label: "Settings", href: "#/settings" }] },
          { title: "Help", links: [{ label: "Documentation", href: "#/docs" }, { label: "Help & Support", href: "#/support" }] },
        ]}
        bottomLeft="Not affiliated with Tether. No real USDT is issued, sold, custodied, or redeemed."
        bottomRight={config?.settings.version ? `Version ${config.settings.version}` : "Local development"}
        onNavigate={(item) => navigate(item.href.replace("#/", "") as DesktopRouteId)}
      />

      {paletteOpen && (
        <Modal title="Go to page" onClose={() => setPaletteOpen(false)}>
          <Input
            autoFocus aria-label="Filter pages" placeholder="Type a page name…" value={paletteQuery}
            onChange={(event) => setPaletteQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && paletteResults[0]) {
                navigate(paletteResults[0].id); setPaletteOpen(false); setPaletteQuery("");
              }
            }}
          />
          <div className="mt-4 space-y-1">
            {paletteResults.map((item) => (
              <button
                key={item.id} type="button"
                className="flex min-h-11 w-full items-center gap-3 rounded-md px-3 text-left text-sm font-semibold text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent"
                onClick={() => { navigate(item.id); setPaletteOpen(false); setPaletteQuery(""); }}
              >
                <span className="text-accent">{item.icon}</span>
                <span className="flex-1">{item.label}</span>
                {item.id === "notifications" && unread > 0 && <Badge tone="warning">{unread}</Badge>}
                {item.shortcut && <kbd className="rounded-md border border-border bg-surface px-2 py-1 font-mono text-xs text-text-secondary">{item.shortcut}</kbd>}
              </button>
            ))}
            {paletteResults.length === 0 && <p className="px-3 py-4 text-center text-sm text-text-secondary">No matching page.</p>}
          </div>
        </Modal>
      )}
    </div>
  );
}
