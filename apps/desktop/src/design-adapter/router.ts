export const DESKTOP_ROUTE_IDS = [
  "overview",
  "simulator",
  "networks",
  "wallet",
  "payments",
  "transactions",
  "deposits",
  "notifications",
  "docs",
  "settings",
  "support",
] as const;

export type DesktopRouteId = (typeof DESKTOP_ROUTE_IDS)[number];
export type RouteQuery = Record<string, string>;

export interface RouteLocation {
  id: DesktopRouteId | null;
  found: boolean;
  path: string;
  rest: string[];
  query: RouteQuery;
  state: unknown;
  hash: string;
}

export type HrefKind = "internal" | "external" | "unsafe" | "fragment";

export interface ClassifiedHref {
  kind: HrefKind;
  href: string;
  route?: RouteLocation;
  reason?: string;
}

const routeSet = new Set<string>(DESKTOP_ROUTE_IDS);
const safeExternalProtocols = new Set(["https:", "http:", "mailto:", "tel:"]);

function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function isDesktopRouteId(value: string): value is DesktopRouteId {
  return routeSet.has(value);
}

export function buildHashRoute(
  id: DesktopRouteId,
  query: RouteQuery = {},
  rest: string[] = [],
): string {
  const path = [id, ...rest.map((part) => encodeURIComponent(part))].join("/");
  const params = new URLSearchParams(query);
  const suffix = params.size ? `?${params.toString()}` : "";
  return `#/${path}${suffix}`;
}

export function parseHashRoute(hash: string, state: unknown = null): RouteLocation {
  const raw = hash.startsWith("#") ? hash.slice(1) : hash;
  const normalized = raw.startsWith("/") ? raw.slice(1) : raw;
  if (!normalized) {
    return {
      id: "overview",
      found: true,
      path: "/overview",
      rest: [],
      query: {},
      state,
      hash: "#/overview",
    };
  }

  const [pathPart = "", queryPart = ""] = normalized.split("?", 2);
  const segments = pathPart.split("/").filter(Boolean).map(safeDecode);
  const first = segments[0] ?? "overview";
  const id = isDesktopRouteId(first) ? first : null;
  const query = Object.fromEntries(new URLSearchParams(queryPart).entries());
  return {
    id,
    found: id !== null,
    path: `/${segments.join("/")}`,
    rest: segments.slice(1),
    query,
    state,
    hash: hash.startsWith("#") ? hash : `#${hash}`,
  };
}

export function classifyHref(href: string): ClassifiedHref {
  const value = href.trim();
  if (!value) return { kind: "unsafe", href, reason: "Empty href" };
  if (value.startsWith("#/") || value === "#" || value === "#/") {
    return { kind: "internal", href: value, route: parseHashRoute(value) };
  }
  if (value.startsWith("#")) {
    const legacy = value.slice(1).split(/[?/]/, 1)[0] ?? "";
    if (isDesktopRouteId(legacy)) {
      return { kind: "internal", href: value, route: parseHashRoute(value) };
    }
    return { kind: "fragment", href: value };
  }
  if (value.startsWith("//")) {
    return { kind: "external", href: `https:${value}` };
  }
  if (value.startsWith("/") || value.startsWith("./") || value.startsWith("../")) {
    const url = new URL(value, "https://tetherlab.local/");
    const first = url.pathname.split("/").filter(Boolean)[0] ?? "overview";
    if (isDesktopRouteId(first)) {
      const hash = `#${url.pathname}${url.search}`;
      return { kind: "internal", href: hash, route: parseHashRoute(hash) };
    }
    return { kind: "unsafe", href, reason: "Unknown internal path" };
  }

  try {
    const url = new URL(value);
    if (safeExternalProtocols.has(url.protocol)) {
      return { kind: "external", href: url.toString() };
    }
    return { kind: "unsafe", href, reason: `Blocked URL scheme ${url.protocol}` };
  } catch {
    return { kind: "unsafe", href, reason: "Malformed URL" };
  }
}

export interface HashRouterWindow {
  location: { hash: string };
  history: {
    state: unknown;
    pushState(state: unknown, title: string, url?: string | null): void;
    replaceState(state: unknown, title: string, url?: string | null): void;
    back(): void;
    forward(): void;
  };
  addEventListener(type: string, listener: () => void): void;
  removeEventListener(type: string, listener: () => void): void;
}

export interface NavigateOptions {
  query?: RouteQuery;
  rest?: string[];
  state?: unknown;
  replace?: boolean;
}

export function createHashRouter(win: HashRouterWindow) {
  const current = () => parseHashRoute(win.location.hash, win.history.state);
  const navigate = (id: DesktopRouteId, options: NavigateOptions = {}) => {
    const hash = buildHashRoute(id, options.query, options.rest);
    const state = options.state ?? null;
    if (options.replace) win.history.replaceState(state, "", hash);
    else win.history.pushState(state, "", hash);
    return parseHashRoute(hash, state);
  };
  const subscribe = (listener: (route: RouteLocation) => void) => {
    const notify = () => listener(current());
    win.addEventListener("hashchange", notify);
    win.addEventListener("popstate", notify);
    return () => {
      win.removeEventListener("hashchange", notify);
      win.removeEventListener("popstate", notify);
    };
  };
  return {
    current,
    navigate,
    subscribe,
    back: () => win.history.back(),
    forward: () => win.history.forward(),
  };
}

export type HashRouter = ReturnType<typeof createHashRouter>;
