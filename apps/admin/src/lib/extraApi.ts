import type { TetherLabApi } from "@tetherlab/shared";

/**
 * v0.1.20 admin endpoints (subscriptions + messages). The shared client
 * package is owned elsewhere, so these call the client's public
 * `request()` with the exact contract paths — same auth/refresh/retry
 * behaviour as every typed admin method.
 */

export interface SubscriptionPlanRow {
  id: string;
  name: string;
  tier?: string | null;
  duration_days: number;
  price_amount?: string | number | null;
  price_currency?: string | null;
  price_usdt?: string | number | null;
  price_credits?: string | number | null;
  credits_included?: number | null;
  features?: string[] | string | null;
  description?: string | null;
  popular?: boolean | number | null;
  active: boolean | number;
  sort_order?: number | null;
}

export interface PlanBody {
  name: string;
  tier: string;
  duration_days: number;
  price_amount: string;
  price_currency: string;
  price_usdt: number;
  price_credits: number;
  credits_included: number;
  features: string[];
  description: string;
  popular: boolean;
  active: boolean;
  sort_order: number;
}

export interface UserSubscriptionRow {
  id: string;
  user_id: string;
  user_name?: string | null;
  user_email?: string | null;
  plan_id: string;
  plan_name?: string | null;
  status: string;
  source?: string | null;
  credits_paid?: number | null;
  started_at?: string | null;
  expires_at?: string | null;
}

export interface MessageThreadRow {
  user_id: string;
  user_name?: string | null;
  user_email?: string | null;
  last_body?: string | null;
  last_at?: string | null;
  unread?: number | null;
  registration_ip?: string | null;
  last_seen_ip?: string | null;
  geo_country?: string | null;
  geo_region?: string | null;
  geo_city?: string | null;
  last_device?: unknown;
}

export interface ChatMessageRow {
  id: string;
  sender: string;
  body: string;
  created_at: string;
  read_by_user?: boolean | number | null;
  read_by_admin?: boolean | number | null;
}

export interface ThreadDetail {
  messages: ChatMessageRow[];
  user?: Record<string, unknown> | null;
}

/** Pending-order review (POST /admin/orders/{id}/review). The shared
 *  SimulationStatus type predates "pending", so status stays string. */
export type OrderReviewAction = "complete" | "reject";

export interface OrderRow {
  id: string;
  reference: string;
  user_id: string;
  product_name: string;
  network: string;
  simulated_usdt_amount: number;
  demo_credits_spent: number;
  status: string; // pending | completed | refunded | failed
  created_at: string;
}

export interface OrderReviewResponse {
  run: OrderRow;
  wallet?: { user_id: string; demo_credit_balance: number } | null;
}

/** In-app F USDT transfer (v0.1.45) in admin user detail. Amounts are
 *  USDT (credits), in-app only — never on-chain. The shared
 *  AdminUserDetail type predates these fields, so Admin.tsx reads them
 *  through these local types. */
export interface TransferRow {
  id: string;
  reference: string;
  direction: "sent" | "received";
  counterparty_name?: string | null;
  counterparty_email?: string | null;
  amount: number;
  source: "holding" | "balance";
  network?: string | null;
  status: string;
  created_at: string;
}

export interface NetworkHoldingRow {
  network: string;
  amount: number;
  orders: number;
}

/** Accept {items}, {plans}/{subscriptions}/{threads}, or a bare array. */
export function unwrapList<T>(data: unknown, ...keys: string[]): T[] {
  if (Array.isArray(data)) return data as T[];
  if (data && typeof data === "object") {
    for (const key of [...keys, "items", "data"]) {
      const value = (data as Record<string, unknown>)[key];
      if (Array.isArray(value)) return value as T[];
    }
  }
  return [];
}

export const asBool = (v: unknown): boolean => v === true || v === 1 || v === "1" || v === "true";

export function featuresList(features: SubscriptionPlanRow["features"]): string[] {
  if (Array.isArray(features)) return features.map(String).filter(Boolean);
  if (typeof features === "string") {
    const trimmed = features.trim();
    if (!trimmed) return [];
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (Array.isArray(parsed)) return parsed.map(String).filter(Boolean);
    } catch { /* plain text lines below */ }
    return trimmed.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  }
  return [];
}

export function deviceText(device: unknown): string {
  if (!device) return "—";
  if (typeof device === "string") return device || "—";
  if (typeof device === "object") {
    const d = device as Record<string, unknown>;
    const parts = [
      d.device_name,
      d.os && `${String(d.os)}${d.os_version ? ` ${String(d.os_version)}` : ""}`,
      d.app_version && `app ${String(d.app_version)}`,
      d.arch,
      d.screen,
    ].filter(Boolean).map(String);
    return parts.length ? parts.join(" · ") : "—";
  }
  return String(device);
}

const enc = encodeURIComponent;

export const extraApi = {
  plans: (api: TetherLabApi) =>
    api.request<unknown>("GET", "/admin/subscription-plans")
      .then((d) => unwrapList<SubscriptionPlanRow>(d, "plans")),
  createPlan: (api: TetherLabApi, body: PlanBody) =>
    api.request<unknown>("POST", "/admin/subscription-plans", body),
  updatePlan: (api: TetherLabApi, id: string, body: Partial<PlanBody>) =>
    api.request<unknown>("PATCH", `/admin/subscription-plans/${enc(id)}`, body),
  deletePlan: (api: TetherLabApi, id: string) =>
    api.request<unknown>("DELETE", `/admin/subscription-plans/${enc(id)}`),

  subscriptions: (api: TetherLabApi) =>
    api.request<unknown>("GET", "/admin/subscriptions")
      .then((d) => unwrapList<UserSubscriptionRow>(d, "subscriptions")),
  assignSubscription: (api: TetherLabApi, user_id: string, plan_id: string) =>
    api.request<unknown>("POST", "/admin/subscriptions", { user_id, plan_id }),
  extendSubscription: (api: TetherLabApi, id: string, days: number) =>
    api.request<unknown>("POST", `/admin/subscriptions/${enc(id)}/extend`, { days }),
  cancelSubscription: (api: TetherLabApi, id: string) =>
    api.request<unknown>("POST", `/admin/subscriptions/${enc(id)}/cancel`, {}),

  threads: (api: TetherLabApi) =>
    api.request<unknown>("GET", "/admin/messages")
      .then((d) => unwrapList<MessageThreadRow>(d, "threads")),
  thread: (api: TetherLabApi, userId: string) =>
    api.request<ThreadDetail>("GET", `/admin/messages/${enc(userId)}`),
  sendMessage: (api: TetherLabApi, userId: string, body: string) =>
    api.request<unknown>("POST", `/admin/messages/${enc(userId)}`, { body }),
  markThreadRead: (api: TetherLabApi, userId: string) =>
    api.request<unknown>("POST", `/admin/messages/${enc(userId)}/read`, {}),

  /** Complete a pending order, or reject it (credits refunded). */
  reviewOrder: (api: TetherLabApi, id: string, action: OrderReviewAction) =>
    api.request<OrderReviewResponse>("POST", `/admin/orders/${enc(id)}/review`, { action }),
};
