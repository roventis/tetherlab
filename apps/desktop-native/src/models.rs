//! Typed models mirroring `packages/shared/src/types.ts` / Rust API serde
//! models exactly (snake_case on the wire). USDT and credits
//! are fictional, nonredeemable F values.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct User {
    pub id: String,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub status: String,
    pub email_verified: bool,
    pub auth_provider: String,
    pub subscription_tier: String,
    pub subscription_expires_at: Option<String>,
    pub created_at: String,
    pub last_login_at: Option<String>,
    /// Google profile photo (server-verified identity); absent on
    /// email/password accounts and older servers.
    #[serde(default)]
    pub avatar_url: Option<String>,
}

/// Phase 6C native session: `token` is a short-lived (15 min) access token
/// held in memory only; `refresh_token` is the rotating credential persisted
/// in the OS keyring. `expires_in` is the access-token lifetime in seconds
/// (900). Optional fields tolerate a server that omits them, but a native
/// session without `refresh_token` cannot persist across restarts.
#[derive(Debug, Clone, Deserialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: User,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub local_dev_auth: bool,
}

/// `POST /auth/refresh` rotation result. The server may or may not echo the
/// user; when absent the client keeps its current user / refetches `/auth/me`.
#[derive(Debug, Clone, Deserialize)]
pub struct RefreshResponse {
    pub token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub user: Option<User>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserEnvelope {
    pub user: User,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageEnvelope {
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub network: String,
    pub simulated_usdt_amount: f64,
    pub demo_credit_cost: f64,
    #[serde(default)]
    pub price_90_credits: f64,
    #[serde(default)]
    pub price_180_credits: f64,
    pub description: String,
    pub icon: String,
    pub active: bool,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl Product {
    pub fn price_90(&self) -> f64 {
        if self.price_90_credits > 0.0 { self.price_90_credits } else { self.demo_credit_cost }
    }
    pub fn price_180(&self) -> f64 {
        if self.price_180_credits > 0.0 { self.price_180_credits } else { self.price_90() }
    }
    pub fn price_for(&self, duration_days: i64) -> f64 {
        if duration_days == 180 { self.price_180() } else { self.price_90() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub id: String,
    pub label: String,
    pub standard: String,
    pub testnet_name: String,
    pub chain_id: Option<i64>,
    pub explorer_url: String,
    pub faucet_url: Option<String>,
    pub official_test_token_contract: Option<String>,
    pub official_test_token_note: String,
    pub broadcast_available: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wallet {
    pub user_id: String,
    pub demo_credit_balance: f64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WalletEnvelope {
    pub wallet: Wallet,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LedgerEntry {
    pub id: String,
    pub user_id: String,
    pub entry_type: String,
    pub amount: f64,
    pub balance_after: f64,
    pub reason: String,
    pub reference_id: Option<String>,
    pub actor_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreditRequest {
    pub id: String,
    pub user_id: String,
    pub amount: f64,
    pub reason: String,
    pub status: String,
    pub reviewed_by: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
    #[serde(default)]
    pub tx_hash: Option<String>,
    #[serde(default)]
    pub usdt_amount: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreditRequestEnvelope {
    pub request: CreditRequest,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SimulationStep {
    pub label: String,
    pub detail: String,
    pub at_offset_ms: i64,
}

fn default_duration_days() -> i64 { 90 }

#[derive(Debug, Clone, Deserialize)]
pub struct SimulationRun {
    pub id: String,
    pub reference: String,
    pub user_id: String,
    pub product_id: String,
    pub product_name: String,
    pub network: String,
    pub mode: String,
    pub simulated_usdt_amount: f64,
    pub demo_credits_spent: f64,
    #[serde(default = "default_duration_days")]
    pub duration_days: i64,
    pub status: String,
    pub steps: Vec<SimulationStep>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SimulationEnvelope {
    pub run: SimulationRun,
    pub wallet: Wallet,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TestnetRecord {
    pub id: String,
    pub user_id: String,
    pub network: String,
    pub mode: String,
    pub status: String,
    pub tx_hash: Option<String>,
    pub confirmations: Option<i64>,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubscriptionPlan {
    pub id: String,
    pub name: String,
    pub tier: String,
    pub duration_days: i64,
    pub price_amount: String,
    pub price_currency: String,
    pub description: String,
    pub active: bool,
    #[serde(default)]
    pub price_credits: i64,
    #[serde(default)]
    pub price_usdt: f64,
    #[serde(default)]
    pub credits_included: i64,
    #[serde(default, deserialize_with = "de_features")]
    pub features: String,
    #[serde(default)]
    pub popular: bool,
}

fn de_features<'de, D>(d: D) -> Result<String, D::Error>
where D: serde::Deserializer<'de> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"),
        serde_json::Value::String(s) => s,
        _ => String::new(),
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserSubscription {
    pub id: String,
    pub plan_id: String,
    pub plan_name: String,
    pub status: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub credits_paid: i64,
    pub started_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubscriptionState {
    pub current: Option<UserSubscription>,
    #[serde(default)]
    pub history: Vec<UserSubscription>,
    #[serde(default)]
    pub balance: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub sender: String,
    pub body: String,
    pub created_at: String,
    #[serde(default)]
    pub read_by_user: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessagesState {
    #[serde(default, alias = "items")]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub unread: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PaymentInvoice {
    pub id: String,
    pub reference: String,
    pub user_id: String,
    pub plan_id: String,
    pub plan_name: String,
    pub network: String,
    pub currency: String,
    pub amount: String,
    pub status: String,
    pub provider: String,
    pub provider_is_test_double: bool,
    pub payment_address: Option<String>,
    pub provider_invoice_id: Option<String>,
    pub verification: String,
    pub created_at: String,
    pub expires_at: String,
    pub paid_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InvoiceEnvelope {
    pub invoice: PaymentInvoice,
    #[serde(default)]
    pub test_event: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotificationItem {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub read: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Announcement {
    pub id: String,
    pub title: String,
    pub body: String,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FeatureFlags {
    pub simulator_enabled: bool,
    pub testnet_mode_visible: bool,
    pub crypto_payments_enabled: bool,
    pub credit_requests_enabled: bool,
    pub registrations_open: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            simulator_enabled: true,
            testnet_mode_visible: true,
            crypto_payments_enabled: true,
            credit_requests_enabled: true,
            registrations_open: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SystemSettings {
    pub app_name: String,
    pub maintenance_mode: bool,
    pub maintenance_message: String,
    pub announcement_banner: String,
    pub feature_flags: FeatureFlags,
    #[serde(default)]
    pub payment_wallet_address: String,
    #[serde(default)]
    pub payment_wallet_network: String,
    pub version: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NetworkBreakdown {
    pub network: String,
    pub runs: i64,
    pub simulated_volume: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ActivityPoint {
    pub date: String,
    pub runs: i64,
    pub simulated_volume: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DashboardStats {
    pub demo_credit_balance: f64,
    pub total_simulation_runs: i64,
    pub total_simulated_usdt_volume: f64,
    pub account_status: String,
    pub subscription_tier: String,
    pub network_breakdown: Vec<NetworkBreakdown>,
    pub activity: Vec<ActivityPoint>,
    pub recent_simulations: Vec<SimulationRun>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Paginated<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Items<T> {
    pub items: Vec<T>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FirebaseConfig {
    pub api_key: String,
    pub auth_domain: String,
    pub project_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PublicConfig {
    pub auth_mode: String,
    pub firebase: Option<FirebaseConfig>,
    pub settings: SystemSettings,
    pub networks: Vec<NetworkConfig>,
    pub payment_provider_is_test_double: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OkEnvelope {
    pub ok: bool,
}


#[derive(Debug, Clone, Deserialize)]
pub struct PurchaseEnvelope {
    pub subscription: UserSubscription,
    #[serde(default)]
    pub balance: f64,
}
#[derive(Debug, Clone, Deserialize)]
pub struct MessageEnvelope2 {
    pub message: ChatMessage,
}
