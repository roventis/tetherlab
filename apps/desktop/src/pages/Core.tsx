import { useMemo, useState } from "react";
import {
  Activity, Boxes, Coins, Diamond, ExternalLink, Gem, Hexagon, Layers,
  Play, Search, Wallet, Zap,
} from "lucide-react";
import {
  ActivityChart, Badge, Button, Card, CardHeader, DataTable, Drawer,
  EmptyState, ErrorState, Input, Modal, Pagination, Select, Skeleton, Stat,
  useToast,
} from "../components/ui";
import {
  formatDate, formatDateOnly, formatDemoCredits, formatNumber,
  formatSimulatedUsdt, newIdempotencyKey, type Product, type SimulationRun,
} from "@tetherlab/shared";
import { errorMessage, useApp, useAsync } from "../lib/core";
import { ModeBadge, NetworkBadge, StatusBadge } from "../components/Shell";
import { AdapterLink, type DesktopRouteId } from "../design-adapter";

export const PRODUCT_ICONS: Record<string, React.ReactNode> = {
  zap: <Zap size={20} />,
  layers: <Layers size={20} />,
  hexagon: <Hexagon size={20} />,
  boxes: <Boxes size={20} />,
  diamond: <Diamond size={20} />,
  gem: <Gem size={20} />,
};

export function SimulationDrawer({
  run, onClose,
}: { run: SimulationRun; onClose: () => void }) {
  return (
    <Drawer title="Simulation detail" subtitle={run.reference} onClose={onClose}>
      <div className="space-y-5">
        <div className="flex flex-wrap gap-2">
          <ModeBadge mode="local_simulation" />
          <NetworkBadge network={run.network} />
          <StatusBadge status={run.status} />
        </div>
        <dl className="space-y-2.5 text-sm">
          {[
            ["Package", run.product_name],
            ["Simulated amount", formatSimulatedUsdt(run.simulated_usdt_amount)],
            ["Demo credits spent", formatDemoCredits(run.demo_credits_spent)],
            ["Reference (not a tx hash)", run.reference],
            ["Created", formatDate(run.created_at)],
          ].map(([k, v]) => (
            <div key={k} className="flex justify-between gap-4 border-b border-border pb-2.5">
              <dt className="text-text-secondary">{k}</dt>
              <dd className="font-mono text-right font-medium">{v}</dd>
            </div>
          ))}
        </dl>
        <div>
          <h4 className="mb-3 text-sm font-semibold">Educational step log</h4>
          <ol className="space-y-0">
            {run.steps.map((step, i) => (
              <li key={i} className="relative flex gap-3 pb-5 last:pb-0">
                {i < run.steps.length - 1 && (
                  <span className="absolute top-5 left-[7px] h-full w-px bg-border" />
                )}
                <span className="relative mt-1 h-[15px] w-[15px] shrink-0 rounded-full border-2 border-accent bg-background" />
                <div>
                  <p className="text-sm font-medium">{step.label}</p>
                  <p className="mt-0.5 text-xs leading-relaxed text-text-secondary">{step.detail}</p>
                </div>
              </li>
            ))}
          </ol>
        </div>
        <p className="rounded-lg border border-border bg-surface-elevated px-3.5 py-2.5 text-xs leading-relaxed text-info">
          Nothing was broadcast to any blockchain. There is no transaction hash,
          no confirmation and no real USDT involved in this record.
        </p>
      </div>
    </Drawer>
  );
}

/* ---------------- Overview ---------------- */

export function OverviewPage({ navigate }: { navigate: (r: DesktopRouteId) => void }) {
  const { api, user, refreshTick } = useApp();
  const [range, setRange] = useState<"daily" | "weekly" | "monthly">("daily");
  const [selected, setSelected] = useState<SimulationRun | null>(null);
  const { data, error, loading, reload } = useAsync(
    () => api.dashboard(range),
    [range, refreshTick],
  );
  const announcements = useAsync(() => api.announcements(), [refreshTick]);

  if (loading && !data) {
    return (
      <div className="space-y-5">
        <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
          {[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-[104px]" />)}
        </div>
        <Skeleton className="h-[300px]" />
      </div>
    );
  }
  if (error || !data) return <Card><ErrorState message={error ?? "No data"} onRetry={reload} /></Card>;

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">
            Welcome back, {user?.full_name.split(" ")[0]}
          </h2>
          <p className="text-sm text-text-secondary">
            All values below are fictional local-simulation data.
          </p>
        </div>
        {data.contains_demonstration_data && (
          <Badge tone="warning">Contains labelled demonstration data</Badge>
        )}
        <div className="ml-auto flex gap-2">
          <Button onClick={() => navigate("wallet")}><Wallet size={15} /> Demo wallet</Button>
          <Button variant="primary" onClick={() => navigate("simulator")}>
            <Play size={15} /> Start simulation
          </Button>
        </div>
      </div>

      <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
        <Stat
          label="Demo credit balance"
          value={formatNumber(data.demo_credit_balance)}
          sub="Fictional credits · no cash value"
          icon={<Coins size={16} />}
        />
        <Stat
          label="Simulation runs"
          value={formatNumber(data.total_simulation_runs)}
          sub="Local simulation only"
          icon={<Activity size={16} />}
        />
        <Stat
          label="Simulated volume"
          value={formatNumber(data.total_simulated_usdt_volume)}
          sub="Simulated USDT (fictional)"
          icon={<Layers size={16} />}
        />
        <Stat
          label="Account"
          value={data.subscription_tier === "pro" ? "Pro" : "Free"}
          sub={<span className="capitalize">{data.account_status} account</span>}
          icon={<Zap size={16} />}
        />
      </div>

      <div className="grid gap-5 xl:grid-cols-3">
        <Card className="xl:col-span-2">
          <CardHeader
            title="Simulation activity"
            subtitle="Runs per period, from your server-side records"
            action={
              <div className="flex rounded-lg border border-border p-0.5">
                {(["daily", "weekly", "monthly"] as const).map((r) => (
                  <button
                    key={r}
                    onClick={() => setRange(r)}
                    className={`rounded-md px-2.5 py-1 text-xs font-medium capitalize transition-colors ${
                      range === r ? "bg-surface-elevated text-text-primary" : "text-text-secondary hover:text-text-primary"
                    }`}
                  >
                    {r}
                  </button>
                ))}
              </div>
            }
          />
          <div className="px-4 py-4">
            <ActivityChart
              data={data.activity.map((a) => ({
                label: formatDateOnly(a.date).slice(0, 6),
                runs: a.runs,
                volume: a.simulated_volume,
              }))}
            />
          </div>
        </Card>

        <Card>
          <CardHeader title="Network breakdown" subtitle="Simulated volume by network" />
          <div className="space-y-4 px-5 py-4">
            {data.network_breakdown.map((n) => {
              const pct = data.total_simulated_usdt_volume > 0
                ? (n.simulated_volume / data.total_simulated_usdt_volume) * 100
                : 0;
              return (
                <div key={n.network}>
                  <div className="mb-1.5 flex items-center justify-between text-sm">
                    <NetworkBadge network={n.network} />
                    <span className="font-mono text-text-secondary">
                      {n.runs} runs · {formatNumber(n.simulated_volume)}
                    </span>
                  </div>
                  <div className="h-1.5 overflow-hidden rounded-full bg-surface-elevated">
                    <div
                      className="h-full rounded-full bg-accent transition-all duration-500"
                      style={{ width: `${pct}%` }}
                    />
                  </div>
                </div>
              );
            })}
            <Button className="w-full" onClick={() => navigate("networks")}>
              View testnet configuration
            </Button>
          </div>
        </Card>
      </div>

      <div className="grid gap-5 xl:grid-cols-3">
        <Card className="xl:col-span-2">
          <CardHeader
            title="Recent simulations"
            subtitle="Local simulation records — references are not transaction hashes"
            action={<Button variant="ghost" onClick={() => navigate("transactions")}>View all</Button>}
          />
          <DataTable
            columns={[
              { key: "reference", header: "Reference", render: (r) => <span className="font-mono text-xs">{r.reference}</span> },
              { key: "network", header: "Network", render: (r) => <NetworkBadge network={r.network} /> },
              { key: "amount", header: "Simulated amount", render: (r) => <span className="font-mono">{formatSimulatedUsdt(r.simulated_usdt_amount)}</span> },
              { key: "status", header: "Status", render: (r) => <StatusBadge status={r.status} /> },
              { key: "date", header: "Date", render: (r) => <span className="text-text-secondary">{formatDate(r.created_at)}</span> },
            ]}
            rows={data.recent_simulations}
            rowKey={(r) => r.id}
            onRowClick={setSelected}
            emptyTitle="No simulations yet"
            emptyBody="Run your first local simulation from the USDT Simulator."
          />
        </Card>

        <Card>
          <CardHeader title="Announcements" subtitle="From the TETHERLAB admin" />
          <div className="space-y-4 px-5 py-4">
            {(announcements.data?.items ?? []).slice(0, 4).map((a) => (
              <article key={a.id} className="border-b border-border pb-4 last:border-0 last:pb-0">
                <p className="text-sm font-medium">{a.title}</p>
                <p className="mt-1 text-xs leading-relaxed text-text-secondary">{a.body}</p>
                <p className="mt-1.5 text-xs text-text-secondary">{formatDate(a.created_at)}</p>
              </article>
            ))}
            {announcements.data && announcements.data.items.length === 0 && (
              <p className="text-sm text-text-secondary">No announcements right now.</p>
            )}
          </div>
        </Card>
      </div>

      {selected && <SimulationDrawer run={selected} onClose={() => setSelected(null)} />}
    </div>
  );
}

/* ---------------- Simulator ---------------- */

export function SimulatorPage() {
  const { api, config, refreshTick, refresh } = useApp();
  const toast = useToast();
  const [search, setSearch] = useState("");
  const [network, setNetwork] = useState("");
  const [sort, setSort] = useState("catalogue");
  const [page, setPage] = useState(1);
  const [confirming, setConfirming] = useState<Product | null>(null);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<SimulationRun | null>(null);
  const idempotencyRef = useMemo(() => ({ current: "" }), []);

  const params = {
    search, network: network || undefined,
    sort: sort === "catalogue" ? undefined : sort,
    page, page_size: 12,
  };
  const { data, error, loading, reload } = useAsync(
    () => api.products(params),
    [search, network, sort, page, refreshTick],
  );
  const wallet = useAsync(() => api.wallet(), [refreshTick]);
  const balance = wallet.data?.wallet.demo_credit_balance ?? 0;
  const simulatorEnabled = config?.settings.feature_flags.simulator_enabled ?? true;

  async function run(product: Product) {
    setRunning(true);
    try {
      if (!idempotencyRef.current) idempotencyRef.current = newIdempotencyKey();
      const res = await api.runSimulation(product.id, idempotencyRef.current);
      idempotencyRef.current = "";
      setConfirming(null);
      setResult(res.run);
      toast("success", "Simulation completed",
        `${formatSimulatedUsdt(res.run.simulated_usdt_amount)} simulated locally. New balance: ${formatDemoCredits(res.wallet.demo_credit_balance)}.`);
      refresh();
    } catch (e) {
      toast("error", "Simulation failed", errorMessage(e));
    } finally {
      setRunning(false);
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">USDT Simulator</h2>
          <p className="text-sm text-text-secondary">
            Six configurable packages, fetched live from the server catalogue.
          </p>
        </div>
        <ModeBadge mode="local_simulation" />
        <div className="ml-auto rounded-lg border border-border bg-surface px-3.5 py-2 text-sm">
          Balance <span className="font-mono font-semibold">{formatDemoCredits(balance)}</span>
        </div>
      </div>

      {!simulatorEnabled && (
        <div className="rounded-lg border border-border bg-surface-elevated px-4 py-3 text-sm text-warning">
          The simulator is currently disabled by the administrator. You can browse packages, but runs are blocked server-side.
        </div>
      )}

      <div className="flex flex-wrap gap-3">
        <div className="relative min-w-56 flex-1">
          <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
          <Input
            className="pl-9"
            placeholder="Search packages…" aria-label="Search packages"
            value={search}
            onChange={(e) => { setSearch(e.target.value); setPage(1); }}
          />
        </div>
        <Select className="w-44" aria-label="Filter packages by network" value={network} onChange={(e) => { setNetwork(e.target.value); setPage(1); }}>
          <option value="">All networks</option>
          <option value="trc20">TRC20 · TRON</option>
          <option value="erc20">ERC20 · Ethereum</option>
          <option value="bep20">BEP20 · BNB Chain</option>
        </Select>
        <Select className="w-48" aria-label="Sort packages" value={sort} onChange={(e) => setSort(e.target.value)}>
          <option value="catalogue">Catalogue order</option>
          <option value="amount">Simulated amount</option>
          <option value="cost">Demo credit cost</option>
          <option value="name">Name</option>
        </Select>
      </div>

      {loading && !data ? (
        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
          {[0, 1, 2, 3, 4, 5].map((i) => <Skeleton key={i} className="h-[210px]" />)}
        </div>
      ) : error ? (
        <Card><ErrorState message={error} onRetry={reload} /></Card>
      ) : data && data.items.length === 0 ? (
        <Card>
          <EmptyState
            title="No packages match"
            body="Try a different search or network filter. Packages are managed remotely by the administrator."
          />
        </Card>
      ) : (
        <>
          <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
            {data?.items.map((p) => {
              const affordable = balance >= p.demo_credit_cost;
              return (
                <Card key={p.id} className="flex flex-col p-5 transition-colors hover:border-accent">
                  <div className="flex items-start justify-between">
                    <div className="flex h-11 w-11 items-center justify-center rounded-lg border border-border bg-surface-elevated text-accent">
                      {PRODUCT_ICONS[p.icon] ?? <Zap size={20} />}
                    </div>
                    <NetworkBadge network={p.network} />
                  </div>
                  <h3 className="mt-4 font-display text-lg font-semibold text-text-primary">{p.name}</h3>
                  <p className="mt-1 flex-1 text-sm leading-relaxed text-text-secondary">{p.description}</p>
                  <div className="mt-4 flex items-end justify-between border-t border-border pt-4">
                    <div>
                      <p className="font-mono text-2xl leading-none font-semibold">
                        {formatNumber(p.simulated_usdt_amount)}
                      </p>
                      <p className="mt-1 text-xs text-text-secondary">simulated USDT (fictional)</p>
                    </div>
                    <div className="text-right">
                      <p className="font-mono font-display text-lg font-semibold text-text-primary text-accent">
                        {formatNumber(p.demo_credit_cost)}
                      </p>
                      <p className="mt-0.5 text-xs text-text-secondary">demo credits</p>
                    </div>
                  </div>
                  <Button
                    variant="primary"
                    className="mt-4 w-full"
                    disabled={!affordable || !simulatorEnabled}
                    onClick={() => { idempotencyRef.current = ""; setConfirming(p); }}
                  >
                    <Play size={15} />
                    {!simulatorEnabled ? "Simulator disabled" : affordable ? "Start simulation" : "Insufficient demo credits"}
                  </Button>
                </Card>
              );
            })}
          </div>
          {data && (
            <Card>
              <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />
            </Card>
          )}
        </>
      )}

      {confirming && (
        <Modal title="Confirm local simulation" subtitle={confirming.name} onClose={() => setConfirming(null)}>
          <div className="space-y-4 text-sm">
            <div className="flex gap-2">
              <ModeBadge mode="local_simulation" />
              <NetworkBadge network={confirming.network} />
            </div>
            <dl className="space-y-2">
              {[
                ["Simulated amount", formatSimulatedUsdt(confirming.simulated_usdt_amount)],
                ["Demo credit cost", formatDemoCredits(confirming.demo_credit_cost)],
                ["Balance after", formatDemoCredits(balance - confirming.demo_credit_cost)],
              ].map(([k, v]) => (
                <div key={k} className="flex justify-between border-b border-border pb-2">
                  <dt className="text-text-secondary">{k}</dt>
                  <dd className="font-mono font-medium">{v}</dd>
                </div>
              ))}
            </dl>
            <p className="rounded-lg border border-border bg-surface-elevated px-3.5 py-2.5 text-xs leading-relaxed text-info">
              This runs entirely locally on the server. No blockchain transaction
              is created, no hash is generated, and the simulated amount is
              fictional educational value.
            </p>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setConfirming(null)}>Cancel</Button>
              <Button variant="primary" loading={running} onClick={() => void run(confirming)}>
                Run simulation
              </Button>
            </div>
          </div>
        </Modal>
      )}

      {result && <SimulationDrawer run={result} onClose={() => setResult(null)} />}
    </div>
  );
}

/* ---------------- Networks ---------------- */

export function NetworksPage() {
  const { api, refreshTick } = useApp();
  const { data, error, loading, reload } = useAsync(() => api.networks(), [refreshTick]);
  const records = useAsync(() => api.testnetRecords(), [refreshTick]);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">Networks</h2>
          <p className="text-sm text-text-secondary">
            Verified testnet configuration. Testnet records are kept strictly
            separate from local simulation records.
          </p>
        </div>
        <ModeBadge mode="testnet" />
      </div>

      <div className="rounded-lg border border-border bg-surface-elevated px-4 py-3 text-sm leading-relaxed text-warning">
        Transaction broadcast is <strong>unavailable</strong> in this build: no
        wallet signing is integrated, no seed phrase or private key is ever
        requested, and no testnet hash or confirmation will be fabricated.
        Use the official faucets/explorers below to explore testnets safely.
      </div>

      {loading && !data ? (
        <div className="grid gap-4 xl:grid-cols-3">
          {[0, 1, 2].map((i) => <Skeleton key={i} className="h-[280px]" />)}
        </div>
      ) : error ? (
        <Card><ErrorState message={error} onRetry={reload} /></Card>
      ) : (
        <div className="grid gap-4 xl:grid-cols-3">
          {data?.items.map((n) => (
            <Card key={n.id} className="flex flex-col p-5">
              <div className="flex items-center justify-between">
                <NetworkBadge network={n.id} />
                <Badge tone={n.enabled ? "accent" : "danger"}>
                  {n.enabled ? "Enabled" : "Disabled by admin"}
                </Badge>
              </div>
              <h3 className="mt-3 font-display text-lg font-semibold text-text-primary">{n.testnet_name}</h3>
              <dl className="mt-3 space-y-2 text-sm">
                <div className="flex justify-between">
                  <dt className="text-text-secondary">Standard</dt>
                  <dd className="font-mono">{n.standard}</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-text-secondary">Chain ID</dt>
                  <dd className="font-mono">{n.chain_id ?? "—"}</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-text-secondary">Broadcast</dt>
                  <dd className="font-medium text-warning">Unavailable</dd>
                </div>
              </dl>
              <div className="mt-4 flex-1 rounded-lg border border-border bg-background px-3.5 py-3">
                <p className="text-xs font-medium tracking-wide text-text-secondary uppercase">
                  Official test token
                </p>
                {n.official_test_token_contract ? (
                  <p className="font-mono mt-1 text-xs break-all">{n.official_test_token_contract}</p>
                ) : (
                  <p className="mt-1 text-xs font-medium text-warning">
                    No official USDT testnet contract
                  </p>
                )}
                <p className="mt-1.5 text-xs leading-relaxed text-text-secondary">
                  {n.official_test_token_note}
                </p>
              </div>
              <div className="mt-4 flex gap-2">
                <AdapterLink href={n.explorer_url} appearance="button" variant="secondary" size="small" className="flex-1">
                  Explorer <ExternalLink className="h-4 w-4" />
                </AdapterLink>
                {n.faucet_url && (
                  <AdapterLink href={n.faucet_url} appearance="button" variant="secondary" size="small" className="flex-1">
                    Faucet <ExternalLink className="h-4 w-4" />
                  </AdapterLink>
                )}
              </div>
            </Card>
          ))}
        </div>
      )}

      <Card>
        <CardHeader
          title="Your testnet records"
          subtitle="Separate from local simulation history"
        />
        {records.data && records.data.items.length === 0 ? (
          <EmptyState
            title="No testnet records"
            body="Broadcast is unavailable in this build, so no testnet transactions exist. Nothing here will ever be fabricated."
          />
        ) : (
          <DataTable
            columns={[
              { key: "network", header: "Network", render: (r) => <NetworkBadge network={r.network} /> },
              { key: "status", header: "Status", render: (r) => <StatusBadge status={r.status} /> },
              { key: "hash", header: "Tx hash", render: (r) => <span className="font-mono">{r.tx_hash ?? "—"}</span> },
              { key: "date", header: "Date", render: (r) => formatDate(r.created_at) },
            ]}
            rows={records.data?.items ?? []}
            rowKey={(r) => r.id}
            emptyTitle="No testnet records"
            emptyBody="No testnet transactions exist."
          />
        )}
      </Card>
    </div>
  );
}
