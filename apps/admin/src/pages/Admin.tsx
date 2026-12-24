import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown, ArrowUp, Coins, Copy, CreditCard, Download, ExternalLink, Eye, Megaphone,
  Package, Plus, Search, Settings2, ShieldCheck, Trash2, Users,
} from "lucide-react";
import {
  Badge, Button, Card, CardHeader, ConfirmDialog, DataTable, Drawer,
  EmptyState, ErrorState, Field, Input, Modal, Pagination, Select, Skeleton,
  Stat, Textarea, Toggle, useToast,
} from "../components/ui";
import {
  auditTargetLabel, formatDate, formatDemoCredits, formatNumber,
  formatSimulatedUsdt, verificationLabel,
  newIdempotencyKey, type Announcement, type CreditRequest, type Product, type User,
} from "@tetherlab/shared";
import { errorMessage, useAdmin, useAsync } from "../lib/core";
import { extraApi, type NetworkHoldingRow, type OrderReviewAction, type TransferRow } from "../lib/extraApi";

export function StatusBadge({ status }: { status: string }) {
  const tone =
    ["active", "approved", "verified_paid", "completed"].includes(status)
      ? "accent"
      : ["pending", "awaiting_payment", "confirming"].includes(status)
        ? "warning"
        : ["suspended", "rejected", "refunded", "expired", "failed", "cancelled", "canceled"].includes(status)
          ? "danger"
          : "neutral";
  const label = status.replaceAll("_", " ");
  return <Badge tone={tone as never}>{label.charAt(0).toUpperCase() + label.slice(1)}</Badge>;
}

function NetworkBadge({ network }: { network: string }) {
  const tone = network === "trc20" ? "accent" : network === "erc20" ? "violet" : "warning";
  return <Badge tone={tone as never}>{network.toUpperCase()}</Badge>;
}

/* ---- shared advanced-admin helpers ---- */
export async function fetchAll<T>(fn: (page: number) => Promise<{ items: T[]; total: number }>): Promise<T[]> {
  const out: T[] = [];
  for (let page = 1; page <= 50; page++) {
    const r = await fn(page);
    out.push(...r.items);
    if (out.length >= r.total || r.items.length === 0) break;
  }
  return out;
}
export function downloadCsv(name: string, rows: Array<Record<string, unknown>>) {
  const keys = rows.length ? Object.keys(rows[0]!) : ["empty"];
  const esc = (v: unknown) => `"${String(v ?? "").replaceAll('"', '""')}"`;
  const csv = [keys.join(","), ...rows.map((r) => keys.map((k) => esc(r[k])).join(","))].join("\n");
  const url = URL.createObjectURL(new Blob([csv], { type: "text/csv" }));
  const a = document.createElement("a");
  a.href = url; a.download = name; a.click();
  URL.revokeObjectURL(url);
}
export const dash = (v: unknown) => (v === null || v === undefined || v === "" ? "—" : String(v));
export function geoLabel(u: User): string {
  const parts = [u.geo_city, u.geo_region, u.geo_country].filter(Boolean);
  return parts.length ? `${parts.join(", ")} (approx.)` : "—";
}
export function deviceLabel(u: User): string {
  const d = u.last_device;
  if (!d) return "—";
  return [d.device_name, d.os && `${d.os}${d.os_version ? ` ${d.os_version}` : ""}`, d.app_version && `app ${d.app_version}`]
    .filter(Boolean).join(" · ") || "—";
}
function BarChart({ title, rows }: { title: string; rows: Array<[string, number]> }) {
  const max = Math.max(1, ...rows.map((r) => r[1]));
  return (
    <div>
      <h4 className="mb-2 text-sm font-semibold">{title}</h4>
      <div className="space-y-1.5">
        {rows.map(([label, value]) => (
          <div key={label} className="flex items-center gap-2 text-xs">
            <span className="w-28 shrink-0 truncate text-text-secondary">{label}</span>
            <span className="h-3 flex-1 overflow-hidden rounded border border-border bg-background">
              <span className="block h-full rounded bg-[linear-gradient(90deg,#0f766e,var(--accent)_55%,#2dd4bf)]" style={{ width: `${Math.round((value / max) * 100)}%` }} />
            </span>
            <span className="w-10 text-right font-mono">{value}</span>
          </div>
        ))}
        {rows.length === 0 && <p className="text-xs text-text-secondary">No data yet.</p>}
      </div>
    </div>
  );
}

export function PageTitle({ title, sub, action }: { title: string; sub: string; action?: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      <div>
        <h2 className="font-display text-2xl font-bold text-text-primary">{title}</h2>
        <p className="mt-2 text-sm leading-relaxed text-text-secondary">{sub}</p>
      </div>
      {action && <div className="ml-auto flex gap-2">{action}</div>}
    </div>
  );
}

/**
 * Super-admin-only actions (settings/network/plan changes, credit
 * adjustments, role changes, refunds) are enforced by the API with 403;
 * the UI only disables them for plain admins and surfaces server errors.
 */
function SuperAdminNote() {
  return (
    <p className="rounded-md border border-border bg-surface px-4 py-3 text-sm text-text-secondary">
      Some actions on this page require the super_admin role and are disabled
      for your account. The API enforces this server-side.
    </p>
  );
}

/* ---------------- Dashboard ---------------- */

export function AdminDashboard({ navigate }: { navigate: (r: string) => void }) {
  const { api, refreshTick } = useAdmin();
  const { data, error, loading, reload } = useAsync(() => api.adminStats(), [refreshTick]);
  const audit = useAsync(() => api.adminAuditLogs({ page_size: 8 }), [refreshTick]);
  const allUsers = useAsync(() => fetchAll((page) => api.adminUsers({ page, page_size: 100 })), [refreshTick]);
  const allCredits = useAsync(() => fetchAll((page) => api.adminCreditRequests({ page, page_size: 100 })), [refreshTick]);
  const approved = (allCredits.data ?? []).filter((r) => r.status === "approved");
  const creditsIssued = approved.reduce((n, r) => n + r.amount, 0);
  const revenueUsdt = approved.reduce((n, r) => n + (r.usdt_amount ?? 0), 0);
  const byDay = (dates: string[]) => {
    const out: Array<[string, number]> = [];
    for (let i = 6; i >= 0; i--) {
      const d = new Date(Date.now() - i * 86400000);
      const key = d.toISOString().slice(0, 10);
      out.push([key.slice(5), dates.filter((x) => x.slice(0, 10) === key).length]);
    }
    return out;
  };

  if (loading && !data) {
    return (
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        {[0, 1, 2, 3, 4, 5, 6, 7].map((i) => <Skeleton key={i} className="h-[104px]" />)}
      </div>
    );
  }
  if (error || !data) return <Card><ErrorState message={error ?? "No data"} onRetry={reload} /></Card>;

  return (
    <div className="admin-scroll h-full space-y-5 pr-1">
      <PageTitle
        title="Admin dashboard"
        sub="Live server state. Catalogue, settings and announcements changes reach desktop clients over SSE without a rebuild."
      />
      <div className="flex flex-wrap gap-2">
        <Badge tone={data.system_health === "ok" ? "accent" : "danger"}>
          System {data.system_health}
        </Badge>
        <Badge tone="neutral">Auth: {data.auth_mode}</Badge>
        <Badge tone="neutral">Store: {data.store_backend}</Badge>
        <Badge tone={data.payment_provider_is_test_double ? "warning" : "accent"}>
          Payments: {data.payment_provider}{data.payment_provider_is_test_double ? " (test double)" : ""}
        </Badge>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <Stat label="Registered users" value={formatNumber(data.total_users)} sub={`${data.active_users} active · ${data.suspended_users} suspended`} icon={<Users size={16} />} />
        <Stat label="Records" value={formatNumber(data.total_simulation_runs)} sub="Local Mode only" icon={<Package size={16} />} />
        <Stat label="Payment invoices" value={formatNumber(data.total_invoices)} sub={`${data.pending_payment_reviews} in confirming state`} icon={<CreditCard size={16} />} />
        <Stat label="Pending credit requests" value={formatNumber(data.pending_credit_requests)} sub="Fictional credits" icon={<Coins size={16} />} />
        <Stat label="Catalogue products" value={`${data.active_product_count}/${data.product_count}`} sub="Active / total packages" />
        <Stat label="Suspended users" value={formatNumber(data.suspended_users)} sub="Blocked at the API" />
        <Stat label="Active users" value={formatNumber(data.active_users)} sub="Can sign in" />
        <Stat label="System health" value={data.system_health === "ok" ? "OK" : "Maintenance"} sub="Maintenance blocks non-admin mutations" icon={<ShieldCheck size={16} />} />
        <Stat label="Credits issued (approved)" value={formatDemoCredits(creditsIssued)} sub="Fictional credits, approved requests" icon={<Coins size={16} />} />
        <Stat label="Revenue USDT (approved)" value={`${revenueUsdt.toLocaleString()} USDT`} sub="1 USDT = 1 credit, manually verified" icon={<CreditCard size={16} />} />
        <Stat label="Countries (approx.)" value={formatNumber(new Set((allUsers.data ?? []).map((u) => u.geo_country).filter(Boolean)).size)} sub="From IP geo, approximate" />
        <Stat label="Devices seen" value={formatNumber((allUsers.data ?? []).filter((u) => u.last_device).length)} sub="Users with device info" />
      </div>
      <div className="grid gap-5 xl:grid-cols-3">
        <Card className="p-5"><BarChart title="Users by status / plan" rows={[
          ["Active", data.active_users], ["Suspended", data.suspended_users],
          ["Pro", (allUsers.data ?? []).filter((u) => u.subscription_tier === "pro").length],
          ["Free", (allUsers.data ?? []).filter((u) => u.subscription_tier !== "pro").length],
        ]} /></Card>
        <Card className="p-5"><BarChart title="Credit requests by status" rows={["pending", "approved", "rejected"].map((st) =>
          [st, (allCredits.data ?? []).filter((r) => r.status === st).length] as [string, number])} /></Card>
        <Card className="p-5"><BarChart title="New users, last 7 days" rows={byDay((allUsers.data ?? []).map((u) => u.created_at))} /></Card>
      </div>

      <div className="grid gap-5 xl:grid-cols-3">
        <Card className="xl:col-span-2">
          <CardHeader title="Recent audit activity" subtitle="Every privileged operation is recorded" />
          <DataTable
            columns={[
              { key: "action", header: "Action", render: (e) => <span className="font-mono text-[12px]">{e.action}</span> },
              { key: "actor", header: "Actor", render: (e) => <span className="text-text-secondary">{e.actor_email ?? "system"}</span> },
              { key: "detail", header: "Detail", render: (e) => <span className="text-text-secondary">{e.detail}</span> },
              { key: "date", header: "Date", render: (e) => <span className="text-text-secondary">{formatDate(e.created_at)}</span> },
            ]}
            rows={audit.data?.items ?? []}
            rowKey={(e) => e.id}
            emptyTitle="No audit entries"
            emptyBody="Admin actions will be recorded here."
          />
        </Card>
        <Card>
          <CardHeader title="Quick actions" subtitle="Remote control surfaces" />
          <div className="space-y-2 px-5 py-4">
            <Button className="w-full justify-start" onClick={() => navigate("products")}><Package size={15} /> Manage catalogue</Button>
            <Button className="w-full justify-start" onClick={() => navigate("users")}><Users size={15} /> Manage users</Button>
            <Button className="w-full justify-start" onClick={() => navigate("credits")}><Coins size={15} /> Review credit requests</Button>
            <Button className="w-full justify-start" onClick={() => navigate("content")}><Megaphone size={15} /> Publish announcement</Button>
            <Button className="w-full justify-start" onClick={() => navigate("system")}><Settings2 size={15} /> System configuration</Button>
          </div>
        </Card>
      </div>
    </div>
  );
}

/* ---------------- Products ---------------- */

const ICON_OPTIONS = ["zap", "layers", "hexagon", "boxes", "diamond", "gem"];

export function AdminProducts() {
  const { api, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [search, setSearch] = useState("");
  const [editing, setEditing] = useState<Product | null>(null);
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<Product | null>(null);
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState({
    name: "", network: "trc20", amount: "1000", cost90: "60", cost180: "60",
    description: "", icon: "zap", active: true,
  });

  const { data, error, loading, reload } = useAsync(
    () => api.adminProducts({ search, page_size: 50 }),
    [search, refreshTick],
  );
  const items = data?.items ?? [];

  function openCreate() {
    setForm({ name: "", network: "trc20", amount: "1000", cost90: "60", cost180: "60", description: "", icon: "zap", active: true });
    setCreating(true);
  }
  function openEdit(p: Product) {
    setForm({
      name: p.name, network: p.network, amount: String(p.simulated_usdt_amount),
      cost90: String(p.price_90_credits ?? p.demo_credit_cost),
      cost180: String(p.price_180_credits ?? p.price_90_credits ?? p.demo_credit_cost),
      description: p.description,
      icon: p.icon, active: p.active,
    });
    setEditing(p);
  }

  async function save() {
    const price90 = Number.parseInt(form.cost90, 10);
    const price180 = Number.parseInt(form.cost180, 10);
    if (!(price90 > 0) || !(price180 > 0)) {
      toast("error", "Set both prices", "90-day and 180-day prices must both be above 0 credits.");
      return;
    }
    setBusy(true);
    try {
      const body = {
        name: form.name.trim(),
        network: form.network as Product["network"],
        simulated_usdt_amount: Number(form.amount),
        demo_credit_cost: Number.parseInt(form.cost90, 10),
        price_90_credits: Number.parseInt(form.cost90, 10),
        price_180_credits: Number.parseInt(form.cost180, 10),
        description: form.description.trim(),
        icon: form.icon,
        active: form.active,
      };
      if (editing) await api.adminUpdateProduct(editing.id, body);
      else await api.adminCreateProduct(body);
      toast("success", editing ? "Product updated" : "Product created",
        "Desktop clients receive the new catalogue over SSE — no rebuild needed.");
      setEditing(null);
      setCreating(false);
      refresh();
    } catch (e) {
      toast("error", "Save failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function move(product: Product, dir: -1 | 1) {
    const ids = items.map((p) => p.id);
    const index = ids.indexOf(product.id);
    const swap = index + dir;
    if (swap < 0 || swap >= ids.length) return;
    [ids[index], ids[swap]] = [ids[swap]!, ids[index]!];
    try {
      await api.adminReorderProducts(ids);
      refresh();
    } catch (e) {
      toast("error", "Reorder failed", errorMessage(e));
    }
  }

  async function toggleActive(product: Product) {
    try {
      await api.adminUpdateProduct(product.id, { active: !product.active });
      toast("success", product.active ? "Product disabled" : "Product enabled", product.name);
      refresh();
    } catch (e) {
      toast("error", "Update failed", errorMessage(e));
    }
  }

  return (
    <div className="admin-scroll h-full space-y-5 pr-1">
      <PageTitle
        title="Product catalogue"
        sub="Six packages, fully remote-configurable. Amounts are fictional USDT; costs are fictional credits."
        action={<Button variant="primary" onClick={openCreate}><Plus size={15} /> Add product</Button>}
      />
      <div className="relative max-w-md">
        <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
        <Input className="mt-0 pl-9" type="search" aria-label="Search products" placeholder="Search products…" value={search}
          onChange={(e) => setSearch(e.target.value)} />
      </div>
      <Card>
        {loading && !data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <DataTable
            columns={[
              { key: "order", header: "Order", render: (p) => (
                <span className="flex items-center gap-1">
                  <span className="font-mono w-6">{p.sort_order}</span>
                  <Button variant="ghost" className="px-1.5 py-1" title={`Move ${p.name} up`} aria-label={`Move ${p.name} up`} onClick={() => void move(p, -1)}><ArrowUp size={13} /></Button>
                  <Button variant="ghost" className="px-1.5 py-1" title={`Move ${p.name} down`} aria-label={`Move ${p.name} down`} onClick={() => void move(p, 1)}><ArrowDown size={13} /></Button>
                </span>
              ) },
              { key: "name", header: "Product", render: (p) => (
                <span>
                  <span className="font-medium">{p.name}</span>
                  <span className="block max-w-xs truncate text-xs text-text-secondary">{p.description}</span>
                </span>
              ) },
              { key: "network", header: "Network", render: (p) => <NetworkBadge network={p.network} /> },
              { key: "amount", header: "Amount", render: (p) => <span className="font-mono">{formatSimulatedUsdt(p.simulated_usdt_amount)}</span> },
              { key: "cost", header: "Price 90 / 180 days", render: (p) => <span className="font-mono">{formatNumber(p.price_90_credits ?? p.demo_credit_cost)} / {formatNumber(p.price_180_credits ?? p.price_90_credits ?? p.demo_credit_cost)} cr</span> },
              { key: "active", header: "Active", render: (p) => (
                <Toggle label={`Active in catalogue: ${p.name}`} checked={p.active} onChange={() => void toggleActive(p)} />
              ) },
              { key: "updated", header: "Updated", render: (p) => <span className="text-text-secondary">{formatDate(p.updated_at)}</span> },
              { key: "actions", header: "", render: (p) => (
                <span className="flex gap-1.5">
                  <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`Edit ${p.name}`} onClick={() => openEdit(p)}>Edit</Button>
                  <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Delete ${p.name}`} title={`Delete ${p.name}`} onClick={() => setDeleting(p)}>
                    <Trash2 size={13} />
                  </Button>
                </span>
              ) },
            ]}
            rows={items}
            rowKey={(p) => p.id}
            emptyTitle="No products"
            emptyBody="Add the first package."
          />
        )}
      </Card>

      {(creating || editing) && (
        <Modal
          title={editing ? "Edit product" : "Add product"}
          subtitle="Changes propagate to desktop clients immediately"
          onClose={() => { setCreating(false); setEditing(null); }}
          wide
        >
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="Product name">
              <Input type="text" aria-label="Product name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
            </Field>
            <Field label="Network">
              <Select aria-label="Product network" value={form.network} onChange={(e) => setForm({ ...form, network: e.target.value })}>
                <option value="trc20">TRC20 · TRON</option>
                <option value="erc20">ERC20 · Ethereum</option>
                <option value="bep20">BEP20 · BNB Chain</option>
              </Select>
            </Field>
            <Field label="USDT amount (fictional)">
              <Input type="number" min={1} aria-label="USDT amount (fictional)" value={form.amount}
                onChange={(e) => setForm({ ...form, amount: e.target.value })} />
            </Field>
            <Field label="Price 90 days (credits)">
              <Input type="number" min={1} required aria-label="Price 90 days (credits)" value={form.cost90}
                onChange={(e) => setForm({ ...form, cost90: e.target.value })} />
            </Field>
            <Field label="Price 180 days (credits)">
              <Input type="number" min={1} required aria-label="Price 180 days (credits)" value={form.cost180}
                onChange={(e) => setForm({ ...form, cost180: e.target.value })} />
            </Field>
            <Field label="Icon">
              <Select aria-label="Product icon" value={form.icon} onChange={(e) => setForm({ ...form, icon: e.target.value })}>
                {ICON_OPTIONS.map((icon) => <option key={icon} value={icon}>{icon}</option>)}
              </Select>
            </Field>
            <div className="flex items-end justify-between pb-1">
              <span className="text-[12px] font-medium text-text-secondary">Active in catalogue</span>
              <Toggle label="Active" checked={form.active}
                onChange={(v) => setForm({ ...form, active: v })} />
            </div>
            <div className="sm:col-span-2">
              <Field label="Description">
                <Textarea aria-label="Product description" value={form.description}
                  onChange={(e) => setForm({ ...form, description: e.target.value })} />
              </Field>
            </div>
          </div>
          <div className="mt-5 flex justify-end gap-2">
            <Button onClick={() => { setCreating(false); setEditing(null); }}>Cancel</Button>
            <Button variant="primary" loading={busy} onClick={() => void save()}>
              {editing ? "Save changes" : "Create product"}
            </Button>
          </div>
        </Modal>
      )}

      {deleting && (
        <ConfirmDialog
          title="Delete product?"
          body={`"${deleting.name}" will be removed from the catalogue for all desktop clients. Existing records keep their snapshot.`}
          confirmLabel="Delete product"
          danger
          loading={busy}
          onClose={() => setDeleting(null)}
          onConfirm={() => {
            setBusy(true);
            api.adminDeleteProduct(deleting.id)
              .then(() => {
                toast("success", "Product deleted", deleting.name);
                setDeleting(null);
                refresh();
              })
              .catch((e) => toast("error", "Delete failed", errorMessage(e)))
              .finally(() => setBusy(false));
          }}
        />
      )}
    </div>
  );
}

function ActivityList({ title, rows }: { title: string; rows: Array<{ id: string; main: string; sub: string }> }) {
  return (
    <div>
      <h4 className="mb-2 text-sm font-semibold">{title}</h4>
      {rows.length === 0 ? (
        <p className="text-[13px] text-text-secondary">No records.</p>
      ) : (
        <ul className="space-y-2">
          {rows.map((r) => (
            <li key={r.id} className="rounded-lg border border-border px-3 py-2 text-sm">
              <span className="block font-medium break-all">{r.main}</span>
              <span className="block text-xs text-text-secondary break-all">{r.sub}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/* ---------------- Users ---------------- */

export function AdminUsers() {
  const { api, user: me, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [search, setSearch] = useState("");
  const [status, setStatus] = useState("");
  const [role, setRole] = useState("");
  const [plan, setPlan] = useState("");
  const [country, setCountry] = useState("");
  const [sort, setSort] = useState("newest");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(25);
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [selected, setSelected] = useState<User | null>(null);
  const [tab, setTab] = useState("profile");
  const [adjustAmount, setAdjustAmount] = useState("500");
  const [adjustReason, setAdjustReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<User | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [notifyOpen, setNotifyOpen] = useState(false);
  const [notifyTitle, setNotifyTitle] = useState("");
  const [notifyBody, setNotifyBody] = useState("");
  const [bulkDeleteOpen, setBulkDeleteOpen] = useState(false);
  const [orderBusyId, setOrderBusyId] = useState<string | null>(null);

  const { data: all, error, loading, reload } = useAsync(
    () => fetchAll((p) => api.adminUsers({ page: p, page_size: 100 })),
    [refreshTick],
  );
  const userDetail = useAsync(
    () => (selected ? api.adminUserDetail(selected.id) : Promise.resolve(null)),
    [selected?.id, refreshTick],
  );
  const deepLinkedRef = useRef(false);
  useEffect(() => {
    if (deepLinkedRef.current || !all) return;
    const id = new URLSearchParams(window.location.hash.split("?")[1] ?? "").get("user");
    if (!id) { deepLinkedRef.current = true; return; }
    const found = all.find((u) => u.id === id);
    if (found) { deepLinkedRef.current = true; setSelected(found); setTab("profile"); }
  }, [all]);
  const countries = useMemo(
    () => [...new Set((all ?? []).map((u) => u.geo_country).filter(Boolean) as string[])].sort(),
    [all],
  );
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const rows = (all ?? []).filter((u) =>
      (!status || u.status === status) && (!role || u.role === role) &&
      (!plan || u.subscription_tier === plan) && (!country || u.geo_country === country) &&
      (!q || [u.full_name, u.email, u.role, u.registration_ip, u.last_login_ip, u.last_seen_ip,
        u.geo_country, u.geo_region, u.geo_city, u.last_device?.device_name, u.last_device?.os]
        .filter(Boolean).join(" ").toLowerCase().includes(q)));
    const by: Record<string, (a: User, b: User) => number> = {
      newest: (a, b) => b.created_at.localeCompare(a.created_at),
      oldest: (a, b) => a.created_at.localeCompare(b.created_at),
      name: (a, b) => a.full_name.localeCompare(b.full_name),
      email: (a, b) => a.email.localeCompare(b.email),
      last_seen: (a, b) => (b.last_seen_at ?? b.last_login_at ?? "").localeCompare(a.last_seen_at ?? a.last_login_at ?? ""),
    };
    return rows.sort(by[sort] ?? by.newest);
  }, [all, search, status, role, plan, country, sort]);
  const pageRows = filtered.slice((page - 1) * pageSize, page * pageSize);
  const checkedUsers = filtered.filter((u) => checked.has(u.id));
  const bulkDeletable = checkedUsers.filter((u) => u.role === "user" && u.id !== me?.id);

  async function update(user: User, body: { status?: string; role?: string }) {
    try {
      await api.adminUpdateUser(user.id, body);
      toast("success", "User updated", user.email);
      refresh();
    } catch (e) { toast("error", "Update failed", errorMessage(e)); }
  }
  async function deleteUser() {
    if (!deleteTarget || deleteTarget.role !== "user" || deleteTarget.id === me?.id) return;
    setDeleting(true);
    try {
      await api.adminDeleteUser(deleteTarget.id);
      toast("success", "User deleted", deleteTarget.email);
      if (selected?.id === deleteTarget.id) setSelected(null);
      setDeleteTarget(null);
      refresh(); reload();
    } catch (e) { toast("error", "Delete failed", errorMessage(e)); }
    finally { setDeleting(false); }
  }
  async function bulkDelete() {
    setBusy(true);
    let done = 0;
    try {
      for (const u of bulkDeletable) { await api.adminDeleteUser(u.id); done++; }
      toast("success", `${done} plain user(s) deleted`, "Admin accounts were never touched.");
      setChecked(new Set()); setBulkDeleteOpen(false);
      refresh(); reload();
    } catch (e) { toast("error", `Deleted ${done}, then failed`, errorMessage(e)); refresh(); reload(); }
    finally { setBusy(false); }
  }
  async function bulkNotify() {
    if (notifyTitle.trim().length < 3 || notifyBody.trim().length < 3) {
      toast("error", "Title and message required"); return;
    }
    setBusy(true);
    try {
      const r = await api.adminNotifyUsers([...checked], notifyTitle.trim(), notifyBody.trim());
      toast("success", `Notification sent to ${r.notified} user(s)`);
      setNotifyOpen(false); setNotifyTitle(""); setNotifyBody("");
    } catch (e) { toast("error", "Notify failed", errorMessage(e)); }
    finally { setBusy(false); }
  }
  function exportCsv(rows: User[]) {
    downloadCsv("tetherlab-users.csv", rows.map((u) => ({
      name: u.full_name, email: u.email, role: u.role, status: u.status,
      plan: u.subscription_tier, created_at: u.created_at, last_login_at: u.last_login_at ?? "",
      registration_ip: u.registration_ip ?? "", last_login_ip: u.last_login_ip ?? "",
      last_seen_ip: u.last_seen_ip ?? "", last_seen_at: u.last_seen_at ?? "",
      geo_country: u.geo_country ?? "", geo_region: u.geo_region ?? "", geo_city: u.geo_city ?? "",
      device_name: u.last_device?.device_name ?? "", os: u.last_device?.os ?? "",
      os_version: u.last_device?.os_version ?? "", app_version: u.last_device?.app_version ?? "",
      cpu: u.last_device?.cpu ?? "", arch: u.last_device?.arch ?? "",
      ram_mb: u.last_device?.ram_mb ?? "", screen: u.last_device?.screen ?? "",
      timezone: u.last_device?.timezone ?? "", language: u.last_device?.language ?? "",
    })));
  }
  async function adjust() {
    if (!selected) return;
    const amount = Number.parseInt(adjustAmount, 10);
    if (!Number.isFinite(amount) || amount === 0) {
      toast("error", "Invalid amount", "Use a non-zero signed amount, e.g. 500 or -200."); return;
    }
    setBusy(true);
    try {
      const res = await api.adminAdjustCredits(selected.id, amount, adjustReason.trim(), newIdempotencyKey());
      toast("success", "Credits adjusted", `New balance: ${formatDemoCredits(res.wallet.demo_credit_balance)} (fictional).`);
      setAdjustReason(""); refresh();
    } catch (e) { toast("error", "Adjustment failed", errorMessage(e)); }
    finally { setBusy(false); }
  }
  async function reviewOrder(orderId: string, action: OrderReviewAction) {
    setOrderBusyId(orderId);
    try {
      const res = await extraApi.reviewOrder(api, orderId, action);
      toast("success",
        action === "complete" ? "Order completed" : "Order rejected — credits refunded",
        `${res.run.reference} · ${res.run.status} (fictional, in-app only)`);
      userDetail.reload();
    } catch (e) { toast("error", "Order review failed", errorMessage(e)); userDetail.reload(); }
    finally { setOrderBusyId(null); }
  }
  const toggleCheck = (id: string) => setChecked((prev) => {
    const next = new Set(prev);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  const sel = userDetail.data?.user ?? selected;
  const d = userDetail.data;
  // v0.1.45 transfers/holdings ride along in user detail; the shared
  // AdminUserDetail type predates them (see extraApi TransferRow).
  const detailExtra = d as unknown as {
    transfers?: TransferRow[];
    network_holdings?: NetworkHoldingRow[];
    counts?: { transfers?: number };
  } | null;
  const transferRows = detailExtra?.transfers ?? [];
  const holdingRows = detailExtra?.network_holdings ?? [];
  const transferCount = detailExtra?.counts?.transfers;
  const tabs = ["profile", "credits", "ip", "device", "sessions", "activity", "orders", "payments", "requests", "notifications"] as const;
  // Pending orders first (server also orders them first within the
  // latest-20 cap); shared SimulationStatus predates "pending".
  const orders = [...(d?.recent.runs ?? [])].sort((a, b) =>
    Number((b.status as string) === "pending") - Number((a.status as string) === "pending"));
  const pendingOrders = orders.filter((r) => (r.status as string) === "pending");
  const otherOrders = orders.filter((r) => (r.status as string) !== "pending");
  const kv = (rows: Array<[string, unknown]>) => (
    <dl className="space-y-2 text-[13px]">
      {rows.map(([k, v]) => (
        <div key={k} className="flex justify-between gap-4 border-b border-border pb-2">
          <dt className="text-text-secondary">{k}</dt>
          <dd className="font-mono text-right text-[12px] break-all">{dash(v)}</dd>
        </div>
      ))}
    </dl>
  );

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="shrink-0">
        <PageTitle title="Users" sub="Page stays fixed — only the list below scrolls. Search name, email, IP, country/state/city or device. Geo is approximate (from IP). Passwords are hashed and never shown."
          action={<>
            <Button onClick={() => exportCsv(filtered)}><Download size={14} /> Export CSV ({filtered.length})</Button>
          </>} />
      </div>
      <div className="flex shrink-0 flex-wrap gap-2">
        <div className="relative min-w-56 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input className="mt-0 pl-9" type="search" aria-label="Search users" placeholder="Search name, email, IP, city, device…" value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        </div>
        <Select className="mt-0 w-36" aria-label="Filter by role" value={role} onChange={(e) => { setRole(e.target.value); setPage(1); }}>
          <option value="">All roles</option><option value="user">User</option>
          <option value="admin">Admin</option><option value="super_admin">Super admin</option>
        </Select>
        <Select className="mt-0 w-36" aria-label="Filter by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
          <option value="">All statuses</option><option value="active">Active</option><option value="suspended">Suspended</option>
        </Select>
        <Select className="mt-0 w-32" aria-label="Filter by plan" value={plan} onChange={(e) => { setPlan(e.target.value); setPage(1); }}>
          <option value="">All plans</option><option value="free">Free</option><option value="pro">Pro</option>
        </Select>
        <Select className="mt-0 w-40" aria-label="Filter by country" value={country} onChange={(e) => { setCountry(e.target.value); setPage(1); }}>
          <option value="">All countries</option>
          {countries.map((c) => <option key={c} value={c}>{c}</option>)}
        </Select>
        <Select className="mt-0 w-40" aria-label="Sort users" value={sort} onChange={(e) => setSort(e.target.value)}>
          <option value="newest">Newest first</option><option value="oldest">Oldest first</option>
          <option value="name">Name A–Z</option><option value="email">Email A–Z</option>
          <option value="last_seen">Last seen</option>
        </Select>
        <Select className="mt-0 w-28" aria-label="Rows per page" value={String(pageSize)}
          onChange={(e) => { setPageSize(Number(e.target.value)); setPage(1); }}>
          {[10, 25, 50, 100].map((n) => <option key={n} value={n}>{n} / page</option>)}
        </Select>
      </div>
      {checked.size > 0 && (
        <div className="flex shrink-0 flex-wrap items-center gap-2 rounded-md border border-border bg-surface px-3 py-2 text-sm">
          <span className="font-medium">{checked.size} selected</span>
          <Button className="px-2.5 py-1 text-xs" onClick={() => exportCsv(checkedUsers)}>Export selected</Button>
          <Button className="px-2.5 py-1 text-xs" onClick={() => setNotifyOpen(true)}>Notify selected</Button>
          <Button variant="danger" className="px-2.5 py-1 text-xs" disabled={bulkDeletable.length === 0}
            onClick={() => setBulkDeleteOpen(true)}>
            Delete plain users ({bulkDeletable.length})
          </Button>
          <Button variant="ghost" className="px-2.5 py-1 text-xs" onClick={() => setChecked(new Set())}>Clear</Button>
          <span className="text-xs text-text-secondary">Admin/super-admin accounts can never be deleted.</span>
        </div>
      )}
      <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {loading && !all ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "check", header: "", render: (u) => (
                  <input type="checkbox" className="h-4 w-4 accent-accent" aria-label={`Select ${u.email}`} checked={checked.has(u.id)}
                    onClick={(e) => e.stopPropagation()} onChange={() => toggleCheck(u.id)} />
                ) },
                { key: "user", header: "User", render: (u) => (
                  <span className="flex items-center gap-2.5">
                    {u.google?.avatar_url || u.avatar_url ? (
                      <img src={u.google?.avatar_url ?? u.avatar_url ?? undefined} alt="" referrerPolicy="no-referrer"
                        className="h-9 w-9 shrink-0 rounded-full object-cover" />
                    ) : (
                      <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-surface-elevated text-xs font-semibold">
                        {u.full_name.trim().charAt(0).toUpperCase() || "?"}
                      </span>
                    )}
                    <span>
                      <span className="flex items-center gap-1.5 font-medium">{u.full_name}
                        {u.google && <Badge tone="accent">Google</Badge>}
                      </span>
                      <span className="block text-xs text-text-secondary">{u.email}</span>
                    </span>
                  </span>
                ) },
                { key: "role", header: "Role", render: (u) => (
                  <Select className="mt-0 w-28 py-1 text-xs" value={u.role}
                    disabled={u.id === me?.id || me?.role !== "super_admin"}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) => void update(u, { role: e.target.value })}
                    aria-label={`Role for ${u.email}`}>
                    <option value="user">User</option><option value="admin">Admin</option>
                    <option value="super_admin">Super admin</option>
                  </Select>
                ) },
                { key: "plan", header: "Plan", render: (u) => <Badge tone={u.subscription_tier === "pro" ? "accent" : "neutral"}>{u.subscription_tier === "pro" ? "Pro" : "Free"}</Badge> },
                { key: "status", header: "Status", render: (u) => <StatusBadge status={u.status} /> },
                { key: "ip", header: "IP / Location", render: (u) => (
                  <span className="font-mono text-[11px]">{dash(u.last_login_ip ?? u.last_seen_ip)}
                    <span className="block font-sans text-xs text-text-secondary">{geoLabel(u)}</span></span>
                ) },
                { key: "device", header: "Device", render: (u) => <span className="block max-w-36 text-xs leading-snug">{deviceLabel(u)}</span> },
                { key: "created", header: "Created", render: (u) => <span className="text-text-secondary">{formatDate(u.created_at)}</span> },
                { key: "actions", header: "", render: (u) => (
                  <span className="flex gap-1.5" onClick={(e) => e.stopPropagation()}>
                    <Button variant="outline" className="px-2.5 py-1 text-xs" onClick={() => { setSelected(u); setTab("profile"); }}>Detail</Button>
                    {u.id !== me?.id && (u.status === "active" ? (
                      <Button variant="danger" className="px-2.5 py-1 text-xs" onClick={() => void update(u, { status: "suspended" })}>Suspend</Button>
                    ) : (
                      <Button variant="outline" className="px-2.5 py-1 text-xs" onClick={() => void update(u, { status: "active" })}>Reactivate</Button>
                    ))}
                    {u.role === "user" && u.id !== me?.id && (
                      <Button variant="danger" className="px-2.5 py-1 text-xs"
                        onClick={() => setDeleteTarget(u)}>
                        <Trash2 size={13} /> Delete
                      </Button>
                    )}
                  </span>
                ) },
              ]}
              rows={pageRows}
              rowKey={(u) => u.id}
              onRowClick={(u) => { setSelected(u); setTab("profile"); }}
              emptyTitle="No users match"
              emptyBody="Try a different search or filter."
            />
            <div className="shrink-0">
              <Pagination page={page} pageSize={pageSize} total={filtered.length} onPage={setPage} />
            </div>
          </>
        )}
      </Card>

      {notifyOpen && (
        <Modal title={`Notify ${checked.size} user(s)`} onClose={() => setNotifyOpen(false)}>
          <div className="space-y-3">
            <Field label="Title"><Input value={notifyTitle} onChange={(e) => setNotifyTitle(e.target.value)} aria-label="Notification title" /></Field>
            <Field label="Message"><Textarea value={notifyBody} onChange={(e) => setNotifyBody(e.target.value)} aria-label="Notification message" /></Field>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setNotifyOpen(false)}>Cancel</Button>
              <Button variant="primary" loading={busy} onClick={() => void bulkNotify()}>Send notification</Button>
            </div>
          </div>
        </Modal>
      )}
      {bulkDeleteOpen && (
        <Modal title={`Delete ${bulkDeletable.length} plain user(s)?`} onClose={() => setBulkDeleteOpen(false)}>
          <div className="space-y-4">
            <p className="text-sm text-text-secondary">Permanently deletes these plain user accounts and all their data. Admin accounts in the selection are skipped and can never be deleted.</p>
            <ul className="admin-scroll max-h-40 space-y-1 text-sm">
              {bulkDeletable.map((u) => <li key={u.id} className="text-xs"><span className="font-medium">{u.full_name}</span> <span className="font-mono text-text-secondary">{u.email}</span></li>)}
            </ul>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setBulkDeleteOpen(false)} disabled={busy}>Cancel</Button>
              <Button variant="danger" loading={busy} onClick={() => void bulkDelete()}><Trash2 size={14} /> Delete {bulkDeletable.length} user(s)</Button>
            </div>
          </div>
        </Modal>
      )}
      {deleteTarget && (
        <Modal title="Delete user permanently?" subtitle={`${deleteTarget.full_name} · ${deleteTarget.email}`}
          onClose={() => { if (!deleting) setDeleteTarget(null); }}>
          <div className="space-y-4">
            <p className="text-sm leading-relaxed text-text-secondary">
              Permanently deletes <strong className="text-text-primary">{deleteTarget.full_name}</strong> ({deleteTarget.email})
              and all their data. Cannot be undone. Admin accounts cannot be deleted.
            </p>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setDeleteTarget(null)} disabled={deleting}>Cancel</Button>
              <Button variant="danger" loading={deleting} disabled={deleting}
                onClick={() => void deleteUser()}>
                <Trash2 size={14} /> Delete user
              </Button>
            </div>
          </div>
        </Modal>
      )}

      {selected && sel && (
        <Drawer title={sel.full_name} subtitle={sel.email} onClose={() => setSelected(null)}>
          <div className="space-y-4">
            <div className="flex flex-wrap gap-2">
              <StatusBadge status={sel.status} />
              <Badge tone="violet">{sel.role.replaceAll("_", " ")}</Badge>
              <Badge tone={sel.subscription_tier === "pro" ? "accent" : "neutral"}>{sel.subscription_tier === "pro" ? "Pro" : "Free"} plan</Badge>
              <Badge tone={sel.email_verified ? "accent" : "warning"}>{sel.email_verified ? "Email verified" : "Email not verified"}</Badge>
              {sel.google && <Badge tone="accent">Google linked</Badge>}
            </div>
            <div className="flex flex-wrap gap-1" role="tablist" aria-label="User detail sections">
              {tabs.map((t) => (
                <button key={t} type="button" role="tab" aria-selected={tab === t}
                  onClick={() => setTab(t)}
                  className={`rounded-md px-2.5 py-1.5 text-xs font-medium capitalize ${tab === t ? "bg-accent text-white" : "bg-surface-elevated text-text-secondary"}`}>
                  {t === "ip" ? "IP & Geo" : t}
                </button>
              ))}
            </div>
            {userDetail.error && <p className="text-[13px] text-text-secondary">{userDetail.error}</p>}
            {tab === "profile" && (
              <div className="space-y-4">
                {kv([
                  ["Name", sel.full_name], ["Email", sel.email], ["User ID", sel.id],
                  ["Role", sel.role.replaceAll("_", " ")], ["Status", sel.status],
                  ["Plan", sel.subscription_tier === "pro" ? `Pro${sel.subscription_expires_at ? ` until ${formatDate(sel.subscription_expires_at)}` : ""}` : "Free"],
                  ["Auth provider", sel.auth_provider], ["Email verified", sel.email_verified ? "Yes" : "No"],
                  ["Created", formatDate(sel.created_at)],
                  ["Last login", sel.last_login_at ? formatDate(sel.last_login_at) : "—"],
                  ["Last seen", sel.last_seen_at ? formatDate(sel.last_seen_at) : "—"],
                  ["Last activity", d?.last_activity_at ? formatDate(d.last_activity_at) : "—"],
                ])}
                <div className="rounded-lg border border-border bg-background p-4">
                  <h4 className="text-sm font-semibold">Google account</h4>
                  {sel.google ? (
                    <div className="mt-3 space-y-3">
                      <div className="flex items-center gap-3">
                        {sel.google.avatar_url ? (
                          <img src={sel.google.avatar_url} alt="Google profile" referrerPolicy="no-referrer"
                            className="h-14 w-14 rounded-full object-cover" />
                        ) : (
                          <span className="flex h-14 w-14 items-center justify-center rounded-full bg-surface-elevated text-lg font-semibold">
                            {sel.google.name.trim().charAt(0).toUpperCase() || "G"}
                          </span>
                        )}
                        <div>
                          <p className="font-medium">{sel.google.name}</p>
                          <p className="text-xs text-text-secondary">{sel.google.email}</p>
                          <Badge tone="accent">Google</Badge>
                        </div>
                      </div>
                      {kv([
                        ["Provider", sel.google.provider],
                        ["Google name", sel.google.name],
                        ["Given name", sel.google.given_name],
                        ["Family name", sel.google.family_name],
                        ["Google email", sel.google.email],
                        ["Email verified", sel.google.email_verified ? "Yes" : "No"],
                        ["Google subject ID", sel.google.subject],
                        ["Supabase user ID", sel.google.supabase_user_id],
                        ["Providers", sel.google.providers?.join(", ")],
                        ["Locale", sel.google.locale],
                        ["Hosted domain (Workspace)", sel.google.hosted_domain],
                        ["Profile photo URL", sel.google.avatar_url],
                        ["Google identity created", sel.google.identity_created_at ? formatDate(sel.google.identity_created_at) : null],
                        ["Last sign-in (Supabase)", sel.google.last_sign_in_at ? formatDate(sel.google.last_sign_in_at) : null],
                        ["Linked", sel.google.linked_at ? formatDate(sel.google.linked_at) : "—"],
                        ["Last Google login", sel.google.last_google_login_at ? formatDate(sel.google.last_google_login_at) : "—"],
                        ["Google logins", sel.google.login_count],
                        ["Last login IP", sel.last_login_ip],
                        ["Registration IP", sel.registration_ip],
                        ["Location (approx.)", [sel.geo_city, sel.geo_region, sel.geo_country].filter(Boolean).join(", ") || null],
                        ["Device", sel.last_device ? [sel.last_device.os, sel.last_device.device_name, sel.last_device.app_version].filter(Boolean).join(" · ") || null : null],
                      ].filter(([, v]) => v !== null && v !== undefined && v !== "") as Array<[string, unknown]>)}
                      <p className="text-[12px] text-text-secondary">Everything above is what Google shares with login scopes only. Google never shares the user's password, contacts or files — none are requested, stored or shown. Extra fields fill in after the user's next Google login.</p>
                    </div>
                  ) : (
                    <p className="mt-2 text-[13px] text-text-secondary">No Google account linked yet. It appears here after the user's first Continue with Google sign-in.</p>
                  )}
                </div>
              </div>
            )}
            {tab === "credits" && (
              <div className="space-y-4">
                {kv([["Credits balance (fictional)", d ? formatDemoCredits(d.demo_credit_balance) : "…"],
                  ["Ledger entries", d?.counts.ledger_entries], ["Credit requests", d?.counts.credit_requests],
                  ["Pending requests", d?.counts.pending_credit_requests], ["Transfers", transferCount],
                  ...holdingRows.map((h) => [
                    `${h.network.toUpperCase()} holding — USDT (credits)`,
                    `${formatSimulatedUsdt(h.amount)} USDT · ${h.orders} completed order(s)`,
                  ] as [string, unknown])])}
                <ActivityList title="Transfers — USDT (credits), in-app only (latest 20)" rows={transferRows.map((t) => ({
                  id: t.id,
                  main: `${t.direction === "sent" ? "Sent" : "Received"} ${formatSimulatedUsdt(t.amount)} USDT (credits)${t.source === "holding" && t.network ? ` · ${t.network.toUpperCase()} holding` : " · balance"}`,
                  sub: `${t.counterparty_name ?? "—"} ${t.counterparty_email ?? ""} · ${t.reference} · ${t.status} · ${formatDate(t.created_at)}`,
                }))} />
                <div className="rounded-lg border border-border bg-background p-4">
                  <h4 className="text-sm font-semibold">Adjust credits</h4>
                  <p className="mt-0.5 text-[12px] text-text-secondary">Fictional credits only, reason required, ledger + audit written.</p>
                  <div className="mt-3 space-y-3">
                    <Field label="Signed amount (e.g. 500 or -200)">
                      <Input type="number" aria-label="Signed credit adjustment amount" value={adjustAmount} onChange={(e) => setAdjustAmount(e.target.value)} />
                    </Field>
                    <Field label="Reason (audit log)">
                      <Input type="text" aria-label="Credit adjustment reason" placeholder="Why?" value={adjustReason} onChange={(e) => setAdjustReason(e.target.value)} />
                    </Field>
                    <Button variant="primary" className="w-full" loading={busy} disabled={me?.role !== "super_admin"} onClick={() => void adjust()}>Apply adjustment</Button>
                    {me?.role !== "super_admin" && <p className="text-[12px] text-text-secondary">Requires super_admin (API enforced).</p>}
                  </div>
                </div>
                <ActivityList title="Credits / ledger (latest 20)" rows={(d?.recent.ledger ?? []).map((e) => ({
                  id: e.id,
                  main: `${e.amount > 0 ? "+" : ""}${formatDemoCredits(e.amount)} credits · balance ${formatDemoCredits(e.balance_after)}`,
                  sub: `${e.entry_type.replaceAll("_", " ")} · ${e.reason} · ${formatDate(e.created_at)}`,
                }))} />
              </div>
            )}
            {tab === "ip" && (
              <div className="space-y-4">
                {kv([
                  ["Registration IP", sel.registration_ip], ["Last login IP", sel.last_login_ip],
                  ["Last seen IP", sel.last_seen_ip],
                  ["Last seen at", sel.last_seen_at ? formatDate(sel.last_seen_at) : "—"],
                  ["Country (approx.)", sel.geo_country], ["State / region (approx.)", sel.geo_region],
                  ["City (approx.)", sel.geo_city], ["Geo from IP", sel.geo_ip],
                ])}
                <p className="text-[12px] text-text-secondary">Location is approximate from IP lookup — never precise GPS. Unknown shows —.</p>
                <ActivityList title="IP / login history" rows={(d?.device_history ?? []).map((h) => ({
                  id: h.id, main: `${h.event} · ${dash(h.ip)}`,
                  sub: `${h.device?.device_name ?? ""} ${formatDate(h.created_at)}`,
                }))} />
              </div>
            )}
            {tab === "device" && (
              <div className="space-y-4">
                {kv([
                  ["Device name", sel.last_device?.device_name],
                  ["OS", sel.last_device?.os], ["OS version", sel.last_device?.os_version],
                  ["App version", sel.last_device?.app_version], ["CPU", sel.last_device?.cpu],
                  ["Architecture", sel.last_device?.arch],
                  ["RAM", sel.last_device?.ram_mb ? `${Math.round(sel.last_device.ram_mb / 1024)} GB` : "—"],
                  ["Screen", sel.last_device?.screen], ["Timezone", sel.last_device?.timezone],
                  ["Language", sel.last_device?.language],
                  ["Device seen at", sel.last_device_at ? formatDate(sel.last_device_at) : "—"],
                ])}
                <ActivityList title="Device history" rows={(d?.device_history ?? []).map((h) => ({
                  id: h.id,
                  main: `${h.event} · ${h.device?.device_name ?? "unknown device"} · ${h.device?.os ?? ""} ${h.device?.os_version ?? ""}`,
                  sub: `app ${h.device?.app_version ?? "—"} · ${dash(h.ip)} · ${formatDate(h.created_at)}`,
                }))} />
              </div>
            )}
            {tab === "sessions" && (
              <ActivityList title={`Sessions (active: ${d?.counts.active_sessions ?? "…"})`} rows={(d?.sessions ?? []).map((x) => ({
                id: x.id, main: `${x.client_type} · ${x.revoked_at ? "revoked" : "active/expired check by expiry"}`,
                sub: `created ${formatDate(x.created_at)} · last used ${formatDate(x.last_used_at)} · expires ${formatDate(x.expires_at)}`,
              }))} />
            )}
            {tab === "activity" && (
              <div className="grid grid-cols-2 gap-2 text-[13px]">
                {([
                  ["Orders", d?.counts.runs], ["Ledger entries", d?.counts.ledger_entries],
                  ["Credit requests", d?.counts.credit_requests], ["Pending requests", d?.counts.pending_credit_requests],
                  ["Invoices", d?.counts.invoices], ["Paid invoices", d?.counts.paid_invoices],
                  ["Notifications", d?.counts.notifications], ["Unread", d?.counts.unread_notifications],
                  ["Testnet records", d?.counts.testnet_records], ["Transfers", transferCount],
                  ["Active sessions", d?.counts.active_sessions],
                ] as Array<[string, number | undefined]>).map(([label, value]) => (
                  <div key={label} className="rounded-lg border border-border px-3 py-2">
                    <span className="block text-text-secondary">{label}</span>
                    <span className="font-mono font-semibold">{value ?? "…"}</span>
                  </div>
                ))}
              </div>
            )}
            {tab === "orders" && (
              <div className="space-y-4">
                <div>
                  <h4 className="mb-2 text-sm font-semibold">
                    Orders (latest 20, pending first)
                    {pendingOrders.length > 0 && (
                      <span className="ml-2"><Badge tone="warning">{pendingOrders.length} pending</Badge></span>
                    )}
                  </h4>
                  <p className="mb-2 text-[12px] text-text-secondary">
                    Buying holds the credits as a pending order. Complete it, or reject it to refund
                    the held credits. Fictional and in-app only — nothing is sent to any external wallet.
                  </p>
                  {orders.length === 0 ? (
                    <p className="text-[13px] text-text-secondary">No orders.</p>
                  ) : (
                    <ul className="space-y-2">
                      {pendingOrders.map((r) => (
                        <li key={r.id} className="rounded-lg border border-amber-500/60 bg-amber-500/10 px-3 py-2 text-sm">
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium break-all">
                              {r.reference} · {r.product_name} · {formatSimulatedUsdt(r.simulated_usdt_amount)} USDT (fictional)
                            </span>
                            <StatusBadge status={r.status as string} />
                          </span>
                          <span className="block text-xs text-text-secondary break-all">
                            {r.network.toUpperCase()} · {r.duration_days ?? 90} days · {formatDemoCredits(r.demo_credits_spent)} credits held · {formatDate(r.created_at)}
                          </span>
                          <span className="mt-2 flex flex-wrap gap-2">
                            <Button variant="primary" className="px-2.5 py-1 text-xs"
                              loading={orderBusyId === r.id}
                              disabled={orderBusyId !== null || sel.id === me?.id}
                              onClick={() => void reviewOrder(r.id, "complete")}>
                              Complete
                            </Button>
                            <Button variant="danger" className="px-2.5 py-1 text-xs"
                              loading={orderBusyId === r.id}
                              disabled={orderBusyId !== null || sel.id === me?.id}
                              onClick={() => void reviewOrder(r.id, "reject")}>
                              Reject (refund credits)
                            </Button>
                            {sel.id === me?.id && (
                              <span className="text-[12px] text-text-secondary">You cannot review your own order.</span>
                            )}
                          </span>
                        </li>
                      ))}
                      {otherOrders.map((r) => (
                        <li key={r.id} className="rounded-lg border border-border px-3 py-2 text-sm">
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium break-all">
                              {r.reference} · {r.product_name} · {formatSimulatedUsdt(r.simulated_usdt_amount)} USDT (fictional)
                            </span>
                            <StatusBadge status={r.status as string} />
                          </span>
                          <span className="block text-xs text-text-secondary break-all">
                            {r.network.toUpperCase()} · {r.duration_days ?? 90} days · {formatDemoCredits(r.demo_credits_spent)} credits · {formatDate(r.created_at)}
                          </span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
                <ActivityList title="Testnet records (latest 20)" rows={(d?.recent.testnet_records ?? []).map((r) => ({
                  id: r.id, main: `${r.network.toUpperCase()} · ${r.status.replaceAll("_", " ")}`,
                  sub: `${r.note} · ${formatDate(r.created_at)}`,
                }))} />
              </div>
            )}
            {tab === "payments" && (
              <ActivityList title="Payments / invoices (latest 20)" rows={(d?.recent.invoices ?? []).map((i) => ({
                id: i.id, main: `${i.reference} · ${i.plan_name} · ${i.amount} ${i.currency}`,
                sub: `${i.network.toUpperCase()} · ${i.status.replaceAll("_", " ")} · ${formatDate(i.created_at)}${i.paid_at ? ` · paid ${formatDate(i.paid_at)}` : ""}`,
              }))} />
            )}
            {tab === "requests" && (
              <ActivityList title="Credit requests (latest 20)" rows={(d?.recent.credit_requests ?? []).map((r) => ({
                id: r.id, main: `${formatDemoCredits(r.amount)} credits · ${r.status}`,
                sub: `${r.reason}${r.tx_hash ? ` · tx ${r.tx_hash.slice(0, 12)}…` : ""}${r.review_note ? ` · review: ${r.review_note}` : ""} · ${formatDate(r.created_at)}`,
              }))} />
            )}
            {tab === "notifications" && (
              <ActivityList title="Notifications (latest 20)" rows={(d?.recent.notifications ?? []).map((n) => ({
                id: n.id, main: `${n.title}${n.read ? "" : " (unread)"}`,
                sub: `${n.body} · ${formatDate(n.created_at)}`,
              }))} />
            )}
            <p className="text-[12px] text-text-secondary">
              Everything stored is shown except password/hash/token/secrets — those can never be displayed.
              Support/docs activity is not stored, so none is shown.
            </p>
          </div>
        </Drawer>
      )}
    </div>
  );
}


/* ---------------- Credits ---------------- */

const PAYMENT_WARNING =
  "Verify payment received in your wallet before approving — screenshots can be faked";

/** Block-explorer transaction URL for the request's payment network. */
function explorerTxUrl(network: string | null, txHash: string | null): string | null {
  if (!network || !txHash) return null;
  switch (network.toUpperCase()) {
    case "TRC20": return `https://tronscan.org/#/transaction/${txHash}`;
    case "ERC20": return `https://etherscan.io/tx/${txHash}`;
    case "BEP20": return `https://bscscan.com/tx/${txHash}`;
    default: return null;
  }
}

function formatUsdtAmount(n: number): string {
  return `${Number.isInteger(n) ? n : n.toFixed(2)} USDT`;
}

/**
 * Payment screenshot fetched as an authenticated blob (no public URL).
 * The server sends the full image; CSS sizes it as thumbnail or full view.
 */
function ScreenshotImage({ id, className, alt }: { id: string; className: string; alt: string }) {
  const { api } = useAdmin();
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    let objectUrl: string | null = null;
    api.adminCreditRequestScreenshot(id)
      .then((blob) => {
        if (!live) return;
        objectUrl = URL.createObjectURL(blob);
        setUrl(objectUrl);
      })
      .catch(() => { if (live) setFailed(true); });
    return () => {
      live = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [api, id]);
  if (failed) {
    return (
      <span className={`flex items-center justify-center rounded-md border border-border bg-surface text-[11px] text-text-secondary ${className}`}>
        Unavailable
      </span>
    );
  }
  if (!url) return <Skeleton className={className} />;
  return <img src={url} alt={alt} className={`${className} rounded-md border border-border object-contain`} />;
}

export function AdminCredits() {
  const { api, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [status, setStatus] = useState("pending");
  const [search, setSearch] = useState("");
  const [network, setNetwork] = useState("");
  const [sort, setSort] = useState("newest");
  const [page, setPage] = useState(1);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [selected, setSelected] = useState<CreditRequest | null>(null);
  const [confirmApprove, setConfirmApprove] = useState<CreditRequest | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const { data: allReq, error, loading, reload } = useAsync(
    () => fetchAll((p) => api.adminCreditRequests({ page: p, page_size: 100 })),
    [refreshTick],
  );
  const filteredReq = useMemo(() => {
    const q = search.trim().toLowerCase();
    const rows = (allReq ?? []).filter((r) =>
      (!status || r.status === status) &&
      (!network || (r.payment_network ?? "").toUpperCase() === network) &&
      (!q || [r.user_name, r.user_email, r.requester_name, r.requester_email, r.tx_hash, r.status, r.reason]
        .filter(Boolean).join(" ").toLowerCase().includes(q)));
    return rows.sort((a, b) => sort === "amount" ? b.amount - a.amount
      : sort === "oldest" ? a.created_at.localeCompare(b.created_at)
      : b.created_at.localeCompare(a.created_at));
  }, [allReq, status, network, search, sort]);
  const data = { items: filteredReq.slice((page - 1) * 25, page * 25), total: filteredReq.length, page, page_size: 25 };

  async function review(request: CreditRequest, approve: boolean) {
    const note = (notes[request.id] ?? "").trim();
    if (!approve && !note) {
      toast("error", "Reject reason required", "Enter a reason before rejecting; the user sees it.");
      return;
    }
    setBusyId(request.id);
    try {
      await api.adminReviewCreditRequest(request.id, approve, note);
      toast("success", approve ? "Request approved" : "Request rejected",
        "The user was notified; the ledger and audit log were updated.");
      setSelected(null);
      setConfirmApprove(null);
      refresh();
    } catch (e) {
      toast("error", "Review failed", errorMessage(e));
    } finally {
      setBusyId(null);
    }
  }

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast("success", `${label} copied`);
    } catch {
      toast("error", "Copy failed", "Select and copy it manually.");
    }
  }

  const detail = selected;
  const detailExplorer = detail ? explorerTxUrl(detail.payment_network, detail.tx_hash) : null;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageTitle title="Credit requests" sub="Credit purchases at 1 USDT = 1 credit. Approval writes an immutable ledger entry and grants the credits." />
      <p className="rounded-md border border-warning/50 bg-surface px-4 py-3 text-sm font-medium text-warning">
        {PAYMENT_WARNING}
      </p>
      <div className="flex shrink-0 flex-wrap gap-2">
        <div className="relative min-w-56 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input className="mt-0 pl-9" type="search" aria-label="Search credit requests" placeholder="Search user, email, tx hash…" value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        </div>
        <Select className="mt-0 w-44" aria-label="Filter credit requests by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
          <option value="">All statuses</option><option value="pending">Pending</option>
          <option value="approved">Approved</option><option value="rejected">Rejected</option>
        </Select>
        <Select className="mt-0 w-36" aria-label="Filter by network" value={network} onChange={(e) => { setNetwork(e.target.value); setPage(1); }}>
          <option value="">All networks</option><option value="TRC20">TRC20</option>
          <option value="ERC20">ERC20</option><option value="BEP20">BEP20</option>
        </Select>
        <Select className="mt-0 w-40" aria-label="Sort credit requests" value={sort} onChange={(e) => setSort(e.target.value)}>
          <option value="newest">Newest first</option><option value="oldest">Oldest first</option>
          <option value="amount">Amount high–low</option>
        </Select>
        <Button onClick={() => downloadCsv("tetherlab-credit-requests.csv", filteredReq.map((r) => ({
          id: r.id, user: r.user_name ?? r.requester_name ?? "", email: r.user_email ?? r.requester_email ?? "",
          credits: r.amount, usdt: r.usdt_amount ?? "", network: r.payment_network ?? "",
          tx_hash: r.tx_hash ?? "", status: r.status, created_at: r.created_at,
        })))}><Download size={14} /> Export CSV ({filteredReq.length})</Button>
      </div>
      <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {loading && !allReq ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "user", header: "Requester", render: (r) => {
                  const name = r.user_name ?? r.requester_name;
                  const email = r.user_email ?? r.requester_email;
                  return name || email ? (
                    <span>
                      <span className="font-medium">{name ?? email}</span>
                      {name && email && <span className="block text-xs text-text-secondary">{email}</span>}
                    </span>
                  ) : (
                    <span className="font-mono text-[11px] break-all" title={r.user_id}>{r.user_id.slice(0, 13)}…</span>
                  );
                } },
                { key: "amount", header: "Credits / USDT", render: (r) => (
                  <span className="font-mono">
                    {formatDemoCredits(r.amount)}
                    <span className="block text-xs text-text-secondary">{formatUsdtAmount(r.usdt_amount)}</span>
                  </span>
                ) },
                { key: "payment", header: "Payment", render: (r) => (
                  <span className="space-y-1">
                    {r.payment_network && <Badge tone="neutral">{r.payment_network}</Badge>}
                    {r.tx_hash ? (
                      <span className="flex items-center gap-1 font-mono text-[11px]" title={r.tx_hash}>
                        {r.tx_hash.slice(0, 10)}…{r.tx_hash.slice(-6)}
                        <button type="button" aria-label="Copy transaction hash" className="text-text-secondary hover:text-text-primary"
                          onClick={() => void copyText(r.tx_hash ?? "", "Transaction hash")}>
                          <Copy size={12} />
                        </button>
                      </span>
                    ) : (
                      <span className="block text-xs text-text-secondary">No tx hash</span>
                    )}
                    {r.tx_hash_duplicate && <Badge tone="danger">Duplicate tx hash</Badge>}
                  </span>
                ) },
                { key: "screenshot", header: "Screenshot", render: (r) =>
                  r.has_screenshot ? (
                    <button type="button" aria-label="View payment screenshot" onClick={() => setSelected(r)}>
                      <ScreenshotImage id={r.id} alt="Payment screenshot" className="h-14 w-20" />
                    </button>
                  ) : (
                    <span className="text-xs text-text-secondary">None</span>
                  ) },
                { key: "status", header: "Status", render: (r) => <StatusBadge status={r.status} /> },
                { key: "date", header: "Date", render: (r) => <span className="text-text-secondary">{formatDate(r.created_at)}</span> },
                { key: "review", header: "Review", render: (r) => (
                  <span className="flex items-center gap-1.5">
                    <Button className="px-2.5 py-1.5 text-xs" aria-label={`View credit request ${r.id.slice(0, 8)}`}
                      onClick={() => setSelected(r)}>
                      <Eye size={13} /> View
                    </Button>
                    {r.status === "pending" ? (
                      <>
                        <Button variant="primary" className="px-2.5 py-1.5 text-xs" disabled={busyId === r.id}
                          aria-label={`Approve credit request ${r.id.slice(0, 8)}`}
                          onClick={() => setConfirmApprove(r)}>Approve</Button>
                        <Button variant="danger" className="px-2.5 py-1.5 text-xs" disabled={busyId === r.id}
                          aria-label={`Reject credit request ${r.id.slice(0, 8)}`}
                          onClick={() => setSelected(r)}>Reject</Button>
                      </>
                    ) : (
                      <span className="text-text-secondary">{r.review_note ?? "—"}</span>
                    )}
                  </span>
                ) },
              ]}
              rows={data?.items ?? []}
              rowKey={(r) => r.id}
              emptyTitle="No requests"
              emptyBody="Credit purchase requests from users will appear here."
            />
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>

      {detail && (
        <Drawer
          title="Credit request"
          subtitle={`${formatDemoCredits(detail.amount)} · ${formatUsdtAmount(detail.usdt_amount)}`}
          onClose={() => setSelected(null)}
        >
          <div className="space-y-4">
            <p className="rounded-md border border-warning/50 bg-surface px-3 py-2 text-[13px] font-medium text-warning">
              {PAYMENT_WARNING}
            </p>
            {detail.tx_hash_duplicate && (
              <p className="rounded-md border border-error/50 bg-surface px-3 py-2 text-[13px] font-medium text-error">
                Duplicate transaction hash: another request carries the same hash. Do not approve both.
              </p>
            )}
            <dl className="space-y-2 text-sm">
              <div className="flex justify-between gap-3">
                <dt className="text-text-secondary">User</dt>
                <dd className="text-right font-medium">
                  {detail.requester_name ?? detail.user_name ?? "—"}
                  {(detail.requester_email ?? detail.user_email) && (
                    <span className="block text-xs font-normal text-text-secondary">
                      {detail.requester_email ?? detail.user_email}
                    </span>
                  )}
                </dd>
              </div>
              <div className="flex justify-between gap-3">
                <dt className="text-text-secondary">Credits</dt>
                <dd className="font-mono">{formatDemoCredits(detail.amount)}</dd>
              </div>
              <div className="flex justify-between gap-3">
                <dt className="text-text-secondary">USDT amount</dt>
                <dd className="font-mono">{formatUsdtAmount(detail.usdt_amount)}</dd>
              </div>
              <div className="flex justify-between gap-3">
                <dt className="text-text-secondary">Network</dt>
                <dd>{detail.payment_network ?? "—"}</dd>
              </div>
              <div>
                <dt className="text-text-secondary">Wallet shown to user</dt>
                <dd className="mt-1 flex items-start gap-1.5 font-mono text-[12px] break-all">
                  <span className="min-w-0">{detail.wallet_address_shown ?? "—"}</span>
                  {detail.wallet_address_shown && (
                    <button type="button" aria-label="Copy wallet address" className="shrink-0 text-text-secondary hover:text-text-primary"
                      onClick={() => void copyText(detail.wallet_address_shown ?? "", "Wallet address")}>
                      <Copy size={13} />
                    </button>
                  )}
                </dd>
              </div>
              <div>
                <dt className="text-text-secondary">Transaction hash</dt>
                <dd className="mt-1 flex items-start gap-1.5 font-mono text-[12px] break-all">
                  <span className="min-w-0">{detail.tx_hash ?? "—"}</span>
                  {detail.tx_hash && (
                    <button type="button" aria-label="Copy transaction hash" className="shrink-0 text-text-secondary hover:text-text-primary"
                      onClick={() => void copyText(detail.tx_hash ?? "", "Transaction hash")}>
                      <Copy size={13} />
                    </button>
                  )}
                </dd>
                {detailExplorer && (
                  <a href={detailExplorer} target="_blank" rel="noreferrer"
                    className="mt-1.5 inline-flex items-center gap-1 text-[13px] font-medium text-accent hover:underline">
                    View on explorer <ExternalLink size={13} />
                  </a>
                )}
              </div>
              <div className="flex justify-between gap-3">
                <dt className="text-text-secondary">Submitted</dt>
                <dd>{formatDate(detail.created_at)}</dd>
              </div>
              <div className="flex items-center justify-between gap-3">
                <dt className="text-text-secondary">Status</dt>
                <dd><StatusBadge status={detail.status} /></dd>
              </div>
              {detail.reason && (
                <div>
                  <dt className="text-text-secondary">Reason</dt>
                  <dd className="mt-1">{detail.reason}</dd>
                </div>
              )}
              {detail.status !== "pending" && detail.review_note && (
                <div>
                  <dt className="text-text-secondary">Review note</dt>
                  <dd className="mt-1">{detail.review_note}</dd>
                </div>
              )}
            </dl>

            <div>
              <p className="mb-2 text-sm font-medium">Payment screenshot</p>
              {detail.has_screenshot ? (
                <ScreenshotImage id={detail.id} alt="Payment screenshot full view" className="max-h-[420px] w-full" />
              ) : (
                <p className="text-sm text-text-secondary">No screenshot attached.</p>
              )}
            </div>

            {detail.status === "pending" && (
              <div className="space-y-3 border-t border-border pt-4">
                <Field label="Review note" hint="Required when rejecting; the user sees the reason.">
                  <Input
                    type="text"
                    aria-label="Review note"
                    placeholder="e.g. Payment not received"
                    value={notes[detail.id] ?? ""}
                    onChange={(e) => setNotes({ ...notes, [detail.id]: e.target.value })}
                  />
                </Field>
                <div className="flex flex-wrap gap-2">
                  <Button variant="primary" loading={busyId === detail.id}
                    onClick={() => setConfirmApprove(detail)}>
                    Approve
                  </Button>
                  <Button variant="danger" loading={busyId === detail.id}
                    onClick={() => void review(detail, false)}>
                    Reject
                  </Button>
                  <Button onClick={() => setSelected(null)}>Keep pending</Button>
                </div>
              </div>
            )}
          </div>
        </Drawer>
      )}

      {confirmApprove && (
        <ConfirmDialog
          title="Approve credit request?"
          body={`${PAYMENT_WARNING}. Approving grants ${formatDemoCredits(confirmApprove.amount)} for ${formatUsdtAmount(confirmApprove.usdt_amount)}${confirmApprove.payment_network ? ` on ${confirmApprove.payment_network}` : ""}.`}
          confirmLabel="Approve and grant credits"
          loading={busyId === confirmApprove.id}
          onConfirm={() => void review(confirmApprove, true)}
          onClose={() => setConfirmApprove(null)}
        />
      )}
    </div>
  );
}

/* ---------------- Payments ---------------- */

export function AdminPayments() {
  const { api, user: me, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [status, setStatus] = useState("");
  const [page, setPage] = useState(1);
  const { data, error, loading, reload } = useAsync(
    () => api.adminInvoices({ status: (status || undefined) as never, page, page_size: 15 }),
    [status, page, refreshTick],
  );

  async function review(id: string, action: "reject" | "mark_refunded") {
    try {
      await api.adminReviewInvoice(id, action, "Reviewed in admin console");
      toast("success", action === "reject" ? "Invoice rejected" : "Invoice marked refunded");
      refresh();
    } catch (e) {
      toast("error", "Review failed", errorMessage(e));
    }
  }

  return (
    <div className="admin-scroll h-full space-y-5 pr-1">
      <PageTitle
        title="Payment management"
        sub="Manual review can only reject or mark refunded. Access is granted solely by independently verified payment webhooks — there is no approve button, by design."
      />
      <Select className="mt-0 w-52" aria-label="Filter invoices by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
        <option value="">All statuses</option>
        <option value="awaiting_payment">Awaiting payment</option>
        <option value="confirming">Confirming</option>
        <option value="verified_paid">Verified paid</option>
        <option value="expired">Expired</option>
        <option value="rejected">Rejected</option>
        <option value="refunded">Refunded</option>
      </Select>
      <Card>
        {loading && !data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "ref", header: "Reference", render: (i) => <span className="font-mono text-[12px]">{i.reference}</span> },
                { key: "plan", header: "Plan", render: (i) => i.plan_name },
                { key: "network", header: "Network", render: (i) => <NetworkBadge network={i.network} /> },
                { key: "amount", header: "Amount", render: (i) => <span className="font-mono">{i.amount} {i.currency}</span> },
                { key: "status", header: "Status", render: (i) => (
                  <span className="flex flex-wrap gap-1.5">
                    <StatusBadge status={i.status} />
                    {i.provider_is_test_double && <Badge tone="warning">Test invoice</Badge>}
                  </span>
                ) },
                { key: "verification", header: "Verification", render: (i) => <span className="text-text-secondary">{verificationLabel(i.verification)}</span> },
                { key: "created", header: "Created", render: (i) => <span className="text-text-secondary">{formatDate(i.created_at)}</span> },
                { key: "actions", header: "", render: (i) =>
                  ["awaiting_payment", "confirming"].includes(i.status) ? (
                    <span className="flex gap-1.5">
                      <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Reject invoice ${i.reference}`}
                        onClick={() => void review(i.id, "reject")}>Reject</Button>
                      <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`Mark invoice ${i.reference} refunded`}
                        disabled={me?.role !== "super_admin"}
                        title={me?.role !== "super_admin" ? "Requires super_admin role" : undefined}
                        onClick={() => void review(i.id, "mark_refunded")}>Mark refunded</Button>
                    </span>
                  ) : null },
              ]}
              rows={data?.items ?? []}
              rowKey={(i) => i.id}
              emptyTitle="No invoices"
              emptyBody="Subscription invoices will appear here."
            />
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>
    </div>
  );
}

/* ---------------- Content ---------------- */

/** ISO timestamp -> value for <input type="datetime-local"> (local time). */
function toLocalInput(iso: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
/** datetime-local value -> ISO timestamp; empty clears the bound (null). */
function fromLocalInput(value: string): string | null {
  if (!value) return null;
  const d = new Date(value);
  return Number.isNaN(d.getTime()) ? null : d.toISOString();
}
function announcementStatus(a: Announcement): { label: string; tone: "accent" | "warning" | "danger" | "neutral" } {
  if (!a.active) return { label: "Disabled", tone: "neutral" };
  const now = Date.now();
  if (a.starts_at && new Date(a.starts_at).getTime() > now) return { label: "Scheduled", tone: "warning" };
  if (a.ends_at && new Date(a.ends_at).getTime() <= now) return { label: "Expired", tone: "danger" };
  return { label: "Live", tone: "accent" };
}

export function AdminContent() {
  const { api, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [startsAt, setStartsAt] = useState("");
  const [endsAt, setEndsAt] = useState("");
  const [editing, setEditing] = useState<Announcement | null>(null);
  const [busy, setBusy] = useState(false);
  const { data, error, reload } = useAsync(() => api.adminAnnouncements(), [refreshTick]);

  function resetForm() {
    setTitle("");
    setBody("");
    setStartsAt("");
    setEndsAt("");
    setEditing(null);
  }

  async function publish() {
    const schedule = { starts_at: fromLocalInput(startsAt), ends_at: fromLocalInput(endsAt) };
    if (schedule.starts_at && schedule.ends_at && schedule.ends_at <= schedule.starts_at) {
      toast("error", "Publish failed", "Schedule end must be after schedule start.");
      return;
    }
    setBusy(true);
    try {
      if (editing) {
        await api.adminUpdateAnnouncement(editing.id, { title: title.trim(), body: body.trim(), ...schedule });
        toast("success", "Announcement updated");
      } else {
        await api.adminCreateAnnouncement(title.trim(), body.trim(), schedule);
        const liveNow = (!schedule.starts_at || new Date(schedule.starts_at).getTime() <= Date.now())
          && (!schedule.ends_at || new Date(schedule.ends_at).getTime() > Date.now());
        toast("success", liveNow ? "Announcement published" : "Announcement scheduled",
          liveNow ? "Delivered to every user's notification center." : "It will appear when its schedule window opens.");
      }
      resetForm();
      refresh();
    } catch (e) {
      toast("error", "Publish failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="admin-scroll h-full space-y-5 pr-1">
      <PageTitle title="Content management" sub="Announcements appear in the desktop app and notification centers without a rebuild." />
      <div className="grid gap-5 xl:grid-cols-5">
        <Card className="xl:col-span-2">
          <CardHeader title={editing ? "Edit announcement" : "New announcement"} />
          <div className="space-y-4 px-5 py-4">
            <Field label="Title">
              <Input type="text" aria-label="Announcement title" value={title} onChange={(e) => setTitle(e.target.value)} />
            </Field>
            <Field label="Body">
              <Textarea aria-label="Announcement body" value={body} onChange={(e) => setBody(e.target.value)} />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field label="Schedule start" hint="Empty = live immediately.">
                <Input type="datetime-local" aria-label="Announcement schedule start" value={startsAt}
                  onChange={(e) => setStartsAt(e.target.value)} />
              </Field>
              <Field label="Schedule end" hint="Empty = no expiry.">
                <Input type="datetime-local" aria-label="Announcement schedule end" value={endsAt}
                  onChange={(e) => setEndsAt(e.target.value)} />
              </Field>
            </div>
            <div className="flex gap-2">
              <Button variant="primary" loading={busy} onClick={() => void publish()}>
                <Megaphone size={15} /> {editing ? "Save changes" : "Publish announcement"}
              </Button>
              {editing && (
                <Button onClick={resetForm}>Cancel</Button>
              )}
            </div>
          </div>
        </Card>
        <Card className="xl:col-span-3">
          <CardHeader title="Published content" />
          {error ? (
            <ErrorState message={error} onRetry={reload} />
          ) : (
            <DataTable
              columns={[
                { key: "title", header: "Title", render: (a) => (
                  <span>
                    <span className="font-medium">{a.title}</span>
                    <span className="block max-w-sm truncate text-xs text-text-secondary">{a.body}</span>
                    {(a.starts_at || a.ends_at) && (
                      <span className="block text-xs text-text-secondary">
                        {a.starts_at ? `From ${formatDate(a.starts_at)}` : "From now"}
                        {" · "}
                        {a.ends_at ? `until ${formatDate(a.ends_at)}` : "no expiry"}
                      </span>
                    )}
                  </span>
                ) },
                { key: "status", header: "Status", render: (a) => {
                  const s = announcementStatus(a);
                  return <Badge tone={s.tone}>{s.label}</Badge>;
                } },
                { key: "active", header: "Active", render: (a) => (
                  <Toggle label={`Announcement active: ${a.title}`} checked={a.active}
                    onChange={(v) => {
                      api.adminUpdateAnnouncement(a.id, { active: v })
                        .then(() => refresh())
                        .catch((e) => toast("error", "Update failed", errorMessage(e)));
                    }} />
                ) },
                { key: "date", header: "Updated", render: (a) => <span className="text-text-secondary">{formatDate(a.updated_at)}</span> },
                { key: "actions", header: "", render: (a) => (
                  <span className="flex gap-1.5">
                    <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`Edit announcement ${a.title}`}
                      onClick={() => { setEditing(a); setTitle(a.title); setBody(a.body); setStartsAt(toLocalInput(a.starts_at)); setEndsAt(toLocalInput(a.ends_at)); }}>Edit</Button>
                    <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Delete ${a.title}`} title={`Delete ${a.title}`}
                      onClick={() => {
                        api.adminDeleteAnnouncement(a.id)
                          .then(() => { toast("success", "Announcement deleted"); refresh(); })
                          .catch((e) => toast("error", "Delete failed", errorMessage(e)));
                      }}>
                      <Trash2 size={13} />
                    </Button>
                  </span>
                ) },
              ]}
              rows={data?.items ?? []}
              rowKey={(a) => a.id}
              emptyTitle="No announcements"
              emptyBody="Publish the first announcement."
            />
          )}
        </Card>
      </div>
    </div>
  );
}

/* ---------------- System ---------------- */

export function AdminSystem() {
  const { api, user: me, refreshTick, refresh } = useAdmin();
  const isSuperAdmin = me?.role === "super_admin";
  const toast = useToast();
  const settings = useAsync(() => api.adminSettings(), [refreshTick]);
  const networks = useAsync(() => api.adminNetworks(), [refreshTick]);
  const plans = useAsync(() => api.adminPlans(), [refreshTick]);
  const [draft, setDraft] = useState<{
    app_name: string; maintenance_message: string; announcement_banner: string;
  } | null>(null);
  const [walletDraft, setWalletDraft] = useState<{
    payment_wallet_address: string; payment_wallet_network: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [walletBusy, setWalletBusy] = useState(false);

  const current = settings.data?.settings;
  const form = draft ?? {
    app_name: current?.app_name ?? "",
    maintenance_message: current?.maintenance_message ?? "",
    announcement_banner: current?.announcement_banner ?? "",
  };
  const walletForm = walletDraft ?? {
    payment_wallet_address: current?.payment_wallet_address ?? "",
    payment_wallet_network: current?.payment_wallet_network ?? "",
  };

  async function saveSettings() {
    setBusy(true);
    try {
      await api.adminUpdateSettings(form);
      toast("success", "Settings saved", "Desktop clients update over SSE.");
      setDraft(null);
      refresh();
    } catch (e) {
      toast("error", "Save failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function saveWallet() {
    setWalletBusy(true);
    try {
      await api.adminUpdateSettings({
        payment_wallet_address: walletForm.payment_wallet_address.trim(),
        payment_wallet_network: walletForm.payment_wallet_network,
      });
      toast("success", "Payment wallet saved",
        walletForm.payment_wallet_address.trim()
          ? "Users now see this address when buying credits."
          : "Credit purchases are unavailable until a wallet is set.");
      setWalletDraft(null);
      refresh();
    } catch (e) {
      toast("error", "Save failed", errorMessage(e));
    } finally {
      setWalletBusy(false);
    }
  }

  async function patchSettings(body: Parameters<typeof api.adminUpdateSettings>[0], label: string) {
    try {
      await api.adminUpdateSettings(body);
      toast("success", label);
      refresh();
    } catch (e) {
      toast("error", "Update failed", errorMessage(e));
    }
  }

  if (!current) {
    return settings.error
      ? <Card><ErrorState message={settings.error} onRetry={settings.reload} /></Card>
      : <Skeleton className="h-[400px]" />;
  }

  const flags = current.feature_flags;
  const flagRows: { key: keyof typeof flags; label: string; hint: string }[] = [
    { key: "simulator_enabled", label: "USDT runs", hint: "Allow local runs" },
    { key: "testnet_mode_visible", label: "Testnet mode visible", hint: "Show read-only testnet configuration" },
    { key: "crypto_payments_enabled", label: "Crypto payments", hint: "Allow subscription invoice creation" },
    { key: "credit_requests_enabled", label: "Credit requests", hint: "Allow credit requests" },
    { key: "registrations_open", label: "Registrations open", hint: "Allow new account registration" },
  ];

  return (
    <div className="admin-scroll h-full space-y-5 pr-1">
      <PageTitle title="System configuration" sub="Organized: Application · Credit purchase wallet · Feature flags · Networks · Plans. Remote control — no new release required." />
      {!isSuperAdmin && <SuperAdminNote />}
      <div className="grid gap-5 xl:grid-cols-2">
        <div className="admin-scroll h-full space-y-5 pr-1">
        <Card>
          <CardHeader title="Application" subtitle={`Version ${current.version} · updated ${formatDate(current.updated_at)}`} />
          <div className="space-y-4 px-5 py-4">
            <Field label="Application name">
              <Input type="text" aria-label="Application name" value={form.app_name} disabled={!isSuperAdmin} onChange={(e) => setDraft({ ...form, app_name: e.target.value })} />
            </Field>
            <Field label="Announcement banner" hint="Shown at the top of the desktop app. Empty hides it.">
              <Input type="text" aria-label="Announcement banner" value={form.announcement_banner} disabled={!isSuperAdmin}
                onChange={(e) => setDraft({ ...form, announcement_banner: e.target.value })} />
            </Field>
            <Field label="Maintenance message">
              <Textarea aria-label="Maintenance message" value={form.maintenance_message} disabled={!isSuperAdmin}
                onChange={(e) => setDraft({ ...form, maintenance_message: e.target.value })} />
            </Field>
            <div className="flex items-center justify-between rounded-lg border border-border bg-background px-4 py-3">
              <div>
                <p className="text-sm font-medium">Maintenance mode</p>
                <p className="text-[12px] text-text-secondary">Blocks non-admin mutations at the API</p>
              </div>
              <Toggle
                label="Maintenance mode"
                disabled={!isSuperAdmin}
                checked={current.maintenance_mode}
                onChange={(v) => void patchSettings({ maintenance_mode: v }, v ? "Maintenance mode on" : "Maintenance mode off")}
              />
            </div>
            <Button variant="primary" loading={busy} disabled={!isSuperAdmin} onClick={() => void saveSettings()}>
              Save application settings
            </Button>
          </div>
        </Card>

          <Card>
            <CardHeader
              title="Credit purchase wallet"
              subtitle="1 USDT = 1 credit. Users pay this address, then submit the tx hash and a screenshot for your approval."
            />
            <div className="space-y-4 px-5 py-4">
              <Field
                label="Payment wallet address"
                hint="Shown to users in the software. Empty disables credit purchases. Double-check the address and network — payments to a wrong address cannot be recovered."
              >
                <Input
                  type="text"
                  aria-label="Payment wallet address"
                  placeholder="e.g. T… (TRC20) or 0x… (ERC20/BEP20)"
                  className="font-mono text-[13px]"
                  value={walletForm.payment_wallet_address}
                  disabled={!isSuperAdmin}
                  onChange={(e) => setWalletDraft({ ...walletForm, payment_wallet_address: e.target.value })}
                />
              </Field>
              <Field label="Network">
                <Select
                  aria-label="Payment wallet network"
                  value={walletForm.payment_wallet_network}
                  disabled={!isSuperAdmin}
                  onChange={(e) => setWalletDraft({ ...walletForm, payment_wallet_network: e.target.value })}
                >
                  <option value="">Not set</option>
                  <option value="TRC20">TRC20 (TRON)</option>
                  <option value="ERC20">ERC20 (Ethereum)</option>
                  <option value="BEP20">BEP20 (BNB Chain)</option>
                </Select>
              </Field>
              <Button variant="primary" loading={walletBusy} disabled={!isSuperAdmin} onClick={() => void saveWallet()}>
                Save payment wallet
              </Button>
            </div>
          </Card>
        </div>

        <div className="admin-scroll h-full space-y-5 pr-1">
          <Card>
            <CardHeader title="Feature flags" subtitle="Enforced server-side on every request" />
            <div className="divide-y divide-border">
              {flagRows.map((row) => (
                <div key={row.key} className="flex items-center justify-between px-5 py-3.5">
                  <div>
                    <p className="text-sm font-medium">{row.label}</p>
                    <p className="text-[12px] text-text-secondary">{row.hint}</p>
                  </div>
                  <Toggle
                    label={row.label}
                    disabled={!isSuperAdmin}
                    checked={flags[row.key]}
                    onChange={(v) => void patchSettings(
                      { feature_flags: { ...flags, [row.key]: v } },
                      `${row.label} ${v ? "enabled" : "disabled"}`,
                    )}
                  />
                </div>
              ))}
            </div>
          </Card>

          <Card>
            <CardHeader title="Networks" subtitle="Disabling a network blocks its runs server-side" />
            <div className="divide-y divide-border">
              {(networks.data?.items ?? []).map((n) => (
                <div key={n.id} className="flex items-center justify-between px-5 py-3.5">
                  <div className="flex items-center gap-2.5">
                    <NetworkBadge network={n.id} />
                    <span className="text-[13px]">{n.testnet_name}</span>
                    <Badge tone="warning">broadcast unavailable</Badge>
                  </div>
                  <Toggle
                    label={`Enable ${n.label}`}
                    disabled={!isSuperAdmin}
                    checked={n.enabled}
                    onChange={(v) => {
                      api.adminUpdateNetwork(n.id, v)
                        .then(() => { toast("success", `${n.label} ${v ? "enabled" : "disabled"}`); refresh(); })
                        .catch((e) => toast("error", "Update failed", errorMessage(e)));
                    }}
                  />
                </div>
              ))}
            </div>
          </Card>

          <Card>
            <CardHeader title="Subscription plans" subtitle="Crypto-only software access pricing" />
            <div className="space-y-4 px-5 py-4">
              {(plans.data?.items ?? []).map((plan) => (
                <PlanEditor key={plan.id} planId={plan.id} />
              ))}
              {plans.data && plans.data.items.length === 0 && (
                <EmptyState title="No plans" body="No subscription plan is configured." />
              )}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function PlanEditor({ planId }: { planId: string }) {
  const { api, user: me, refreshTick, refresh } = useAdmin();
  const isSuperAdmin = me?.role === "super_admin";
  const toast = useToast();
  const plans = useAsync(() => api.adminPlans(), [refreshTick]);
  const plan = plans.data?.items.find((p) => p.id === planId);
  const [price, setPrice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (!plan) return <Skeleton className="h-16" />;
  return (
    <div className="rounded-lg border border-border bg-background p-4">
      <div className="flex items-center justify-between">
        <p className="text-sm font-medium">{plan.name}</p>
        <Toggle
          label={`Plan active: ${plan.name}`}
          disabled={!isSuperAdmin}
          checked={plan.active}
          onChange={(v) => {
            api.adminUpdatePlan(plan.id, { active: v })
              .then(() => { toast("success", v ? "Plan enabled" : "Plan disabled"); refresh(); })
              .catch((e) => toast("error", "Update failed", errorMessage(e)));
          }}
        />
      </div>
      <p className="mt-1 text-[12px] text-text-secondary">{plan.description}</p>
      <div className="mt-3 flex items-end gap-2">
        <Field label={`Price (${plan.price_currency}, ${plan.duration_days} days)`}>
          <Input
            className="w-36"
            aria-label={`Price for ${plan.name}`}
            disabled={!isSuperAdmin}
            type="number"
            min={0}
            step="any"
            value={price ?? plan.price_amount}
            onChange={(e) => setPrice(e.target.value)}
          />
        </Field>
        <Button
          loading={busy}
          disabled={!isSuperAdmin}
          onClick={() => {
            setBusy(true);
            api.adminUpdatePlan(plan.id, { price_amount: price ?? plan.price_amount })
              .then(() => { toast("success", "Plan price updated"); setPrice(null); refresh(); })
              .catch((e) => toast("error", "Update failed", errorMessage(e)))
              .finally(() => setBusy(false));
          }}
        >
          Save price
        </Button>
      </div>
    </div>
  );
}

/* ---------------- Audit ---------------- */

export function AdminAudit() {
  const { api, refreshTick } = useAdmin();
  const [search, setSearch] = useState("");
  const [actionFilter, setActionFilter] = useState("");
  const [sort, setSort] = useState("newest");
  const [page, setPage] = useState(1);
  const { data: allAudit, error, loading, reload } = useAsync(
    () => fetchAll((p) => api.adminAuditLogs({ page: p, page_size: 100 })),
    [refreshTick],
  );
  const actions = useMemo(() => [...new Set((allAudit ?? []).map((e) => e.action.split(".")[0]))].sort(), [allAudit]);
  const filteredAudit = useMemo(() => {
    const q = search.trim().toLowerCase();
    const rows = (allAudit ?? []).filter((e) =>
      (!actionFilter || e.action.startsWith(actionFilter)) &&
      (!q || [e.action, e.actor_email, e.detail, e.target_type].filter(Boolean).join(" ").toLowerCase().includes(q)));
    return rows.sort((a, b) => sort === "oldest"
      ? a.created_at.localeCompare(b.created_at) : b.created_at.localeCompare(a.created_at));
  }, [allAudit, search, actionFilter, sort]);
  const data = { items: filteredAudit.slice((page - 1) * 25, page * 25), total: filteredAudit.length, page, page_size: 25 };
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageTitle title="Audit log" sub="Immutable record of privileged operations. Only the list scrolls." />
      <div className="flex shrink-0 flex-wrap gap-2">
        <div className="relative min-w-56 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input className="mt-0 pl-9" type="search" aria-label="Search audit log" placeholder="Search action, actor or detail…" value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        </div>
        <Select className="mt-0 w-40" aria-label="Filter by action group" value={actionFilter} onChange={(e) => { setActionFilter(e.target.value); setPage(1); }}>
          <option value="">All actions</option>
          {actions.map((a) => <option key={a} value={a}>{a}.*</option>)}
        </Select>
        <Select className="mt-0 w-40" aria-label="Sort audit log" value={sort} onChange={(e) => setSort(e.target.value)}>
          <option value="newest">Newest first</option><option value="oldest">Oldest first</option>
        </Select>
        <Button onClick={() => downloadCsv("tetherlab-audit.csv", filteredAudit.map((e) => ({
          action: e.action, actor: e.actor_email ?? "system", target_type: e.target_type,
          target_id: e.target_id ?? "", detail: e.detail, created_at: e.created_at,
        })))}><Download size={14} /> Export CSV ({filteredAudit.length})</Button>
      </div>
      <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {loading && !allAudit ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-11" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "action", header: "Action", render: (e) => <span className="font-mono text-[12px]">{e.action}</span> },
                { key: "actor", header: "Actor", render: (e) => <span className="text-text-secondary">{e.actor_email ?? "system"}</span> },
                { key: "target", header: "Target", render: (e) => <span className="text-text-secondary">{auditTargetLabel(e.target_type)}{e.target_id ? ` · ${e.target_id.slice(0, 8)}…` : ""}</span> },
                { key: "detail", header: "Detail", render: (e) => <span className="text-text-secondary">{e.detail}</span> },
                { key: "date", header: "Date", render: (e) => <span className="text-text-secondary">{formatDate(e.created_at)}</span> },
              ]}
              rows={data?.items ?? []}
              rowKey={(e) => e.id}
              emptyTitle="No audit entries match"
              emptyBody="Privileged operations will be recorded here."
            />
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>
    </div>
  );
}
