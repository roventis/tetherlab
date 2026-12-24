/**
 * TETHERLAB shared contracts.
 * These types mirror the Rust API serde models exactly (snake_case on the wire).
 *
 * Product truth rules encoded in the contract:
 * - `local_simulation` records are fictional F values, never real USDT.
 * - `testnet` records are a separate type; broadcast is unavailable in this build,
 *   so no testnet record can carry a fabricated hash or confirmation.
 * - credits have no cash value and are unrelated to subscription payments.
 */

export type Role = "user" | "admin" | "super_admin";
export type AccountStatus = "active" | "suspended";
export type NetworkId = "trc20" | "erc20" | "bep20";
export type OperatingMode = "local_simulation" | "testnet";
export type AuthMode = "local" | "firebase" | "google";
/**
 * Browser sessions use an HttpOnly refresh cookie; Tauri receives a refresh
 * token for the OS credential store. The admin app identifies as
 * "admin-browser" so the server issues/selects its own per-app cookie,
 * separate from the desktop browser session.
 */
export type ClientType = "browser" | "admin-browser" | "tauri";

/** Which app a client instance serves; sent as `x-tetherlab-app` on session endpoints. */
export type TetherLabApp = "admin" | "desktop";

export interface DeviceInfo {
  os?: string; os_version?: string; device_name?: string; app_version?: string;
  cpu?: string; arch?: string; ram_mb?: number; screen?: string;
  timezone?: string; language?: string;
}
export interface DeviceHistoryEntry {
  id: string; event: string; ip: string | null;
  device: DeviceInfo | null; created_at: string;
}
/** Google account info (admin only). Google never provides the
 *  user's password or tokens; nothing secret is stored or shown. */
export interface GoogleInfo {
  provider: "google";
  subject: string;
  name: string;
  email: string;
  avatar_url: string | null;
  email_verified: boolean;
  linked_at: string | null;
  last_google_login_at: string | null;
  /** Extra identity claims Google/Supabase actually provides (v0.1.41).
   *  Absent until the user's next Google login after the update. */
  given_name?: string | null;
  family_name?: string | null;
  locale?: string | null;
  hosted_domain?: string | null;
  supabase_user_id?: string | null;
  providers?: string[] | null;
  identity_created_at?: string | null;
  last_sign_in_at?: string | null;
  login_count?: number | null;
}
export interface User {
  id: string;
  email: string;
  full_name: string;
  role: Role;
  status: AccountStatus;
  email_verified: boolean;
  auth_provider: AuthMode;
  subscription_tier: "free" | "pro";
  subscription_expires_at: string | null;
  created_at: string;
  last_login_at: string | null;
  /** Admin-only fields; absent on self/public responses. */
  registration_ip?: string | null;
  last_login_ip?: string | null;
  last_seen_ip?: string | null;
  last_seen_at?: string | null;
  last_device?: DeviceInfo | null;
  last_device_at?: string | null;
  geo_country?: string | null; geo_region?: string | null;
  geo_city?: string | null; geo_ip?: string | null;
  avatar_url?: string | null;
  /** Admin-only; absent/null when no Google account is linked. */
  google?: GoogleInfo | null;
}

/** Admin user detail. No password/hash/token fields exist here — ever. */
export interface AdminUserDetail {
  user: User;
  device_history?: DeviceHistoryEntry[];
  sessions?: Array<{ id: string; client_type: string; created_at: string;
    last_used_at: string; expires_at: string; revoked_at: string | null }>;
  demo_credit_balance: number;
  last_activity_at: string | null;
  counts: {
    runs: number;
    ledger_entries: number;
    credit_requests: number;
    pending_credit_requests: number;
    invoices: number;
    paid_invoices: number;
    notifications: number;
    unread_notifications: number;
    testnet_records: number;
    active_sessions: number;
  };
  /** Newest 20 of each stored activity type. No support/docs activity is stored. */
  recent: {
    runs: SimulationRun[];
    ledger: LedgerEntry[];
    invoices: PaymentInvoice[];
    credit_requests: CreditRequest[];
    notifications: NotificationItem[];
    testnet_records: TestnetRecord[];
  };
}

export interface AuthResponse {
  /** Short-lived (15 minute) access JWT. Memory only; never web storage. */
  token: string;
  user: User;
  expires_in?: number;
  /** Native (Tauri) only. Browser refresh tokens stay in an HttpOnly cookie. */
  refresh_token?: string;
  /** True only for the local development auth provider. */
  local_dev_auth?: boolean;
}

export interface Product {
  id: string;
  name: string;
  network: NetworkId;
  /** Fictional amount. Never redeemable, never real USDT. */
  simulated_usdt_amount: number;
  /** Fictional credits required for 90 days (= price_90_credits, legacy). */
  demo_credit_cost: number;
  /** Fictional credit price for the 90-day option. */
  price_90_credits: number;
  /** Fictional credit price for the 180-day option. */
  price_180_credits: number;
  description: string;
  icon: string;
  active: boolean;
  sort_order: number;
  created_at: string;
  updated_at: string;
}

export interface NetworkConfig {
  id: NetworkId;
  label: string;
  standard: string;
  testnet_name: string;
  chain_id: number | null;
  explorer_url: string;
  faucet_url: string | null;
  /** Only set when an official source publishes a test-token contract. */
  official_test_token_contract: string | null;
  official_test_token_note: string;
  /** Always false in this build: no wallet signing / broadcast integration. */
  broadcast_available: boolean;
  enabled: boolean;
}

export interface Wallet {
  user_id: string;
  /** Fictional credits. No cash value. */
  demo_credit_balance: number;
  updated_at: string;
}

export type LedgerEntryType =
  | "simulation_spend"
  | "admin_grant"
  | "admin_deduct"
  | "credit_request_approved"
  | "refund_simulation";

export interface LedgerEntry {
  id: string;
  user_id: string;
  entry_type: LedgerEntryType;
  /** Signed credit delta. */
  amount: number;
  balance_after: number;
  reason: string;
  reference_id: string | null;
  actor_id: string | null;
  created_at: string;
}

export type CreditRequestStatus = "pending" | "approved" | "rejected";

export interface CreditRequest {
  id: string;
  user_id: string;
  /** Requester identity, when the API provides it (admin listing). */
  user_name?: string | null;
  user_email?: string | null;
  requester_name?: string | null;
  requester_email?: string | null;
  amount: number;
  /** USDT to pay for this request; 1 USDT = 1 credit, so equals amount. */
  usdt_amount: number;
  /** User-supplied payment transaction hash (normalized), or null on
   *  requests predating credit purchases. */
  tx_hash: string | null;
  /** Snapshot of the payment destination shown at submission time. */
  wallet_address_shown: string | null;
  payment_network: string | null;
  /** Payment screenshot exists server-side (admin-only serving; the
   *  filename/path are never exposed). */
  has_screenshot: boolean;
  /** Another request carries the same tx_hash (legacy duplicates). */
  tx_hash_duplicate: boolean;
  reason: string;
  status: CreditRequestStatus;
  reviewed_by: string | null;
  review_note: string | null;
  created_at: string;
  reviewed_at: string | null;
}

export type SimulationStatus = "pending" | "completed" | "failed" | "refunded";

/** A LOCAL record. Fictional values; no blockchain interaction. */
export interface SimulationRun {
  id: string;
  /** Internal reference, explicitly not a transaction hash. */
  reference: string;
  user_id: string;
  product_id: string;
  product_name: string;
  network: NetworkId;
  mode: "local_simulation";
  simulated_usdt_amount: number;
  demo_credits_spent: number;
  /** Purchased duration option: 90 or 180 days (90 on old orders). */
  duration_days: number;
  status: SimulationStatus;
  /** F step log produced by the local engine. */
  steps: SimulationStep[];
  created_at: string;
}

export interface SimulationStep {
  label: string;
  detail: string;
  at_offset_ms: number;
}

/**
 * A TESTNET record. Deliberately separate from SimulationRun.
 * `tx_hash` stays null until a real, independently confirmed testnet
 * transaction exists; this build never creates one.
 */
export interface TestnetRecord {
  id: string;
  user_id: string;
  network: NetworkId;
  mode: "testnet";
  status: "broadcast_unavailable";
  tx_hash: string | null;
  confirmations: number | null;
  note: string;
  created_at: string;
}

export type InvoiceStatus =
  | "awaiting_payment"
  | "confirming"
  | "verified_paid"
  | "expired"
  | "rejected"
  | "refunded";

export interface SubscriptionPlan {
  id: string;
  name: string;
  tier: "pro";
  duration_days: number;
  /** Price denominated in the payment asset, set by admin config. */
  price_amount: string;
  price_currency: string;
  description: string;
  active: boolean;
}

/**
 * Crypto subscription invoice. Separate from credits / USDT:
 * paying an invoice buys software access only, never tokens.
 */
export interface PaymentInvoice {
  id: string;
  reference: string;
  user_id: string;
  plan_id: string;
  plan_name: string;
  network: NetworkId;
  currency: string;
  amount: string;
  status: InvoiceStatus;
  provider: string;
  /** True for the local test double. Never a real receiving address. */
  provider_is_test_double: boolean;
  /** Only ever set from a verified provider response; null in local mode. */
  payment_address: string | null;
  provider_invoice_id: string | null;
  verification: "unverified" | "webhook_verified" | "provider_requeried";
  created_at: string;
  expires_at: string;
  paid_at: string | null;
}

export interface NotificationItem {
  id: string;
  user_id: string;
  title: string;
  body: string;
  kind: "info" | "success" | "warning" | "announcement";
  read: boolean;
  created_at: string;
}

export interface Announcement {
  id: string;
  title: string;
  body: string;
  active: boolean;
  /** Schedule window (ISO-8601); null = open-ended. Live when active
   *  and starts_at <= now < ends_at. */
  starts_at: string | null;
  ends_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface FeatureFlags {
  simulator_enabled: boolean;
  testnet_mode_visible: boolean;
  crypto_payments_enabled: boolean;
  credit_requests_enabled: boolean;
  registrations_open: boolean;
}

export interface SystemSettings {
  app_name: string;
  maintenance_mode: boolean;
  maintenance_message: string;
  announcement_banner: string;
  feature_flags: FeatureFlags;
  /** Credit-purchase destination shown to users; empty until the admin
   *  sets it. Exposed via public config so software can display it. */
  payment_wallet_address: string;
  payment_wallet_network: string;
  version: string;
  updated_at: string;
}

export interface AuditLogEntry {
  id: string;
  actor_id: string | null;
  actor_email: string | null;
  action: string;
  target_type: string;
  target_id: string | null;
  detail: string;
  created_at: string;
}

export interface DashboardStats {
  demo_credit_balance: number;
  total_simulation_runs: number;
  total_simulated_usdt_volume: number;
  account_status: AccountStatus;
  subscription_tier: "free" | "pro";
  network_breakdown: { network: NetworkId; runs: number; simulated_volume: number }[];
  activity: { date: string; runs: number; simulated_volume: number }[];
  recent_simulations: SimulationRun[];
}

export interface AdminStats {
  total_users: number;
  active_users: number;
  suspended_users: number;
  total_simulation_runs: number;
  total_invoices: number;
  pending_payment_reviews: number;
  pending_credit_requests: number;
  product_count: number;
  active_product_count: number;
  system_health: "ok" | "maintenance";
  auth_mode: AuthMode;
  store_backend: string;
  payment_provider: string;
  payment_provider_is_test_double: boolean;
  test_payments_enabled?: boolean;
}

export interface Paginated<T> {
  items: T[];
  total: number;
  page: number;
  page_size: number;
}

export interface ApiErrorBody {
  error: { code: string; message: string };
}

export interface PublicConfig {
  auth_mode: AuthMode;
  firebase: {
    api_key: string;
    auth_domain: string;
    project_id: string;
  } | null;
  settings: SystemSettings;
  networks: NetworkConfig[];
  payment_provider_is_test_double: boolean;
  test_payments_enabled?: boolean;
}
