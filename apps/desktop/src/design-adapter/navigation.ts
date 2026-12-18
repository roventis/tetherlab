import type { NavigationItem } from "@tetherlab/design-system";
import {
  buildHashRoute,
  isDesktopRouteId,
  type DesktopRouteId,
  type RouteLocation,
} from "./router.ts";

export const TETHERLAB_SECTIONS: ReadonlyArray<{
  id: DesktopRouteId;
  label: string;
  parent?: DesktopRouteId;
}> = [
  { id: "overview", label: "Overview" },
  { id: "simulator", label: "USDT Simulator" },
  { id: "networks", label: "Networks" },
  { id: "wallet", label: "Demo Wallet" },
  { id: "payments", label: "Crypto Payments" },
  { id: "transactions", label: "Transactions" },
  { id: "deposits", label: "Deposit History", parent: "transactions" },
  { id: "notifications", label: "Notifications" },
  { id: "docs", label: "Documentation" },
  { id: "settings", label: "Settings" },
  { id: "support", label: "Help & Support", parent: "docs" },
];

export function parentRoute(id: DesktopRouteId | null): DesktopRouteId | null {
  if (!id) return null;
  return TETHERLAB_SECTIONS.find((section) => section.id === id)?.parent ?? null;
}

export function isNavigationActive(
  itemId: DesktopRouteId,
  route: Pick<RouteLocation, "id">,
  includeParent = true,
): boolean {
  return route.id === itemId || (includeParent && parentRoute(route.id) === itemId);
}

export function navigationItems(
  route: Pick<RouteLocation, "id">,
  ids: readonly DesktopRouteId[] = TETHERLAB_SECTIONS.map((section) => section.id),
): NavigationItem[] {
  return ids.map((id) => {
    const section = TETHERLAB_SECTIONS.find((candidate) => candidate.id === id)!;
    return {
      label: section.label,
      href: buildHashRoute(id),
      active: isNavigationActive(id, route),
    };
  });
}

export function routeIdFromHref(href: string): DesktopRouteId | null {
  const first = href.replace(/^#\/?/, "").split(/[?/]/, 1)[0] ?? "";
  return isDesktopRouteId(first) ? first : null;
}
