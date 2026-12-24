import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type AnchorHTMLAttributes,
  type MouseEvent,
  type ReactNode,
} from "react";
import {
  ButtonLink,
  DesktopNavigation,
  Footer,
  MobileNavigation,
  SidebarNavigation,
  TextLink,
  type FooterColumnData,
  type NavigationItem,
} from "@tetherlab/design-system";
import { navigationItems, routeIdFromHref } from "./navigation.ts";
import {
  classifyHref,
  createHashRouter,
  type DesktopRouteId,
  type HashRouter,
  type NavigateOptions,
  type RouteLocation,
} from "./router.ts";
import { openExternalLink, type ExternalOpenResult } from "./runtime.ts";

export function useHashRoute(router?: HashRouter) {
  const activeRouter = useMemo(() => router ?? createHashRouter(window), [router]);
  const [route, setRoute] = useState<RouteLocation>(() => activeRouter.current());

  useEffect(() => activeRouter.subscribe(setRoute), [activeRouter]);

  const navigate = useCallback(
    (id: DesktopRouteId, options?: NavigateOptions) => {
      setRoute(activeRouter.navigate(id, options));
    },
    [activeRouter],
  );

  return { route, navigate, router: activeRouter };
}

export interface AdapterLinkProps
  extends Omit<AnchorHTMLAttributes<HTMLAnchorElement>, "href"> {
  href: string;
  appearance?: "plain" | "button" | "text";
  variant?: "primary" | "secondary" | "secondarySurface" | "ghost" | "success" | "error";
  size?: "compact" | "small" | "default" | "medium" | "large" | "auth";
  onInternalNavigate?: (route: RouteLocation) => void;
  onExternalOpen?: (result: ExternalOpenResult) => void;
  externalOpener?: (href: string) => boolean;
}

export function AdapterLink({
  href,
  appearance = "plain",
  variant,
  size,
  onClick,
  onInternalNavigate,
  onExternalOpen,
  externalOpener,
  children,
  ...props
}: AdapterLinkProps) {
  const classified = classifyHref(href);
  const external = classified.kind === "external";
  const unsafe = classified.kind === "unsafe";

  const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(event);
    if (event.defaultPrevented) return;
    if (unsafe) {
      event.preventDefault();
      onExternalOpen?.({ opened: false, href, reason: classified.reason });
      return;
    }
    if (external) {
      event.preventDefault();
      onExternalOpen?.(openExternalLink(classified.href, { opener: externalOpener }));
      return;
    }
    if (classified.kind === "internal" && classified.route) {
      event.preventDefault();
      const router = createHashRouter(window);
      if (classified.route.id) {
        onInternalNavigate?.(
          router.navigate(classified.route.id, {
            query: classified.route.query,
            rest: classified.route.rest,
          }),
        );
      } else {
        window.history.pushState(null, "", classified.href);
        window.dispatchEvent(new HashChangeEvent("hashchange"));
        onInternalNavigate?.(classified.route);
      }
    }
  };

  const shared = {
    ...props,
    href: unsafe ? "#" : classified.href,
    onClick: handleClick,
    "data-link-kind": classified.kind,
    "data-external": external || undefined,
    "data-blocked": unsafe || undefined,
    target: external ? "_blank" : props.target,
    rel: external ? "noopener noreferrer" : props.rel,
  };

  if (appearance === "button") {
    return (
      <ButtonLink {...shared} variant={variant} size={size}>
        {children}
      </ButtonLink>
    );
  }
  if (appearance === "text") {
    return <TextLink {...shared}>{children}</TextLink>;
  }
  return <a {...shared}>{children}</a>;
}

export function useAdapterNavigation(
  route: RouteLocation,
  navigate: (id: DesktopRouteId, options?: NavigateOptions) => void,
  onExternalOpen?: (result: ExternalOpenResult) => void,
) {
  const onNavigate = useCallback(
    (item: NavigationItem) => {
      const classified = classifyHref(item.href);
      if (classified.kind === "external" || item.external) {
        onExternalOpen?.(openExternalLink(item.href));
        return;
      }
      const id = routeIdFromHref(item.href);
      if (id) navigate(id, { query: classified.route?.query, rest: classified.route?.rest });
    },
    [navigate, onExternalOpen],
  );
  return {
    items: navigationItems(route),
    onNavigate,
  };
}

export function AdapterDesktopNavigation(props: {
  route: RouteLocation;
  navigate: (id: DesktopRouteId, options?: NavigateOptions) => void;
  ids?: readonly DesktopRouteId[];
  onExternalOpen?: (result: ExternalOpenResult) => void;
}) {
  const { onNavigate } = useAdapterNavigation(props.route, props.navigate, props.onExternalOpen);
  return (
    <DesktopNavigation
      items={navigationItems(props.route, props.ids)}
      onNavigate={onNavigate}
    />
  );
}

export function AdapterMobileNavigation(props: {
  route: RouteLocation;
  navigate: (id: DesktopRouteId, options?: NavigateOptions) => void;
  footer?: ReactNode;
  onExternalOpen?: (result: ExternalOpenResult) => void;
}) {
  const { items, onNavigate } = useAdapterNavigation(
    props.route,
    props.navigate,
    props.onExternalOpen,
  );
  return <MobileNavigation items={items} footer={props.footer} onNavigate={onNavigate} />;
}

export function AdapterSidebarNavigation(props: {
  route: RouteLocation;
  navigate: (id: DesktopRouteId, options?: NavigateOptions) => void;
  variant?: "account" | "admin";
  eyebrow?: ReactNode;
  ariaLabel: string;
  onExternalOpen?: (result: ExternalOpenResult) => void;
}) {
  const { items, onNavigate } = useAdapterNavigation(
    props.route,
    props.navigate,
    props.onExternalOpen,
  );
  return (
    <SidebarNavigation
      items={items}
      variant={props.variant}
      eyebrow={props.eyebrow}
      ariaLabel={props.ariaLabel}
      onNavigate={onNavigate}
    />
  );
}

export function AdapterFooter(props: {
  route: RouteLocation;
  navigate: (id: DesktopRouteId, options?: NavigateOptions) => void;
  brand?: ReactNode;
  description?: ReactNode;
  columns?: FooterColumnData[];
  bottomLeft?: ReactNode;
  bottomRight?: ReactNode;
  onExternalOpen?: (result: ExternalOpenResult) => void;
}) {
  const { onNavigate } = useAdapterNavigation(props.route, props.navigate, props.onExternalOpen);
  return (
    <Footer
      brand={props.brand}
      description={props.description}
      columns={props.columns}
      bottomLeft={props.bottomLeft}
      bottomRight={props.bottomRight}
      onNavigate={onNavigate}
    />
  );
}
