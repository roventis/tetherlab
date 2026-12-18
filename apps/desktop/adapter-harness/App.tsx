import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  AccountLayout,
  AdminLayout,
  Badge,
  Button,
  Card,
  Check,
  Checkbox,
  Container,
  Copy,
  EmptyState,
  ErrorState,
  Eyebrow,
  Feedback,
  Field,
  FormCard,
  IconButton,
  Input,
  LoadingState,
  NotFoundState,
  PageHeader,
  Search,
  Select,
  StatCard,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeaderCell,
  TableWrapper,
  Textarea,
  TopHeader,
  colorTokens,
} from "@tetherlab/design-system";
import {
  AdapterDesktopNavigation,
  AdapterFooter,
  AdapterLink,
  AdapterMobileNavigation,
  AdapterSidebarNavigation,
  breakpointForWidth,
  copyText,
  currentColorScheme,
  detectRuntime,
  subscribeColorScheme,
  useHashRoute,
  verifyBundledFonts,
  type ColorScheme,
  type FontLoadResult,
} from "../src/design-adapter/index.ts";

function Section({
  eyebrow,
  title,
  children,
}: {
  eyebrow: string;
  title: string;
  children: ReactNode;
}) {
  return (
    <section className="space-y-6">
      <div>
        <Eyebrow>{eyebrow}</Eyebrow>
        <h2 className="mt-2 font-display text-2xl font-bold text-text-primary">{title}</h2>
      </div>
      {children}
    </section>
  );
}

export function AdapterHarness() {
  const { route, navigate, router } = useHashRoute();
  const [scheme, setScheme] = useState<ColorScheme>(() => currentColorScheme());
  const [width, setWidth] = useState(() => window.innerWidth);
  const [fonts, setFonts] = useState<FontLoadResult[]>([]);
  const [status, setStatus] = useState("Adapter ready");
  const runtime = useMemo(() => detectRuntime(), []);

  useEffect(() => subscribeColorScheme(setScheme), []);
  useEffect(() => {
    const onResize = () => setWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  useEffect(() => {
    let cancelled = false;
    verifyBundledFonts().then((result) => {
      if (!cancelled) setFonts(result);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const externalStatus = (result: { opened: boolean; href: string; reason?: string }) =>
    setStatus(
      result.opened
        ? `External link opened: ${result.href}`
        : `External link blocked: ${result.reason ?? result.href}`,
    );

  return (
    <div
      className="flex min-h-screen flex-col bg-background text-text-primary"
      data-adapter-harness="true"
      data-runtime={runtime}
      data-route={route.id ?? "not-found"}
      data-color-scheme={scheme}
      data-breakpoint={breakpointForWidth(width)}
    >
      <TopHeader
        brand={
          <AdapterLink
            href="#/overview"
            className="font-display text-xl font-bold tracking-tight text-text-primary focus-visible:outline-2 focus-visible:outline-accent"
          >
            TETHERLAB
          </AdapterLink>
        }
        navigation={
          <AdapterDesktopNavigation
            route={route}
            navigate={navigate}
            ids={["overview", "simulator", "networks", "wallet", "payments"]}
            onExternalOpen={externalStatus}
          />
        }
        actions={
          <>
            <IconButton
              aria-label="Search documentation"
              onClick={() => navigate("docs", { query: { q: "adapter" } })}
            >
              <Search className="h-5 w-5" />
            </IconButton>
            <div className="hidden items-center gap-2 sm:flex">
              <AdapterLink
                href="#/settings"
                className="rounded-md px-3 py-2 text-sm font-semibold text-text-secondary hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent"
              >
                Sign in
              </AdapterLink>
              <AdapterLink
                href="#/overview"
                className="rounded-md bg-accent px-3.5 py-2 text-sm font-semibold text-white hover:opacity-90 focus-visible:outline-2 focus-visible:outline-accent"
              >
                Register
              </AdapterLink>
            </div>
          </>
        }
        mobileNavigation={
          <AdapterMobileNavigation
            route={route}
            navigate={navigate}
            onExternalOpen={externalStatus}
          />
        }
      />

      <main className="flex-1">
        {!route.found ? (
          <NotFoundState
            message={`No TetherLab route matches ${route.path}.`}
            action={
              <AdapterLink href="#/overview" appearance="button">
                Return to overview
              </AdapterLink>
            }
          />
        ) : (
          <Container className="space-y-16 py-12">
            <PageHeader
              eyebrow="Phase 2 · Tauri adapter harness"
              title="Original design, separate product"
              description="Isolated verification fixture using the extracted design system through Tauri-compatible routing, navigation, link, asset, and runtime adapters. Existing desktop and admin interfaces remain unchanged."
              action={<Badge variant="warning">LOCAL SIMULATION · FICTIONAL</Badge>}
            />

            <Card variant="padded" className="space-y-3" aria-label="Adapter status">
              <div className="flex flex-wrap items-center gap-3">
                <Badge>{runtime.toUpperCase()} RUNTIME</Badge>
                <Badge variant="warning">{scheme.toUpperCase()} OS SCHEME</Badge>
                <Badge>{breakpointForWidth(width).toUpperCase()} BREAKPOINT</Badge>
                <span className="font-mono text-xs text-text-secondary" data-route-status>
                  {route.hash} · query {JSON.stringify(route.query)}
                </span>
              </div>
              <p className="text-sm text-text-secondary" role="status" data-adapter-status>
                {status}
              </p>
              <p className="font-mono text-xs text-text-secondary" data-font-status>
                Fonts: {fonts.length ? fonts.map((font) => `${font.family} ${font.weight}:${font.status}`).join(" · ") : "loading"}
              </p>
              <div className="flex flex-wrap gap-3">
                <Button size="small" variant="secondary" onClick={() => router.back()}>
                  Back
                </Button>
                <Button size="small" variant="secondary" onClick={() => router.forward()}>
                  Forward
                </Button>
                <Button
                  size="small"
                  variant="secondary"
                  onClick={() =>
                    navigate("simulator", {
                      query: { network: "TRC20", mode: "local" },
                      state: { source: "adapter-harness" },
                    })
                  }
                >
                  Route with query/state
                </Button>
                <Button
                  size="small"
                  variant="secondary"
                  onClick={async () => {
                    const result = await copyText("SIM-2026-001");
                    setStatus(result.copied ? "Copied SIM-2026-001" : `Clipboard blocked: ${result.reason}`);
                  }}
                >
                  Copy reference
                </Button>
              </div>
            </Card>

            <Section eyebrow="Tokens" title="Colour and typography">
              <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
                {Object.entries(colorTokens.light).map(([name, value]) => (
                  <Card key={name} variant="compact">
                    <div
                      className="h-10 rounded-md border border-border"
                      style={{ backgroundColor: value }}
                    />
                    <p className="mt-3 text-xs font-semibold uppercase tracking-wider text-text-secondary">
                      {name}
                    </p>
                    <p className="mt-1 font-mono text-xs font-semibold text-text-primary">{value}</p>
                  </Card>
                ))}
              </div>
              <Card variant="padded" className="space-y-4">
                <p className="font-display text-4xl font-bold tracking-tight sm:text-5xl">
                  Space Grotesk display
                </p>
                <p className="font-display text-3xl font-bold sm:text-4xl">Page heading</p>
                <p className="font-display text-2xl font-bold">Section heading</p>
                <p className="text-sm leading-relaxed text-text-secondary">
                  Plus Jakarta Sans body text for simulator guidance, settings, documentation, and
                  support content.
                </p>
                <p className="font-mono text-xs font-semibold uppercase tracking-wider text-accent">
                  JetBrains Mono · SIM-REFERENCE · 1,000
                </p>
              </Card>
            </Section>

            <Section eyebrow="Controls" title="Buttons and states">
              <Card variant="padded" className="space-y-6">
                <div className="flex flex-wrap items-center gap-3">
                  <Button>Primary</Button>
                  <Button variant="secondary">Secondary</Button>
                  <Button variant="ghost">Ghost</Button>
                  <Button variant="success">Success</Button>
                  <Button variant="error">Error</Button>
                  <Button disabled>Disabled</Button>
                </div>
                <div className="flex flex-wrap items-center gap-3">
                  <Button size="compact" variant="secondary">Compact</Button>
                  <Button size="small">Small</Button>
                  <Button size="medium">Medium</Button>
                  <Button size="large">Large</Button>
                  <AdapterLink href="#/docs" appearance="button" variant="secondary">
                    Button link
                  </AdapterLink>
                  <AdapterLink href="#/docs" appearance="text">
                    Text link
                  </AdapterLink>
                  <AdapterLink
                    href="https://example.com/tetherlab"
                    appearance="text"
                    onExternalOpen={externalStatus}
                  >
                    External link
                  </AdapterLink>
                  <AdapterLink
                    href="javascript:alert(1)"
                    appearance="text"
                    onExternalOpen={externalStatus}
                  >
                    Unsafe link blocked
                  </AdapterLink>
                </div>
                <div className="flex flex-wrap items-center gap-3">
                  <IconButton aria-label="Search"><Search className="h-5 w-5" /></IconButton>
                  <IconButton variant="bordered" aria-label="Copy reference">
                    <Copy className="h-5 w-5" />
                  </IconButton>
                  <span className="inline-flex items-center gap-2 text-sm text-success">
                    <Check className="h-4 w-4" /> Verified state
                  </span>
                  <Badge>SIMULATED</Badge>
                  <Badge variant="warning">TESTNET READ-ONLY</Badge>
                  <Badge variant="count">3</Badge>
                </div>
                <div className="space-y-2">
                  <Feedback tone="error">Error feedback uses the original text-error pattern.</Feedback>
                  <Feedback tone="success">Success feedback uses the original text-success pattern.</Feedback>
                  <Feedback tone="warning">Warning feedback uses the original text-warning pattern.</Feedback>
                  <Feedback tone="info">Info feedback uses the original text-info pattern.</Feedback>
                </div>
              </Card>
            </Section>

            <Section eyebrow="Forms" title="Inputs and form card">
              <FormCard onSubmit={(event) => event.preventDefault()}>
                <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                  <Field label="Email" htmlFor="adapter-email">
                    <Input id="adapter-email" type="email" placeholder="name@example.com" />
                  </Field>
                  <Field label="Network" htmlFor="adapter-network" labelSize="compact">
                    <Select id="adapter-network" defaultValue="TRC20">
                      <option>TRC20</option>
                      <option>ERC20</option>
                      <option>BEP20</option>
                    </Select>
                  </Field>
                  <Field label="Simulation reference" htmlFor="adapter-reference" labelSize="compact">
                    <Input id="adapter-reference" variant="backgroundMono" defaultValue="SIM-2026-001" />
                  </Field>
                  <Field label="Demo credits" htmlFor="adapter-credits" labelSize="compact">
                    <Input id="adapter-credits" variant="backgroundMono" defaultValue="60" />
                  </Field>
                </div>
                <Field label="Support message" htmlFor="adapter-message">
                  <Textarea id="adapter-message" variant="background" rows={3} placeholder="Describe the issue" />
                </Field>
                <label className="flex items-center gap-2 text-sm text-text-secondary">
                  <Checkbox defaultChecked /> I understand simulated values are fictional.
                </label>
                <div className="flex flex-wrap gap-3">
                  <Button size="small" type="submit">Save settings</Button>
                  <Button size="small" variant="secondary" type="button">Cancel</Button>
                </div>
              </FormCard>
            </Section>

            <Section eyebrow="Data" title="Cards, statistics, and table">
              <div className="grid grid-cols-2 gap-4 sm:grid-cols-4">
                <StatCard label="Demo credits" value="1,250" />
                <StatCard label="Simulation runs" value="42" />
                <StatCard label="Simulated volume" value="25,000" />
                <StatCard label="Account status" value="ACTIVE" />
              </div>
              <TableWrapper>
                <Table>
                  <TableHead>
                    <tr>
                      <TableHeaderCell>Reference</TableHeaderCell>
                      <TableHeaderCell>Network</TableHeaderCell>
                      <TableHeaderCell>Status</TableHeaderCell>
                      <TableHeaderCell align="right">Simulated amount</TableHeaderCell>
                    </tr>
                  </TableHead>
                  <TableBody>
                    {[
                      ["SIM-2026-001", "TRC20", "COMPLETED", "1,000"],
                      ["SIM-2026-002", "ERC20", "COMPLETED", "5,000"],
                      ["SIM-2026-003", "BEP20", "PENDING", "1,000"],
                    ].map(([reference, network, rowStatus, amount]) => (
                      <tr key={reference}>
                        <TableCell className="font-mono font-semibold text-accent">{reference}</TableCell>
                        <TableCell className="font-mono text-xs">{network}</TableCell>
                        <TableCell className="font-mono text-xs text-text-secondary">{rowStatus}</TableCell>
                        <TableCell align="right" className="font-mono">{amount}</TableCell>
                      </tr>
                    ))}
                  </TableBody>
                </Table>
              </TableWrapper>
            </Section>

            <Section eyebrow="Layouts" title="Account and admin grids">
              <AccountLayout
                navigation={
                  <AdapterSidebarNavigation
                    route={route}
                    navigate={navigate}
                    variant="account"
                    ariaLabel="TetherLab account sections"
                    onExternalOpen={externalStatus}
                  />
                }
              >
                <Card variant="padded">
                  <PageHeader
                    titleSize="section"
                    title="Demo Wallet"
                    description="AccountLayout uses the original card-sidebar conventions."
                  />
                </Card>
              </AccountLayout>
              <AdminLayout
                eyebrow="TETHERLAB Administration"
                identity="Adapter fixture · Phase 2"
                badge={<Badge variant="warning">Design system only</Badge>}
                navigation={
                  <AdapterSidebarNavigation
                    route={route}
                    navigate={navigate}
                    ariaLabel="TetherLab sections"
                    eyebrow="TetherLab"
                    onExternalOpen={externalStatus}
                  />
                }
              >
                <div className="space-y-6">
                  <PageHeader
                    titleSize="section"
                    title="USDT Simulator"
                    description="All eleven TetherLab sections use the original card-sidebar conventions."
                  />
                  <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                    <StatCard accountPadding label="TRC20 package" value="1,000" detail="60 demo credits" />
                    <StatCard accountPadding label="ERC20 package" value="1,000" detail="75 demo credits" />
                    <StatCard accountPadding label="BEP20 package" value="1,000" detail="55 demo credits" />
                  </div>
                  <EmptyState
                    compact
                    title="No simulation selected"
                    description="Empty states preserve the original flat bordered surface."
                    action={<Button size="medium">Start simulation</Button>}
                  />
                </div>
              </AdminLayout>
            </Section>

            <Section eyebrow="States" title="Loading and error">
              <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                <Card variant="default" className="overflow-hidden">
                  <LoadingState />
                </Card>
                <Card variant="default" className="overflow-hidden">
                  <ErrorState
                    message="The adapter fixture could not be loaded."
                    action={<Button>Try again</Button>}
                  />
                </Card>
              </div>
            </Section>
          </Container>
        )}
      </main>

      <AdapterFooter
        route={route}
        navigate={navigate}
        onExternalOpen={externalStatus}
        brand={
          <p className="font-display text-xl font-bold tracking-tight text-text-primary">TETHERLAB</p>
        }
        description="Educational USDT testnet and local-simulation software. Simulated values are fictional and have no cash value."
        columns={[
          {
            title: "Product",
            links: [
              { label: "Overview", href: "#/overview" },
              { label: "USDT Simulator", href: "#/simulator" },
              { label: "Networks", href: "#/networks" },
            ],
          },
          {
            title: "Support",
            links: [
              { label: "Documentation", href: "#/docs" },
              { label: "Help & Support", href: "#/support" },
              { label: "Settings", href: "#/settings" },
            ],
          },
          {
            title: "Modes",
            links: [
              { label: "Local Simulation", href: "#/overview" },
              { label: "Testnet", href: "#/networks" },
              { label: "Demo Wallet", href: "#/wallet" },
            ],
          },
        ]}
        bottomLeft="© 2026 TETHERLAB. All rights reserved."
        bottomRight="LOCAL SIMULATION · FICTIONAL VALUES"
      />
    </div>
  );
}
