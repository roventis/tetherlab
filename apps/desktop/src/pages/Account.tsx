import { useState } from "react";
import { Coins, CreditCard, FlaskConical, Plus, Search, ShieldCheck } from "lucide-react";
import {
  Badge, Button, Card, CardHeader, DataTable, EmptyState, ErrorState, Field,
  Input, Modal, Pagination, Select, Skeleton, Stat, Textarea, useToast,
} from "../components/ui";
import {
  formatDate, formatDemoCredits, formatNumber, formatSimulatedUsdt,
  ledgerEntryLabel, verificationLabel,
  newIdempotencyKey, type NetworkId, type PaymentInvoice, type SimulationRun,
} from "@tetherlab/shared";
import { errorMessage, useApp, useAsync } from "../lib/core";
import { ModeBadge, NetworkBadge, StatusBadge } from "../components/Shell";
import { SimulationDrawer } from "./Core";

/* ---------------- Wallet ---------------- */

export function WalletPage() {
  const { api, config, refreshTick, refresh } = useApp();
  const toast = useToast();
  const [page, setPage] = useState(1);
  const [typeFilter, setTypeFilter] = useState("");
  const [requestOpen, setRequestOpen] = useState(false);
  const [amount, setAmount] = useState("500");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);

  const wallet = useAsync(() => api.wallet(), [refreshTick]);
  const ledger = useAsync(
    () => api.ledger({ page, page_size: 15, status: typeFilter || undefined }),
    [page, typeFilter, refreshTick],
  );
  const requests = useAsync(() => api.creditRequests({ page_size: 10 }), [refreshTick]);
  const requestsEnabled = config?.settings.feature_flags.credit_requests_enabled ?? true;

  async function submitRequest() {
    const parsed = Number.parseInt(amount, 10);
    if (!Number.isFinite(parsed) || parsed <= 0) {
      toast("error", "Invalid amount", "Enter a positive number of credits.");
      return;
    }
    setBusy(true);
    try {
      await api.requestCredits(parsed, reason.trim(), newIdempotencyKey());
      toast("success", "Request submitted", "An administrator will review your credit request.");
      setRequestOpen(false);
      setReason("");
      refresh();
    } catch (e) {
      toast("error", "Request failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">Wallet</h2>
          <p className="text-sm text-text-secondary">
            Fictional credits for local runs. No cash value, not
            purchasable with real money, not redeemable.
          </p>
        </div>
        <div className="ml-auto text-right">
          <Button
            variant="primary"
            disabled={!requestsEnabled}
            aria-describedby={!requestsEnabled ? "credit-requests-disabled" : undefined}
            onClick={() => setRequestOpen(true)}
          >
            <Plus size={15} /> Request credits
          </Button>
          {!requestsEnabled && (
            <p id="credit-requests-disabled" className="mt-1.5 max-w-64 text-xs text-text-secondary">
              Credit requests are currently disabled by the administrator.
            </p>
          )}
        </div>
      </div>

      <div className="grid gap-4 md:grid-cols-3">
        <Stat
          label="Credit balance"
          value={wallet.data ? formatNumber(wallet.data.wallet.demo_credit_balance) : "—"}
          sub="Server-authoritative · atomic updates"
          icon={<Coins size={16} />}
        />
        <Stat
          label="Pending requests"
          value={requests.data?.items.filter((r) => r.status === "pending").length ?? 0}
          sub="Awaiting admin review"
        />
        <Stat
          label="Ledger entries"
          value={ledger.data?.total ?? 0}
          sub="Immutable credit history"
        />
      </div>

      <Card>
        <CardHeader
          title="Credit history"
          subtitle="Every grant, spend and adjustment, recorded server-side"
          action={
            <Select className="w-52" aria-label="Filter credit history by entry type" value={typeFilter} onChange={(e) => { setTypeFilter(e.target.value); setPage(1); }}>
              <option value="">All entry types</option>
              <option value="simulation_spend">Run spend</option>
              <option value="admin_grant">Admin grant</option>
              <option value="admin_deduct">Admin deduction</option>
              <option value="credit_request_approved">Request approved</option>
              <option value="refund_simulation">Run refund</option>
            </Select>
          }
        />
        {ledger.loading && !ledger.data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-9" />)}</div>
        ) : ledger.error ? (
          <ErrorState message={ledger.error} onRetry={ledger.reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "type", header: "Type", render: (e) => <Badge tone={e.amount >= 0 ? "accent" : "violet"}>{ledgerEntryLabel(e.entry_type)}</Badge> },
                { key: "reason", header: "Reason", render: (e) => <span className="text-text-secondary">{e.reason}</span> },
                { key: "amount", header: "Amount", render: (e) => <span className={`font-mono font-medium ${e.amount >= 0 ? "text-accent" : "text-error"}`}>{e.amount >= 0 ? "+" : ""}{formatNumber(e.amount)}</span> },
                { key: "balance", header: "Balance after", render: (e) => <span className="font-mono">{formatNumber(e.balance_after)}</span> },
                { key: "date", header: "Date", render: (e) => <span className="text-text-secondary">{formatDate(e.created_at)}</span> },
              ]}
              rows={ledger.data?.items ?? []}
              rowKey={(e) => e.id}
              emptyTitle="No credit history"
              emptyBody="Grants and spends will appear here."
            />
            {ledger.data && (
              <Pagination page={ledger.data.page} pageSize={ledger.data.page_size} total={ledger.data.total} onPage={setPage} />
            )}
          </>
        )}
      </Card>

      <Card>
        <CardHeader title="Your credit requests" subtitle="Reviewed by an administrator" />
        <DataTable
          columns={[
            { key: "amount", header: "Amount", render: (r) => <span className="font-mono">{formatDemoCredits(r.amount)}</span> },
            { key: "reason", header: "Reason", render: (r) => <span className="text-text-secondary">{r.reason}</span> },
            { key: "status", header: "Status", render: (r) => <StatusBadge status={r.status} /> },
            { key: "note", header: "Review note", render: (r) => <span className="text-text-secondary">{r.review_note ?? "—"}</span> },
            { key: "date", header: "Date", render: (r) => <span className="text-text-secondary">{formatDate(r.created_at)}</span> },
          ]}
          rows={requests.data?.items ?? []}
          rowKey={(r) => r.id}
          emptyTitle="No requests yet"
          emptyBody="Request fictional credits when you need more for runs."
        />
      </Card>

      {requestOpen && (
        <Modal title="Request credits" subtitle="Fictional credits for Local Mode only" onClose={() => setRequestOpen(false)}>
          <div className="space-y-4">
            <Field label="Amount (credits)">
              <Input type="number" min={1} max={100000} value={amount} onChange={(e) => setAmount(e.target.value)} />
            </Field>
            <Field label="Reason">
              <Textarea placeholder="Why do you need more credits?" value={reason} onChange={(e) => setReason(e.target.value)} />
            </Field>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setRequestOpen(false)}>Cancel</Button>
              <Button variant="primary" loading={busy} onClick={() => void submitRequest()}>
                Submit request
              </Button>
            </div>
          </div>
        </Modal>
      )}
    </div>
  );
}

/* ---------------- Crypto Payments ---------------- */

export function PaymentsPage() {
  const { api, user, config, refreshTick, refresh, refreshUser } = useApp();
  const toast = useToast();
  const [network, setNetwork] = useState<NetworkId>("trc20");
  const [busyPlan, setBusyPlan] = useState<string | null>(null);
  const [busyInvoice, setBusyInvoice] = useState<string | null>(null);
  const [page, setPage] = useState(1);

  const plans = useAsync(() => api.plans(), [refreshTick]);
  const invoices = useAsync(() => api.invoices({ page, page_size: 10 }), [page, refreshTick]);
  const paymentsEnabled = config?.settings.feature_flags.crypto_payments_enabled ?? true;
  const testDouble = config?.payment_provider_is_test_double ?? true;

  async function createInvoice(planId: string) {
    setBusyPlan(planId);
    try {
      const { invoice } = await api.createInvoice(planId, network, newIdempotencyKey());
      toast("success", "Invoice created",
        testDouble
          ? `Reference ${invoice.reference}. Local test-double provider: no real payment address exists.`
          : `Reference ${invoice.reference}. Pay ${invoice.amount} ${invoice.currency} before expiry.`);
      refresh();
    } catch (e) {
      toast("error", "Invoice failed", errorMessage(e));
    } finally {
      setBusyPlan(null);
    }
  }

  async function run(invoice: PaymentInvoice) {
    setBusyInvoice(invoice.id);
    try {
      await api.request("POST", `/payments/invoices/${invoice.id}/simulate-verified-webhook`, {});
      toast("success", "Test payment verified",
        "Signed test webhook processed through the real verification path. This was not a real payment.");
      // The webhook may have upgraded the plan: refetch the current user
      // so "Current plan" does not stay stale, then refresh the lists.
      await refreshUser().catch(() => undefined);
      refresh();
    } catch (e) {
      toast("error", "Test webhook failed", errorMessage(e));
    } finally {
      setBusyInvoice(null);
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">Crypto Payments</h2>
          <p className="text-sm text-text-secondary">
            Cryptocurrency is the only external payment method, for software
            subscription access only.
          </p>
        </div>
        {testDouble && <Badge tone="warning">Local test-double provider · no real payments</Badge>}
        <Badge tone={user?.subscription_tier === "pro" ? "accent" : "neutral"}>
          Current plan: {user?.subscription_tier === "pro" ? "Pro" : "Free"}
        </Badge>
      </div>

      <div className="rounded-lg border border-border bg-surface px-4 py-3 text-sm leading-relaxed text-text-secondary">
        <p className="flex items-start gap-2">
          <ShieldCheck size={16} className="mt-0.5 shrink-0 text-accent" />
          <span>
            A subscription payment buys <strong className="text-text-primary">software access only</strong> —
            never real USDT and never credits. Access is
            granted only after independent payment verification (signed provider
            webhook matched to your invoice). We will never ask for a seed
            phrase or private key.
            {testDouble && (
              <> No payment processor is connected in this local build, so no
              real receiving address exists and no real payment can be made.</>
            )}
          </span>
        </p>
      </div>

      {!paymentsEnabled && (
        <div className="rounded-lg border border-border bg-surface-elevated px-4 py-3 text-sm text-warning">
          Crypto payments are currently disabled by the administrator.
        </div>
      )}

      <div className="flex items-center gap-3">
        <span className="text-sm text-text-secondary">Payment network</span>
        <Select className="w-56" aria-label="Payment network" value={network} onChange={(e) => setNetwork(e.target.value as NetworkId)}>
          <option value="trc20">TRON (TRC20)</option>
          <option value="erc20">Ethereum (ERC20)</option>
          <option value="bep20">BNB Smart Chain (BEP20)</option>
        </Select>
      </div>

      <div className="grid gap-4 md:grid-cols-2">
        {(plans.data?.items ?? []).filter((plan) => plan.active !== false).map((plan) => (
          <Card key={plan.id} className="p-5">
            <div className="flex items-start justify-between">
              <div className="flex h-11 w-11 items-center justify-center rounded-lg border border-border bg-surface-elevated text-accent">
                <CreditCard size={20} />
              </div>
              <Badge tone="accent">{plan.duration_days} days</Badge>
            </div>
            <h3 className="mt-4 font-display text-lg font-semibold text-text-primary">{plan.name}</h3>
            <p className="mt-1 text-sm leading-relaxed text-text-secondary">{plan.description}</p>
            <p className="mt-4 font-mono text-2xl font-semibold text-text-primary">
              {plan.price_amount} <span className="text-sm text-text-secondary">{plan.price_currency}</span>
            </p>
            <Button
              variant="primary"
              className="mt-4 w-full"
              disabled={!paymentsEnabled}
              loading={busyPlan === plan.id}
              onClick={() => void createInvoice(plan.id)}
            >
              Create payment invoice
            </Button>
          </Card>
        ))}
        {plans.data && plans.data.items.filter((plan) => plan.active !== false).length === 0 && (
          <Card><EmptyState title="No plans available" body="The administrator has not published a subscription plan." /></Card>
        )}
      </div>

      <Card>
        <CardHeader title="Payment history" subtitle="Invoices and their independent verification status" />
        {invoices.error ? (
          <ErrorState message={invoices.error} onRetry={invoices.reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "ref", header: "Reference", render: (i) => <span className="font-mono text-xs">{i.reference}</span> },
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
                { key: "expires", header: "Expires", render: (i) => <span className="text-text-secondary">{formatDate(i.expires_at)}</span> },
                { key: "action", header: "", render: (i) =>
                  import.meta.env.DEV && config?.test_payments_enabled && i.provider_is_test_double && i.status === "awaiting_payment" ? (
                    <Button
                      variant="outline"
                      className="px-2.5 py-1 text-xs"
                      loading={busyInvoice === i.id}
                      onClick={() => void run(i)}
                    >
                      <FlaskConical size={13} /> Run verified test webhook
                    </Button>
                  ) : null },
              ]}
              rows={invoices.data?.items ?? []}
              rowKey={(i) => i.id}
              emptyTitle="No invoices yet"
              emptyBody="Create an invoice from a plan above. Unpaid invoices expire after 30 minutes."
            />
            {invoices.data && (
              <Pagination page={invoices.data.page} pageSize={invoices.data.page_size} total={invoices.data.total} onPage={setPage} />
            )}
          </>
        )}
      </Card>
    </div>
  );
}

/* ---------------- Transactions ---------------- */

export function TransactionsPage() {
  const { api, refreshTick } = useApp();
  const [search, setSearch] = useState("");
  const [network, setNetwork] = useState("");
  const [status, setStatus] = useState("");
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [sortKey, setSortKey] = useState("created");
  const [sortDir, setSortDir] = useState<"asc" | "desc">("desc");
  const [page, setPage] = useState(1);
  const [selected, setSelected] = useState<SimulationRun | null>(null);

  const { data, error, loading, reload } = useAsync(
    () => api.simulations({
      search, network: network || undefined, status: status || undefined,
      from: from || undefined, to: to || undefined,
      sort: sortKey, dir: sortDir, page, page_size: 15,
    }),
    [search, network, status, from, to, sortKey, sortDir, page, refreshTick],
  );

  function onSort(key: string) {
    if (sortKey === key) setSortDir(sortDir === "asc" ? "desc" : "asc");
    else {
      setSortKey(key);
      setSortDir("desc");
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">Transactions</h2>
          <p className="text-sm text-text-secondary">
            Local records. References are internal IDs, not
            blockchain transaction hashes.
          </p>
        </div>
        <ModeBadge mode="local_simulation" />
      </div>

      <div className="flex flex-wrap gap-3">
        <div className="relative min-w-52 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input className="pl-9" placeholder="Search reference or package…" aria-label="Search transactions" value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        </div>
        <Select className="w-40" aria-label="Filter transactions by network" value={network} onChange={(e) => { setNetwork(e.target.value); setPage(1); }}>
          <option value="">All networks</option>
          <option value="trc20">TRC20</option>
          <option value="erc20">ERC20</option>
          <option value="bep20">BEP20</option>
        </Select>
        <Select className="w-40" aria-label="Filter transactions by status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
          <option value="">All statuses</option>
          <option value="completed">Completed</option>
          <option value="failed">Failed</option>
          <option value="refunded">Refunded</option>
        </Select>
        <Input type="date" className="w-40" value={from} onChange={(e) => { setFrom(e.target.value); setPage(1); }} aria-label="From date" />
        <Input type="date" className="w-40" value={to} onChange={(e) => { setTo(e.target.value); setPage(1); }} aria-label="To date" />
      </div>

      <Card>
        {loading && !data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2, 3, 4].map((i) => <Skeleton key={i} className="h-10" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <>
            <DataTable
              columns={[
                { key: "reference", header: "Reference", render: (r) => <span className="font-mono text-xs">{r.reference}</span> },
                { key: "product", header: "Package", render: (r) => r.product_name },
                { key: "network", header: "Network", render: (r) => <NetworkBadge network={r.network} /> },
                { key: "amount", header: "Amount", sortable: true, render: (r) => <span className="font-mono">{formatSimulatedUsdt(r.simulated_usdt_amount)}</span> },
                { key: "duration", header: "Duration", render: (r) => <span className="font-mono">{r.duration_days ?? 90} days</span> },
                { key: "cost", header: "Credits", sortable: true, render: (r) => <span className="font-mono">{formatNumber(r.demo_credits_spent)}</span> },
                { key: "status", header: "Status", render: (r) => <StatusBadge status={r.status} /> },
                { key: "created", header: "Date", sortable: true, render: (r) => <span className="text-text-secondary">{formatDate(r.created_at)}</span> },
              ]}
              rows={data?.items ?? []}
              rowKey={(r) => r.id}
              sortKey={sortKey}
              sortDir={sortDir}
              onSort={onSort}
              onRowClick={setSelected}
              emptyTitle="No transactions match"
              emptyBody="Local records will appear here after your first run."
            />
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>

      {selected && <SimulationDrawer run={selected} onClose={() => setSelected(null)} />}
    </div>
  );
}

/* ---------------- Deposit History ---------------- */

export function DepositsPage() {
  const { api, refreshTick } = useApp();
  const ledger = useAsync(() => api.ledger({ page_size: 50 }), [refreshTick]);
  const invoices = useAsync(() => api.invoices({ page_size: 50 }), [refreshTick]);

  const grants = (ledger.data?.items ?? []).filter((e) => e.amount > 0);

  return (
    <div className="space-y-5">
      <div>
        <h2 className="font-display text-2xl font-bold text-text-primary">Deposit History</h2>
        <p className="text-sm text-text-secondary">
          Two separate histories: fictional credit grants, and crypto
          subscription invoices. Neither is a USDT deposit — TETHERLAB never
          custodies funds.
        </p>
      </div>

      <Card>
        <CardHeader title="Credit grants" subtitle="Fictional credits added to your wallet" />
        <DataTable
          columns={[
            { key: "type", header: "Source", render: (e) => <Badge tone="accent">{ledgerEntryLabel(e.entry_type)}</Badge> },
            { key: "reason", header: "Reason", render: (e) => <span className="text-text-secondary">{e.reason}</span> },
            { key: "amount", header: "Amount", render: (e) => <span className="font-mono font-medium text-accent">+{formatNumber(e.amount)} credits</span> },
            { key: "date", header: "Date", render: (e) => <span className="text-text-secondary">{formatDate(e.created_at)}</span> },
          ]}
          rows={grants}
          rowKey={(e) => e.id}
          emptyTitle="No grants yet"
          emptyBody="Approved credit requests and admin grants appear here."
        />
      </Card>

      <Card>
        <CardHeader title="Subscription invoices" subtitle="Crypto payments for software access only" />
        <DataTable
          columns={[
            { key: "ref", header: "Reference", render: (i) => <span className="font-mono text-xs">{i.reference}</span> },
            { key: "amount", header: "Amount", render: (i) => <span className="font-mono">{i.amount} {i.currency}</span> },
            { key: "network", header: "Network", render: (i) => <NetworkBadge network={i.network} /> },
            { key: "status", header: "Status", render: (i) => (
              <span className="flex gap-1.5">
                <StatusBadge status={i.status} />
                {i.provider_is_test_double && <Badge tone="warning">Test invoice</Badge>}
              </span>
            ) },
            { key: "paid", header: "Verified paid", render: (i) => <span className="text-text-secondary">{i.paid_at ? formatDate(i.paid_at) : "—"}</span> },
          ]}
          rows={invoices.data?.items ?? []}
          rowKey={(i) => i.id}
          emptyTitle="No invoices yet"
          emptyBody="Subscription invoices you create will appear here."
        />
      </Card>
    </div>
  );
}
