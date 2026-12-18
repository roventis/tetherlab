import { Button, NotFoundState } from "@tetherlab/design-system";
import { useApp, useAsync } from "./lib/core";
import { Shell } from "./components/Shell";
import { TitleBar } from "./components/TitleBar";
import { Skeleton } from "./components/ui";
import { useHashRoute } from "./design-adapter";
import { AuthPage } from "./pages/Auth";
import { NetworksPage, OverviewPage, SimulatorPage } from "./pages/Core";
import { DepositsPage, PaymentsPage, TransactionsPage, WalletPage } from "./pages/Account";
import { DocsPage, NotificationsPage, SettingsPage, SupportPage } from "./pages/Misc";

export function App() {
  const { user, booting, api, refreshTick } = useApp();
  const { route, navigate } = useHashRoute();
  const notifications = useAsync(
    () => (user ? api.notifications({ page_size: 50 }) : Promise.resolve(null)),
    [user?.id, refreshTick],
  );
  const unread = notifications.data?.items.filter((item) => !item.read).length ?? 0;

  if (booting) {
    return (
      <div className="flex min-h-screen flex-col bg-background text-text-primary">
        <TitleBar />
        <main className="flex flex-1 items-center justify-center px-4 py-12">
          <div className="w-full max-w-md space-y-4 text-center">
            <div className="mx-auto flex h-11 w-11 items-center justify-center rounded-md bg-accent font-mono text-lg font-semibold text-white">₮</div>
            <h1 className="font-display text-3xl font-bold text-text-primary">TETHERLAB</h1>
            <p className="text-sm text-text-secondary">Educational USDT simulator</p>
            <Skeleton className="h-2 w-full" />
            <p role="status" className="text-sm text-text-secondary">Loading your local simulation workspace…</p>
          </div>
        </main>
      </div>
    );
  }

  if (!user) {
    return (
      <div className="flex min-h-screen flex-col bg-background">
        <TitleBar />
        <div className="min-h-0 flex-1 overflow-y-auto">
          <AuthPage />
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-screen flex-col bg-background">
      <TitleBar />
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Shell route={route} navigate={navigate} unread={unread}>
          {route.id === "overview" && <OverviewPage navigate={navigate} />}
          {route.id === "simulator" && <SimulatorPage />}
          {route.id === "networks" && <NetworksPage />}
          {route.id === "wallet" && <WalletPage />}
          {route.id === "payments" && <PaymentsPage />}
          {route.id === "transactions" && <TransactionsPage />}
          {route.id === "deposits" && <DepositsPage />}
          {route.id === "notifications" && <NotificationsPage />}
          {route.id === "docs" && <DocsPage />}
          {route.id === "settings" && <SettingsPage />}
          {route.id === "support" && <SupportPage />}
          {!route.found && (
            <NotFoundState
              message="The requested TetherLab section could not be located."
              action={<Button variant="primary" onClick={() => navigate("overview")}>Go to Overview</Button>}
            />
          )}
        </Shell>
      </div>
    </div>
  );
}
