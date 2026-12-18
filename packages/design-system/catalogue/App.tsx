import {
  AdminLayout,
  Badge,
  Button,
  ButtonLink,
  Card,
  Checkbox,
  Check,
  Container,
  Copy,
  DesktopNavigation,
  EmptyState,
  ErrorState,
  Eyebrow,
  Feedback,
  Field,
  Footer,
  FormCard,
  IconButton,
  Input,
  LoadingState,
  MobileNavigation,
  PageHeader,
  Search,
  Select,
  SidebarNavigation,
  StatCard,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeaderCell,
  TableWrapper,
  Textarea,
  TextLink,
  TopHeader,
  colorTokens,
} from "../src/index";

const sections = [
  "Overview",
  "USDT Simulator",
  "Networks",
  "Demo Wallet",
  "Crypto Payments",
  "Transactions",
  "Deposit History",
  "Notifications",
  "Documentation",
  "Settings",
  "Help & Support",
];

const navItems = sections.slice(0, 5).map((label, index) => ({
  label,
  href: `#${label.toLowerCase().replaceAll(" ", "-")}`,
  active: index === 0,
}));

const sidebarItems = sections.map((label, index) => ({
  label,
  href: `#${label.toLowerCase().replaceAll(" ", "-")}`,
  active: index === 1,
}));

function Section({
  eyebrow,
  title,
  children,
}: {
  eyebrow: string;
  title: string;
  children: React.ReactNode;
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

export function Catalogue() {
  return (
    <div className="flex min-h-screen flex-col bg-background text-text-primary">
      <TopHeader
        brand={
          <a
            href="#overview"
            className="font-display text-xl font-bold tracking-tight text-text-primary focus-visible:outline-2 focus-visible:outline-accent"
          >
            TETHERLAB
          </a>
        }
        navigation={<DesktopNavigation items={navItems} />}
        actions={
          <>
            <IconButton aria-label="Search documentation">
              <Search className="h-5 w-5" />
            </IconButton>
            <div className="hidden items-center gap-2 sm:flex">
              <a
                href="#settings"
                className="rounded-md px-3 py-2 text-sm font-semibold text-text-secondary hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent"
              >
                Sign in
              </a>
              <a
                href="#overview"
                className="rounded-md bg-accent px-3.5 py-2 text-sm font-semibold text-white hover:opacity-90 focus-visible:outline-2 focus-visible:outline-accent"
              >
                Register
              </a>
            </div>
          </>
        }
        mobileNavigation={<MobileNavigation items={sidebarItems} />}
      />

      <main className="flex-1">
        <Container className="space-y-16 py-12">
          <PageHeader
            eyebrow="Phase 1 · Design system only"
            title="Original design, separate product"
            description="TetherLab catalogue fixture using the extracted SWIPECHAIN tokens, typography, components, states, spacing, and responsive conventions. No marketplace content or branding is included."
            action={<Badge variant="warning">LOCAL SIMULATION · FICTIONAL</Badge>}
          />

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
                <ButtonLink href="#documentation" variant="secondary">Button link</ButtonLink>
                <TextLink href="#documentation">Text link</TextLink>
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <IconButton aria-label="Search"><Search className="h-5 w-5" /></IconButton>
                <IconButton variant="bordered" aria-label="Copy reference"><Copy className="h-5 w-5" /></IconButton>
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
            <FormCard>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <Field label="Email" htmlFor="catalogue-email">
                  <Input id="catalogue-email" type="email" placeholder="name@example.com" />
                </Field>
                <Field label="Network" htmlFor="catalogue-network" labelSize="compact">
                  <Select id="catalogue-network" defaultValue="TRC20">
                    <option>TRC20</option>
                    <option>ERC20</option>
                    <option>BEP20</option>
                  </Select>
                </Field>
                <Field label="Simulation reference" htmlFor="catalogue-reference" labelSize="compact">
                  <Input id="catalogue-reference" variant="backgroundMono" defaultValue="SIM-2026-001" />
                </Field>
                <Field label="Demo credits" htmlFor="catalogue-credits" labelSize="compact">
                  <Input id="catalogue-credits" variant="backgroundMono" defaultValue="60" />
                </Field>
              </div>
              <Field label="Support message" htmlFor="catalogue-message">
                <Textarea id="catalogue-message" variant="background" rows={3} placeholder="Describe the issue" />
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
                  ].map(([reference, network, status, amount]) => (
                    <tr key={reference}>
                      <TableCell className="font-mono font-semibold text-accent">{reference}</TableCell>
                      <TableCell className="font-mono text-xs">{network}</TableCell>
                      <TableCell className="font-mono text-xs text-text-secondary">{status}</TableCell>
                      <TableCell align="right" className="font-mono">{amount}</TableCell>
                    </tr>
                  ))}
                </TableBody>
              </Table>
            </TableWrapper>
          </Section>

          <Section eyebrow="Layouts" title="Card sidebar and admin grid">
            <AdminLayout
              eyebrow="TETHERLAB Administration"
              identity="Catalogue fixture · Phase 1"
              badge={<Badge variant="warning">Design system only</Badge>}
              navigation={
                <SidebarNavigation
                  ariaLabel="TetherLab sections"
                  eyebrow="TetherLab"
                  items={sidebarItems}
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
                  message="The catalogue fixture could not be loaded."
                  action={<Button>Try again</Button>}
                />
              </Card>
            </div>
          </Section>
        </Container>
      </main>

      <Footer
        brand={
          <p className="font-display text-xl font-bold tracking-tight text-text-primary">TETHERLAB</p>
        }
        description="Educational USDT testnet and local-simulation software. Simulated values are fictional and have no cash value."
        columns={[
          {
            title: "Product",
            links: [
              { label: "Overview", href: "#overview" },
              { label: "USDT Simulator", href: "#usdt-simulator" },
              { label: "Networks", href: "#networks" },
            ],
          },
          {
            title: "Support",
            links: [
              { label: "Documentation", href: "#documentation" },
              { label: "Help & Support", href: "#help-support" },
              { label: "Settings", href: "#settings" },
            ],
          },
          {
            title: "Modes",
            links: [
              { label: "Local Simulation", href: "#overview" },
              { label: "Testnet", href: "#networks" },
              { label: "Demo Wallet", href: "#demo-wallet" },
            ],
          },
        ]}
        bottomLeft="© 2026 TETHERLAB. All rights reserved."
        bottomRight="LOCAL SIMULATION · FICTIONAL VALUES"
      />
    </div>
  );
}
