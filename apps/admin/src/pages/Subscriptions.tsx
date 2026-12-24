import { useMemo, useState } from "react";
import { CalendarPlus, Check, Download, Pencil, Plus, Search, Star, Trash2, UserPlus, XCircle } from "lucide-react";
import { formatDate, formatNumber } from "@tetherlab/shared";
import {
  Badge, Button, Card, ConfirmDialog, DataTable, EmptyState,
  ErrorState, Field, Input, Modal, Select, Skeleton, Textarea, Toggle, useToast,
} from "../components/ui";
import { errorMessage, useAdmin, useAsync } from "../lib/core";
import {
  asBool, extraApi, featuresList,
  type PlanBody, type SubscriptionPlanRow, type UserSubscriptionRow,
} from "../lib/extraApi";
import { PageTitle, StatusBadge, dash, downloadCsv } from "./Admin";

const EMPTY_FORM = {
  name: "", tier: "pro", price_usdt: "10", price_credits: "10",
  duration_days: "30", credits_included: "0", sort_order: "0",
  description: "", features: "", popular: false, active: true,
};
type PlanForm = typeof EMPTY_FORM;

function planToForm(p: SubscriptionPlanRow): PlanForm {
  return {
    name: p.name, tier: p.tier ?? "pro",
    price_usdt: String(p.price_usdt ?? p.price_amount ?? 0),
    price_credits: String(p.price_credits ?? 0),
    duration_days: String(p.duration_days ?? 30),
    credits_included: String(p.credits_included ?? 0),
    sort_order: String(p.sort_order ?? 0),
    description: p.description ?? "",
    features: featuresList(p.features).join("\n"),
    popular: asBool(p.popular), active: asBool(p.active),
  };
}

export function AdminSubscriptions() {
  const { api, refreshTick } = useAdmin();
  const toast = useToast();
  const [editing, setEditing] = useState<SubscriptionPlanRow | null>(null);
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<SubscriptionPlanRow | null>(null);
  const [form, setForm] = useState<PlanForm>(EMPTY_FORM);
  const [busy, setBusy] = useState(false);

  const [search, setSearch] = useState("");
  const [status, setStatus] = useState("");
  const [planFilter, setPlanFilter] = useState("");
  const [assignOpen, setAssignOpen] = useState(false);
  const [assignUserQ, setAssignUserQ] = useState("");
  const [assignUserId, setAssignUserId] = useState("");
  const [assignPlanId, setAssignPlanId] = useState("");
  const [extending, setExtending] = useState<UserSubscriptionRow | null>(null);
  const [extendDays, setExtendDays] = useState("30");
  const [cancelling, setCancelling] = useState<UserSubscriptionRow | null>(null);

  const plans = useAsync(() => extraApi.plans(api), [refreshTick]);
  const subs = useAsync(() => extraApi.subscriptions(api), [refreshTick]);
  const assignUsers = useAsync(
    () => (assignOpen
      ? api.adminUsers({ search: assignUserQ.trim() || undefined, page_size: 10 })
      : Promise.resolve(null)),
    [assignOpen, assignUserQ],
  );

  const planRows = useMemo(
    () => [...(plans.data ?? [])].sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0)),
    [plans.data],
  );
  const subRows = subs.data ?? [];
  const statuses = useMemo(() => [...new Set(subRows.map((s) => s.status).filter(Boolean))].sort(), [subRows]);
  const filteredSubs = useMemo(() => {
    const q = search.trim().toLowerCase();
    return subRows.filter((s) =>
      (!status || s.status === status) &&
      (!planFilter || s.plan_id === planFilter) &&
      (!q || [s.user_name, s.user_email, s.plan_name, s.source, s.status]
        .filter(Boolean).join(" ").toLowerCase().includes(q)));
  }, [subRows, search, status, planFilter]);

  const activeSubs = subRows.filter((s) => s.status === "active").length;
  const expiringSoon = subRows.filter((s) => {
    if (s.status !== "active" || !s.expires_at) return false;
    const ms = new Date(s.expires_at).getTime() - Date.now();
    return ms >= 0 && ms <= 7 * 86400000;
  }).length;
  const creditsPaid = subRows.reduce((n, s) => n + (s.credits_paid ?? 0), 0);

  function openCreate() { setForm(EMPTY_FORM); setCreating(true); }
  function openEdit(p: SubscriptionPlanRow) { setForm(planToForm(p)); setEditing(p); }
  function closeForm() { setCreating(false); setEditing(null); }

  async function savePlan() {
    const duration = Number.parseInt(form.duration_days, 10);
    const priceUsdt = Number(form.price_usdt);
    const priceCredits = Number(form.price_credits);
    if (!form.name.trim()) { toast("error", "Plan name is required"); return; }
    if (!Number.isFinite(duration) || duration <= 0) { toast("error", "Duration must be at least 1 day"); return; }
    if (!Number.isFinite(priceUsdt) || priceUsdt < 0 || !Number.isFinite(priceCredits) || priceCredits < 0) {
      toast("error", "Prices cannot be negative"); return;
    }
    const body: PlanBody = {
      name: form.name.trim(), tier: form.tier, duration_days: duration,
      price_amount: String(priceUsdt), price_currency: "USDT",
      price_usdt: priceUsdt, price_credits: priceCredits,
      credits_included: Math.max(0, Number.parseInt(form.credits_included, 10) || 0),
      features: form.features.split(/\r?\n/).map((s) => s.trim()).filter(Boolean),
      description: form.description.trim(),
      popular: form.popular, active: form.active,
      sort_order: Number.parseInt(form.sort_order, 10) || 0,
    };
    setBusy(true);
    try {
      if (editing) await extraApi.updatePlan(api, editing.id, body);
      else await extraApi.createPlan(api, body);
      toast("success", editing ? "Plan updated" : "Plan created", body.name);
      closeForm(); plans.reload();
    } catch (e) { toast("error", "Save failed", errorMessage(e)); }
    finally { setBusy(false); }
  }

  async function togglePlan(p: SubscriptionPlanRow, patch: Partial<PlanBody>, label: string) {
    try {
      await extraApi.updatePlan(api, p.id, patch);
      toast("success", label, p.name); plans.reload();
    } catch (e) { toast("error", "Update failed", errorMessage(e)); }
  }

  async function assign() {
    if (!assignUserId) { toast("error", "Pick a user first"); return; }
    if (!assignPlanId) { toast("error", "Pick a plan first"); return; }
    setBusy(true);
    try {
      await extraApi.assignSubscription(api, assignUserId, assignPlanId);
      toast("success", "Subscription assigned");
      setAssignOpen(false); setAssignUserId(""); setAssignUserQ("");
      subs.reload();
    } catch (e) { toast("error", "Assign failed", errorMessage(e)); }
    finally { setBusy(false); }
  }

  async function extend() {
    if (!extending) return;
    const days = Number.parseInt(extendDays, 10);
    if (!Number.isFinite(days) || days <= 0) { toast("error", "Enter days greater than 0"); return; }
    setBusy(true);
    try {
      await extraApi.extendSubscription(api, extending.id, days);
      toast("success", `Extended by ${days} day(s)`, extending.user_email ?? extending.id);
      setExtending(null); subs.reload();
    } catch (e) { toast("error", "Extend failed", errorMessage(e)); }
    finally { setBusy(false); }
  }

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="shrink-0">
        <PageTitle
          title="Subscriptions"
          sub="Plans sold for USDT / credits (1 USDT = 1 credit), and every user's subscription. Page stays fixed — plan cards and the list scroll internally."
          action={<>
            <Button onClick={() => { setAssignPlanId(planRows.find((p) => asBool(p.active))?.id ?? ""); setAssignOpen(true); }}>
              <UserPlus size={14} /> Assign subscription
            </Button>
            <Button variant="primary" onClick={openCreate}><Plus size={15} /> New plan</Button>
          </>}
        />
        <div className="mt-3 flex flex-wrap gap-2">
          <Badge tone="accent">{planRows.filter((p) => asBool(p.active)).length} active plan(s)</Badge>
          <Badge tone="violet">{activeSubs} active subscription(s)</Badge>
          <Badge tone={expiringSoon ? "warning" : "neutral"}>{expiringSoon} expiring in 7 days</Badge>
          <Badge tone="neutral">{formatNumber(creditsPaid)} credits paid (total)</Badge>
        </div>
      </div>

      {/* ---- Plans ---- */}
      <section aria-label="Subscription plans" className="shrink-0">
        <h3 className="mb-2 font-display text-base font-semibold">Plans</h3>
        {plans.loading && !plans.data ? (
          <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
            {[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-44" />)}
          </div>
        ) : plans.error ? (
          <Card><ErrorState message={plans.error} onRetry={plans.reload} /></Card>
        ) : planRows.length === 0 ? (
          <Card><EmptyState title="No plans yet" body="Create the first subscription plan with New plan." /></Card>
        ) : (
          <div className="admin-scroll grid max-h-[300px] gap-3 pr-1 sm:grid-cols-2 xl:grid-cols-4">
            {planRows.map((p) => {
              const feats = featuresList(p.features);
              const active = asBool(p.active);
              return (
                <Card key={p.id} className={`flex flex-col p-4 ${active ? "" : "opacity-60"}`}>
                  <div className="flex items-start justify-between gap-2">
                    <h4 className="font-display text-base font-bold">{p.name}</h4>
                    <span className="flex shrink-0 gap-1">
                      {asBool(p.popular) && <Badge tone="warning"><Star size={11} /> Popular</Badge>}
                      <Badge tone={active ? "accent" : "danger"}>{active ? "Active" : "Disabled"}</Badge>
                    </span>
                  </div>
                  <p className="mt-1 font-mono text-lg font-bold whitespace-nowrap">
                    {dash(p.price_usdt ?? p.price_amount)} USDT
                    <span className="block text-xs font-normal text-text-secondary">{dash(p.price_credits)} credits · {p.duration_days} days</span>
                  </p>
                  {p.description && <p className="mt-1 line-clamp-2 text-xs text-text-secondary">{p.description}</p>}
                  <ul className="mt-2 flex-1 space-y-1 text-xs text-text-secondary">
                    {(p.credits_included ?? 0) > 0 && (
                      <li className="flex gap-1.5"><Check size={12} className="mt-0.5 shrink-0 text-success" />{formatNumber(p.credits_included ?? 0)} credits included</li>
                    )}
                    {feats.slice(0, 4).map((f) => (
                      <li key={f} className="flex gap-1.5"><Check size={12} className="mt-0.5 shrink-0 text-success" />{f}</li>
                    ))}
                    {feats.length > 4 && <li className="pl-4">+{feats.length - 4} more</li>}
                    {feats.length === 0 && !(p.credits_included) && <li>No features listed.</li>}
                  </ul>
                  <div className="mt-3 flex items-center gap-1.5 border-t border-border pt-3">
                    <span className="mr-auto font-mono text-[11px] whitespace-nowrap text-text-secondary">#{p.sort_order ?? 0}{p.tier ? ` · ${p.tier}` : ""}</span>
                    <Toggle label={`${active ? "Disable" : "Enable"} plan ${p.name}`} checked={active}
                      onChange={(v) => void togglePlan(p, { active: v }, v ? "Plan enabled" : "Plan disabled")} />
                    <Button variant="outline" className="px-2.5 py-1 text-xs" aria-label={`Edit plan ${p.name}`} onClick={() => openEdit(p)}>
                      <Pencil size={12} /> Edit
                    </Button>
                    <Button variant="danger" className="px-2.5 py-1 text-xs" aria-label={`Delete plan ${p.name}`} onClick={() => setDeleting(p)}>
                      <Trash2 size={12} />
                    </Button>
                  </div>
                </Card>
              );
            })}
          </div>
        )}
      </section>

      {/* ---- User subscriptions ---- */}
      <section aria-label="User subscriptions" className="flex min-h-0 flex-1 flex-col">
        <div className="mb-2 flex shrink-0 flex-wrap items-center gap-2">
          <h3 className="mr-auto font-display text-base font-semibold">User subscriptions ({filteredSubs.length})</h3>
          <div className="relative min-w-52">
            <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
            <Input className="mt-0 pl-9" type="search" aria-label="Search subscriptions"
              placeholder="Search user, email, plan…" value={search}
              onChange={(e) => setSearch(e.target.value)} />
          </div>
          <Select className="mt-0 w-36" aria-label="Filter by status" value={status} onChange={(e) => setStatus(e.target.value)}>
            <option value="">All statuses</option>
            {statuses.map((s) => <option key={s} value={s}>{s.replaceAll("_", " ")}</option>)}
          </Select>
          <Select className="mt-0 w-40" aria-label="Filter by plan" value={planFilter} onChange={(e) => setPlanFilter(e.target.value)}>
            <option value="">All plans</option>
            {planRows.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </Select>
          <Button onClick={() => downloadCsv("tetherlab-subscriptions.csv", filteredSubs.map((s) => ({
            id: s.id, user_name: s.user_name ?? "", user_email: s.user_email ?? "",
            plan: s.plan_name ?? s.plan_id, status: s.status, source: s.source ?? "",
            credits_paid: s.credits_paid ?? "", started_at: s.started_at ?? "", expires_at: s.expires_at ?? "",
          })))}>
            <Download size={14} /> Export CSV
          </Button>
        </div>
        <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {subs.loading && !subs.data ? (
            <div className="space-y-2 px-5 py-4">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
          ) : subs.error ? (
            <ErrorState message={subs.error} onRetry={subs.reload} />
          ) : (
            <DataTable
              columns={[
                { key: "user", header: "User", render: (s) => (
                  <span><span className="font-medium">{dash(s.user_name)}</span>
                    <span className="block text-xs text-text-secondary">{dash(s.user_email)}</span></span>
                ) },
                { key: "plan", header: "Plan", render: (s) => <Badge tone="violet">{dash(s.plan_name ?? s.plan_id)}</Badge> },
                { key: "status", header: "Status", render: (s) => <StatusBadge status={s.status} /> },
                { key: "source", header: "Source", render: (s) => <span className="text-text-secondary">{dash(s.source)}</span> },
                { key: "credits", header: "Credits paid", render: (s) => <span className="font-mono">{s.credits_paid ?? "—"}</span> },
                { key: "started", header: "Started", render: (s) => <span className="text-text-secondary">{s.started_at ? formatDate(s.started_at) : "—"}</span> },
                { key: "expires", header: "Expires", render: (s) => <span className="text-text-secondary">{s.expires_at ? formatDate(s.expires_at) : "—"}</span> },
                { key: "actions", header: "", render: (s) => (
                  <span className="flex gap-1.5">
                    <Button variant="outline" className="px-2.5 py-1 text-xs" onClick={() => { setExtending(s); setExtendDays("30"); }}>
                      <CalendarPlus size={12} /> Extend
                    </Button>
                    {!["cancelled", "canceled", "expired"].includes(s.status) && (
                      <Button variant="danger" className="px-2.5 py-1 text-xs" onClick={() => setCancelling(s)}>
                        <XCircle size={12} /> Cancel
                      </Button>
                    )}
                  </span>
                ) },
              ]}
              rows={filteredSubs}
              rowKey={(s) => s.id}
              emptyTitle="No subscriptions"
              emptyBody="No user subscriptions match. Assign one with Assign subscription."
            />
          )}
        </Card>
      </section>

      {/* ---- Plan create / edit ---- */}
      {(creating || editing) && (
        <Modal title={editing ? `Edit plan — ${editing.name}` : "Create subscription plan"}
          subtitle="Price in USDT and credits (1 USDT = 1 credit). Features: one per line."
          onClose={closeForm} wide>
          <form onSubmit={(e) => { e.preventDefault(); void savePlan(); }}>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field label="Plan name">
                <Input required aria-label="Plan name" placeholder="Pro Monthly" value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })} />
              </Field>
              <Field label="Tier">
                <Select aria-label="Tier" value={form.tier} onChange={(e) => setForm({ ...form, tier: e.target.value })}>
                  <option value="pro">pro</option><option value="free">free</option>
                </Select>
              </Field>
              <Field label="Price (USDT)">
                <Input type="number" min={0} step="0.01" aria-label="Price in USDT" value={form.price_usdt}
                  onChange={(e) => setForm({ ...form, price_usdt: e.target.value })} />
              </Field>
              <Field label="Price (credits)">
                <Input type="number" min={0} step="1" aria-label="Price in credits" value={form.price_credits}
                  onChange={(e) => setForm({ ...form, price_credits: e.target.value })} />
              </Field>
              <Field label="Duration (days)">
                <Input type="number" min={1} step="1" aria-label="Duration in days" value={form.duration_days}
                  onChange={(e) => setForm({ ...form, duration_days: e.target.value })} />
              </Field>
              <Field label="Credits included">
                <Input type="number" min={0} step="1" aria-label="Credits included" value={form.credits_included}
                  onChange={(e) => setForm({ ...form, credits_included: e.target.value })} />
              </Field>
              <Field label="Sort order">
                <Input type="number" step="1" aria-label="Sort order" value={form.sort_order}
                  onChange={(e) => setForm({ ...form, sort_order: e.target.value })} />
              </Field>
              <div className="flex items-end justify-between gap-4 pb-1">
                <span className="flex items-center gap-2 text-[12px] font-medium text-text-secondary">
                  Popular badge
                  <Toggle label="Popular badge" checked={form.popular} onChange={(v) => setForm({ ...form, popular: v })} />
                </span>
                <span className="flex items-center gap-2 text-[12px] font-medium text-text-secondary">
                  Active
                  <Toggle label="Plan active" checked={form.active} onChange={(v) => setForm({ ...form, active: v })} />
                </span>
              </div>
              <div className="sm:col-span-2">
                <Field label="Description">
                  <Input aria-label="Description" placeholder="Short line shown on the plan card" value={form.description}
                    onChange={(e) => setForm({ ...form, description: e.target.value })} />
                </Field>
              </div>
              <div className="sm:col-span-2">
                <Field label="Features (one per line)">
                  <Textarea aria-label="Features, one per line" rows={4}
                    placeholder={"All software features\nPriority support\n500 credits included"}
                    value={form.features} onChange={(e) => setForm({ ...form, features: e.target.value })} />
                </Field>
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <Button onClick={closeForm}>Cancel</Button>
              <Button variant="primary" type="submit" loading={busy}>
                {editing ? "Save changes" : "Create plan"}
              </Button>
            </div>
          </form>
        </Modal>
      )}

      {deleting && (
        <ConfirmDialog title="Delete plan?"
          body={`"${deleting.name}" will be deleted. Existing user subscriptions keep their record. To stop new sales only, disable the plan instead.`}
          confirmLabel="Delete plan" danger loading={busy}
          onClose={() => setDeleting(null)}
          onConfirm={() => {
            setBusy(true);
            extraApi.deletePlan(api, deleting.id)
              .then(() => { toast("success", "Plan deleted", deleting.name); setDeleting(null); plans.reload(); })
              .catch((e) => toast("error", "Delete failed", errorMessage(e)))
              .finally(() => setBusy(false));
          }} />
      )}

      {/* ---- Assign ---- */}
      {assignOpen && (
        <Modal title="Assign subscription" subtitle="Give a user a plan directly (admin grant)." onClose={() => setAssignOpen(false)} wide>
          <Field label="Search user">
            <Input type="search" aria-label="Search user to assign" placeholder="Name or email…"
              value={assignUserQ} onChange={(e) => setAssignUserQ(e.target.value)} />
          </Field>
          <ul className="admin-scroll mt-3 max-h-52 space-y-1" aria-label="Matching users">
            {(assignUsers.data?.items ?? []).map((u) => (
              <li key={u.id}>
                <button type="button" aria-pressed={assignUserId === u.id}
                  className={`w-full rounded-md border px-3 py-2 text-left ${assignUserId === u.id ? "border-accent bg-surface-elevated" : "border-transparent hover:bg-surface-elevated"}`}
                  onClick={() => setAssignUserId(u.id)}>
                  <span className="block text-sm font-medium">{u.full_name}</span>
                  <span className="block text-xs text-text-secondary">{u.email} · {u.subscription_tier}</span>
                </button>
              </li>
            ))}
            {assignUsers.loading && <li className="px-3 py-3 text-sm text-text-secondary">Searching…</li>}
            {!assignUsers.loading && (assignUsers.data?.items ?? []).length === 0 && (
              <li className="px-3 py-3 text-sm text-text-secondary">No users match.</li>
            )}
          </ul>
          <div className="mt-4">
            <Field label="Plan">
              <Select aria-label="Plan to assign" value={assignPlanId} onChange={(e) => setAssignPlanId(e.target.value)}>
                <option value="">Choose a plan…</option>
                {planRows.map((p) => (
                  <option key={p.id} value={p.id} disabled={!asBool(p.active)}>
                    {p.name} — {dash(p.price_usdt ?? p.price_amount)} USDT / {p.duration_days} days{asBool(p.active) ? "" : " (disabled)"}
                  </option>
                ))}
              </Select>
            </Field>
          </div>
          <div className="mt-5 flex justify-end gap-2">
            <Button onClick={() => setAssignOpen(false)}>Cancel</Button>
            <Button variant="primary" loading={busy} disabled={!assignUserId || !assignPlanId} onClick={() => void assign()}>
              Assign subscription
            </Button>
          </div>
        </Modal>
      )}

      {/* ---- Extend ---- */}
      {extending && (
        <Modal title="Extend subscription"
          subtitle={`${dash(extending.user_name)} · ${dash(extending.plan_name)} · expires ${extending.expires_at ? formatDate(extending.expires_at) : "—"}`}
          onClose={() => setExtending(null)}>
          <Field label="Add days">
            <Input type="number" min={1} step="1" aria-label="Days to add" value={extendDays}
              onChange={(e) => setExtendDays(e.target.value)} />
          </Field>
          <div className="mt-3 flex gap-2">
            {[7, 30, 90, 365].map((d) => (
              <Button key={d} variant="outline" className="px-2.5 py-1 text-xs" onClick={() => setExtendDays(String(d))}>+{d} days</Button>
            ))}
          </div>
          <div className="mt-5 flex justify-end gap-2">
            <Button onClick={() => setExtending(null)}>Cancel</Button>
            <Button variant="primary" loading={busy} onClick={() => void extend()}>Extend</Button>
          </div>
        </Modal>
      )}

      {cancelling && (
        <ConfirmDialog title="Cancel subscription?"
          body={`${dash(cancelling.user_email)}'s ${dash(cancelling.plan_name)} subscription will be cancelled.`}
          confirmLabel="Cancel subscription" danger loading={busy}
          onClose={() => setCancelling(null)}
          onConfirm={() => {
            setBusy(true);
            extraApi.cancelSubscription(api, cancelling.id)
              .then(() => { toast("success", "Subscription cancelled", cancelling.user_email ?? ""); setCancelling(null); subs.reload(); })
              .catch((e) => toast("error", "Cancel failed", errorMessage(e)))
              .finally(() => setBusy(false));
          }} />
      )}
    </div>
  );
}
