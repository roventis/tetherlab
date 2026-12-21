import { useEffect, useState } from "react";
import {
  ArrowDown, ArrowUp, Coins, Copy, CreditCard, ExternalLink, Eye, Megaphone,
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

function StatusBadge({ status }: { status: string }) {
  const tone =
    ["active", "approved", "verified_paid", "completed"].includes(status)
      ? "accent"
      : ["pending", "awaiting_payment", "confirming"].includes(status)
        ? "warning"
        : ["suspended", "rejected", "expired", "failed"].includes(status)
          ? "danger"
          : "neutral";
  const label = status.replaceAll("_", " ");
  return <Badge tone={tone as never}>{label.charAt(0).toUpperCase() + label.slice(1)}</Badge>;
}

function NetworkBadge({ network }: { network: string }) {
  const tone = network === "trc20" ? "accent" : network === "erc20" ? "violet" : "warning";
  return <Badge tone={tone as never}>{network.toUpperCase()}</Badge>;
}

function PageTitle({ title, sub, action }: { title: string; sub: string; action?: React.ReactNode }) {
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

  if (loading && !data) {
    return (
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        {[0, 1, 2, 3, 4, 5, 6, 7].map((i) => <Skeleton key={i} className="h-[104px]" />)}
      </div>
    );
  }
  if (error || !data) return <Card><ErrorState message={error ?? "No data"} onRetry={reload} /></Card>;

  return (
    <div className="space-y-5">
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
    name: "", network: "trc20", amount: "1000", cost: "60",
    description: "", icon: "zap", active: true,
  });

  const { data, error, loading, reload } = useAsync(
    () => api.adminProducts({ search, page_size: 50 }),
    [search, refreshTick],
  );
  const items = data?.items ?? [];

  function openCreate() {
    setForm({ name: "", network: "trc20", amount: "1000", cost: "60", description: "", icon: "zap", active: true });
    setCreating(true);
  }
  function openEdit(p: Product) {
    setForm({
      name: p.name, network: p.network, amount: String(p.simulated_usdt_amount),
      cost: String(p.demo_credit_cost), description: p.description,
      icon: p.icon, active: p.active,
    });
    setEditing(p);
  }

  async function save() {
    setBusy(true);
    try {
      const body = {
        name: form.name.trim(),
        network: form.network as Product["network"],
        simulated_usdt_amount: Number(form.amount),
        demo_credit_cost: Number.parseInt(form.cost, 10),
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
    <div className="space-y-5">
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
              { key: "cost", header: "Credit cost", render: (p) => <span className="font-mono">{formatNumber(p.demo_credit_cost)}</span> },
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
            <Field label="Credit cost (fictional)">
              <Input type="number" min={0} aria-label="Credit cost (fictional)" value={form.cost}
                onChange={(e) => setForm({ ...form, cost: e.target.value })} />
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
  const [page, setPage] = useState(1);
  const [selected, setSelected] = useState<User | null>(null);
  const [adjustAmount, setAdjustAmount] = useState("500");
  const [adjustReason, setAdjustReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<User | null>(null);
  const [deleteConfirm, setDeleteConfirm] = useState("");
  const [deleting, setDeleting] = useState(false);

  const { data, error, loading, reload } = useAsync(
    () => api.adminUsers({ search, status: status || undefined, page, page_size: 15 }),
    [search, status, page, refreshTick],
  );
  const userDetail = useAsync(
    () => (selected ? api.adminUserDetail(selected.id) : Promise.resolve(null)),
    [selected?.id, refreshTick],
  );

  async function update(user: User, body: { status?: string; role?: string }) {
    try {
      await api.adminUpdateUser(user.id, body);
      toast("success", "User updated", user.email);
      refresh();
    } catch (e) {
      toast("error", "Update failed", errorMessage(e));
    }
  }

  async function deleteUser() {
    if (!deleteTarget || deleteConfirm.trim().toLowerCase() !== deleteTarget.email.toLowerCase()) return;
    setDeleting(true);
    try {
      await api.adminDeleteUser(deleteTarget.id);
      toast("success", "User deleted", deleteTarget.email);
      if (selected?.id === deleteTarget.id) setSelected(null);
      setDeleteTarget(null);
      setDeleteConfirm("");
      refresh();
      reload();
    } catch (e) {
      toast("error", "Delete failed", errorMessage(e));
    } finally {
      setDeleting(false);
    }
  }

  async function adjust() {
    if (!selected) return;
    const amount = Number.parseInt(adjustAmount, 10);
    if (!Number.isFinite(amount) || amount === 0) {
      toast("error", "Invalid amount", "Use a non-zero signed amount, e.g. 500 or -200.");
      return;
    }
    setBusy(true);
    try {
      const res = await api.adminAdjustCredits(selected.id, amount, adjustReason.trim(), newIdempotencyKey());
      toast("success", "Credits adjusted",
        `New balance: ${formatDemoCredits(res.wallet.demo_credit_balance)} (fictional).`);
      setAdjustReason("");
      refresh();
    } catch (e) {
      toast("error", "Adjustment failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-5">
      <PageTitle title="Users" sub="Search, suspend, reactivate, manage roles, or delete plain user accounts (admin accounts cannot be deleted). RBAC is enforced by the API, not by hiding buttons." />
      <div className="flex flex-wrap gap-3">
        <div className="relative min-w-56 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input className="mt-0 pl-9" type="search" aria-label="Search users" placeholder="Search name, email or role…" value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        </div>
        <Select className="mt-0 w-44" aria-label="Filter users by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
          <option value="">All statuses</option>
          <option value="active">Active</option>
          <option value="suspended">Suspended</option>
        </Select>
      </div>
      <Card>
        {loading && !data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "user", header: "User", render: (u) => (
                  <span>
                    <span className="font-medium">{u.full_name}</span>
                    <span className="block text-xs text-text-secondary">{u.email}</span>
                  </span>
                ) },
                { key: "role", header: "Role", render: (u) => (
                  <Select
                    className="mt-0 w-36 py-1.5"
                    value={u.role}
                    disabled={u.id === me?.id || me?.role !== "super_admin"}
                    onChange={(e) => void update(u, { role: e.target.value })}
                    aria-label={`Role for ${u.email}`}
                  >
                    <option value="user">User</option>
                    <option value="admin">Admin</option>
                    <option value="super_admin">Super admin</option>
                  </Select>
                ) },
                { key: "tier", header: "Plan", render: (u) => <Badge tone={u.subscription_tier === "pro" ? "accent" : "neutral"}>{u.subscription_tier === "pro" ? "Pro" : "Free"}</Badge> },
                { key: "status", header: "Status", render: (u) => <StatusBadge status={u.status} /> },
                { key: "created", header: "Created", render: (u) => <span className="text-text-secondary">{formatDate(u.created_at)}</span> },
                { key: "actions", header: "", render: (u) => (
                  <span className="flex gap-1.5">
                    <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`View details for ${u.email}`} onClick={() => setSelected(u)}>
                      Detail
                    </Button>
                    {u.id !== me?.id && (
                      u.status === "active" ? (
                        <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Suspend ${u.email}`}
                          onClick={() => void update(u, { status: "suspended" })}>Suspend</Button>
                      ) : (
                        <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`Reactivate ${u.email}`}
                          onClick={() => void update(u, { status: "active" })}>Reactivate</Button>
                      )
                    )}
                    {/* Plain user accounts only — admin/super-admin rows
                        never show Delete (API also rejects with 403). */}
                    {u.role === "user" && u.id !== me?.id && (
                      <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Delete user ${u.email}`}
                        onClick={() => { setDeleteTarget(u); setDeleteConfirm(""); }}>
                        <Trash2 size={13} /> Delete
                      </Button>
                    )}
                  </span>
                ) },
              ]}
              rows={data?.items ?? []}
              rowKey={(u) => u.id}
              emptyTitle="No users match"
              emptyBody="Try a different search."
            />
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>

      {deleteTarget && (
        <Modal title="Delete user permanently?" subtitle={`${deleteTarget.full_name} · ${deleteTarget.email}`}
          onClose={() => { if (!deleting) { setDeleteTarget(null); setDeleteConfirm(""); } }}>
          <div className="space-y-4">
            <p className="text-sm leading-relaxed text-text-secondary">
              This permanently deletes <strong className="text-text-primary">{deleteTarget.full_name}</strong> ({deleteTarget.email})
              and all their data: sessions, wallet and fictional credits, ledger,
              runs, credit requests, notifications and invoices. This cannot be undone.
              Admin and super-admin accounts cannot be deleted.
            </p>
            <Field label={`Type the user's email to confirm`}>
              <Input type="email" aria-label="Type the user's email to confirm deletion"
                placeholder={deleteTarget.email} value={deleteConfirm} autoComplete="off"
                onChange={(e) => setDeleteConfirm(e.target.value)} />
            </Field>
            <div className="flex justify-end gap-2">
              <Button onClick={() => { setDeleteTarget(null); setDeleteConfirm(""); }} disabled={deleting}>Cancel</Button>
              <Button variant="danger" loading={deleting}
                disabled={deleteConfirm.trim().toLowerCase() !== deleteTarget.email.toLowerCase()}
                onClick={() => void deleteUser()}>
                <Trash2 size={14} /> Delete user
              </Button>
            </div>
          </div>
        </Modal>
      )}

      {selected && (
        <Drawer title={selected.full_name} subtitle={selected.email} onClose={() => setSelected(null)}>
          <div className="space-y-5">
            <div className="flex flex-wrap gap-2">
              <StatusBadge status={selected.status} />
              <Badge tone="violet">{selected.role.replaceAll("_", " ")}</Badge>
              <Badge tone={selected.subscription_tier === "pro" ? "accent" : "neutral"}>
                {selected.subscription_tier === "pro" ? "Pro" : "Free"} plan
              </Badge>
              <Badge tone={selected.email_verified ? "accent" : "warning"}>
                {selected.email_verified ? "Email verified" : "Email not verified"}
              </Badge>
            </div>
            <dl className="space-y-2 text-[13px]">
              {[
                ["Name", selected.full_name],
                ["Email", selected.email],
                ["Role", selected.role.replaceAll("_", " ")],
                ["Status", selected.status],
                ["Plan", selected.subscription_tier === "pro"
                  ? `Pro${selected.subscription_expires_at ? ` until ${formatDate(selected.subscription_expires_at)}` : ""}`
                  : "Free"],
                ["Credits balance (fictional)", userDetail.data ? formatDemoCredits(userDetail.data.demo_credit_balance) : "…"],
                ["User ID", selected.id],
                ["Auth provider", selected.auth_provider],
                ["Email verified", selected.email_verified ? "Yes" : "No"],
                ["Created", formatDate(selected.created_at)],
                ["Last login", selected.last_login_at ? formatDate(selected.last_login_at) : "—"],
                ["Last activity", userDetail.data?.last_activity_at ? formatDate(userDetail.data.last_activity_at) : "—"],
              ].map(([k, v]) => (
                <div key={k} className="flex justify-between gap-4 border-b border-border pb-2">
                  <dt className="text-text-secondary">{k}</dt>
                  <dd className="font-mono text-right text-[12px] break-all">{v}</dd>
                </div>
              ))}
            </dl>

            <div>
              <h4 className="mb-2 text-sm font-semibold">Activity summary</h4>
              {userDetail.error ? (
                <p className="text-[13px] text-text-secondary">{userDetail.error}</p>
              ) : (
                <div className="grid grid-cols-2 gap-2 text-[13px]">
                  {([
                    ["Runs / transactions", userDetail.data?.counts.runs],
                    ["Ledger entries", userDetail.data?.counts.ledger_entries],
                    ["Credit requests", userDetail.data?.counts.credit_requests],
                    ["Pending credit requests", userDetail.data?.counts.pending_credit_requests],
                    ["Payment invoices", userDetail.data?.counts.invoices],
                    ["Paid invoices", userDetail.data?.counts.paid_invoices],
                    ["Notifications", userDetail.data?.counts.notifications],
                    ["Unread notifications", userDetail.data?.counts.unread_notifications],
                    ["Testnet records", userDetail.data?.counts.testnet_records],
                    ["Active sessions", userDetail.data?.counts.active_sessions],
                  ] as Array<[string, number | undefined]>).map(([label, value]) => (
                    <div key={label} className="rounded-lg border border-border px-3 py-2">
                      <span className="block text-text-secondary">{label}</span>
                      <span className="font-mono font-semibold">{value ?? "…"}</span>
                    </div>
                  ))}
                </div>
              )}
              <p className="mt-2 text-[12px] text-text-secondary">
                Passwords are stored hashed and can never be shown.
              </p>
            </div>

            <div className="rounded-lg border border-border bg-background p-4">
              <h4 className="text-sm font-semibold">Adjust credits</h4>
              <p className="mt-0.5 text-[12px] text-text-secondary">
                Fictional credits only. Every adjustment needs a reason and is
                written to the immutable ledger + audit log.
              </p>
              <div className="mt-3 space-y-3">
                <Field label="Signed amount (e.g. 500 or -200)">
                  <Input type="number" aria-label="Signed credit adjustment amount" value={adjustAmount}
                    onChange={(e) => setAdjustAmount(e.target.value)} />
                </Field>
                <Field label="Reason (audit log)">
                  <Input type="text" aria-label="Credit adjustment reason" placeholder="Why is this adjustment being made?" value={adjustReason}
                    onChange={(e) => setAdjustReason(e.target.value)} />
                </Field>
                <Button variant="primary" className="w-full" loading={busy}
                  disabled={me?.role !== "super_admin"}
                  title={me?.role !== "super_admin" ? "Requires super_admin role" : undefined}
                  onClick={() => void adjust()}>
                  Apply adjustment
                </Button>
                {me?.role !== "super_admin" && (
                  <p className="text-[12px] text-text-secondary">Credit adjustments require the super_admin role (enforced by the API).</p>
                )}
              </div>
            </div>

            <ActivityList title="Transfers / transactions (latest 20)" rows={(userDetail.data?.recent.runs ?? []).map((r) => ({
              id: r.id,
              main: `${r.reference} · ${r.product_name} · ${formatSimulatedUsdt(r.simulated_usdt_amount)} USDT (fictional)`,
              sub: `${r.network.toUpperCase()} · ${r.status} · ${formatDemoCredits(r.demo_credits_spent)} credits spent · ${formatDate(r.created_at)}`,
            }))} />
            <ActivityList title="Credits / deposits history (latest 20)" rows={(userDetail.data?.recent.ledger ?? []).map((e) => ({
              id: e.id,
              main: `${e.amount > 0 ? "+" : ""}${formatDemoCredits(e.amount)} credits · balance ${formatDemoCredits(e.balance_after)}`,
              sub: `${e.entry_type.replaceAll("_", " ")} · ${e.reason} · ${formatDate(e.created_at)}`,
            }))} />
            <ActivityList title="Payments / invoices (latest 20)" rows={(userDetail.data?.recent.invoices ?? []).map((i) => ({
              id: i.id,
              main: `${i.reference} · ${i.plan_name} · ${i.amount} ${i.currency}`,
              sub: `${i.network.toUpperCase()} · ${i.status.replaceAll("_", " ")} · ${formatDate(i.created_at)}${i.paid_at ? ` · paid ${formatDate(i.paid_at)}` : ""}`,
            }))} />
            <ActivityList title="Credit requests (latest 20)" rows={(userDetail.data?.recent.credit_requests ?? []).map((r) => ({
              id: r.id,
              main: `${formatDemoCredits(r.amount)} credits · ${r.status}`,
              sub: `${r.reason}${r.review_note ? ` · review: ${r.review_note}` : ""} · ${formatDate(r.created_at)}`,
            }))} />
            <ActivityList title="Notifications (latest 20)" rows={(userDetail.data?.recent.notifications ?? []).map((n) => ({
              id: n.id,
              main: `${n.title}${n.read ? "" : " (unread)"}`,
              sub: `${n.body} · ${formatDate(n.created_at)}`,
            }))} />
            <ActivityList title="Testnet records (latest 20)" rows={(userDetail.data?.recent.testnet_records ?? []).map((r) => ({
              id: r.id,
              main: `${r.network.toUpperCase()} · ${r.status.replaceAll("_", " ")}`,
              sub: `${r.note} · ${formatDate(r.created_at)}`,
            }))} />
            <p className="text-[12px] text-text-secondary">
              Support/docs activity is not stored, so none is shown. Lists show the latest 20; totals are in Activity summary.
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
  const [page, setPage] = useState(1);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [selected, setSelected] = useState<CreditRequest | null>(null);
  const [confirmApprove, setConfirmApprove] = useState<CreditRequest | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const { data, error, loading, reload } = useAsync(
    () => api.adminCreditRequests({ status: status || undefined, page, page_size: 15 }),
    [status, page, refreshTick],
  );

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
    <div className="space-y-5">
      <PageTitle title="Credit requests" sub="Credit purchases at 1 USDT = 1 credit. Approval writes an immutable ledger entry and grants the credits." />
      <p className="rounded-md border border-warning/50 bg-surface px-4 py-3 text-sm font-medium text-warning">
        {PAYMENT_WARNING}
      </p>
      <Select className="mt-0 w-48" aria-label="Filter credit requests by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
        <option value="">All statuses</option>
        <option value="pending">Pending</option>
        <option value="approved">Approved</option>
        <option value="rejected">Rejected</option>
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
    <div className="space-y-5">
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

export function AdminContent() {
  const { api, refreshTick, refresh } = useAdmin();
  const toast = useToast();
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [editing, setEditing] = useState<Announcement | null>(null);
  const [busy, setBusy] = useState(false);
  const { data, error, reload } = useAsync(() => api.adminAnnouncements(), [refreshTick]);

  async function publish() {
    setBusy(true);
    try {
      if (editing) {
        await api.adminUpdateAnnouncement(editing.id, { title: title.trim(), body: body.trim() });
        toast("success", "Announcement updated");
      } else {
        await api.adminCreateAnnouncement(title.trim(), body.trim());
        toast("success", "Announcement published", "Delivered to every user's notification center.");
      }
      setTitle("");
      setBody("");
      setEditing(null);
      refresh();
    } catch (e) {
      toast("error", "Publish failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-5">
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
            <div className="flex gap-2">
              <Button variant="primary" loading={busy} onClick={() => void publish()}>
                <Megaphone size={15} /> {editing ? "Save changes" : "Publish announcement"}
              </Button>
              {editing && (
                <Button onClick={() => { setEditing(null); setTitle(""); setBody(""); }}>Cancel</Button>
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
                  </span>
                ) },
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
                      onClick={() => { setEditing(a); setTitle(a.title); setBody(a.body); }}>Edit</Button>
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
    <div className="space-y-5">
      <PageTitle title="System configuration" sub="Remote control of the desktop application — no new release required." />
      {!isSuperAdmin && <SuperAdminNote />}
      <div className="grid gap-5 xl:grid-cols-2">
        <div className="space-y-5">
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

        <div className="space-y-5">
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
  const [page, setPage] = useState(1);
  const { data, error, loading, reload } = useAsync(
    () => api.adminAuditLogs({ search, page, page_size: 20 }),
    [search, page, refreshTick],
  );
  return (
    <div className="space-y-5">
      <PageTitle title="Audit log" sub="Immutable record of privileged operations, newest first." />
      <div className="relative max-w-md">
        <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
        <Input className="mt-0 pl-9" type="search" aria-label="Search audit log" placeholder="Search action, actor or detail…" value={search}
          onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
      </div>
      <Card>
        {loading && !data ? (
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
