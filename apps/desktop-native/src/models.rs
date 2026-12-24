//! Typed models mirroring `packages/shared/src/types.ts` / Rust API serde
//! models exactly (snake_case on the wire). Displayed USDT (buying balance
//! and F USDT holdings) is fictional, nonredeemable, in-app-only F value.
//! Wire names keep their historical `demo_credit_*` spelling.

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

/// One network's F USDT holding: packages bought on that network, minus
/// anything sent away. `orders` counts the contributing orders.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetworkHolding {
    #[serde(default)]
    pub network: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub orders: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wallet {
    #[serde(default)]
    pub user_id: String,
    /// Buying balance, displayed to the user as USDT (v0.1.45 rename).
    #[serde(default)]
    pub demo_credit_balance: f64,
    /// Per-network F USDT holdings. Absent on older servers -> empty.
    #[serde(default)]
    pub network_holdings: Vec<NetworkHolding>,
    #[serde(default)]
    pub updated_at: String,
}

impl Wallet {
    /// Holding for one network (case-insensitive), 0 when absent.
    pub fn holding_amount(&self, network: &str) -> f64 {
        self.network_holdings
            .iter()
            .filter(|h| h.network.eq_ignore_ascii_case(network))
            .map(|h| h.amount)
            .sum()
    }
    pub fn holdings_total(&self) -> f64 {
        self.network_holdings.iter().map(|h| h.amount).sum()
    }
}

/// `POST /transfers/lookup` result. Errors arrive as ApiError codes
/// `receiver_not_found` (404) / `self_transfer` (422).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TransferLookup {
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub email: String,
}

/// `POST /transfers/send` body. `source` is `"holding"` (send from a
/// network's F USDT holding; `network` required) or `"balance"` (send
/// from the buying balance; `network` omitted/null).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SendTransferRequest {
    pub receiver_email: String,
    pub amount: f64,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

/// One in-app transfer, as returned by `POST /transfers/send`
/// (`receiver_name` set) and listed by `GET /transfers`
/// (`direction`/`counterparty_*` set). Every field defaults so a
/// partial/older payload still parses.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Transfer {
    #[serde(default)]
    pub id: String,
    /// `"sent"` / `"received"` in list items; empty in send results.
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub counterparty_name: String,
    #[serde(default)]
    pub counterparty_email: String,
    #[serde(default)]
    pub receiver_name: String,
    #[serde(default)]
    pub receiver_email: String,
    #[serde(default)]
    pub amount: f64,
    /// `"holding"` or `"balance"`.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub reference: String,
}

impl Transfer {
    /// Best display name for the other party.
    pub fn counterparty_display_name(&self) -> &str {
        if !self.counterparty_name.is_empty() {
            &self.counterparty_name
        } else if !self.receiver_name.is_empty() {
            &self.receiver_name
        } else if !self.counterparty_email.is_empty() {
            &self.counterparty_email
        } else {
            &self.receiver_email
        }
    }
    pub fn is_received(&self) -> bool {
        self.direction.eq_ignore_ascii_case("received")
            || self.direction.eq_ignore_ascii_case("in")
    }
}

/// `POST /transfers/send` result: the transfer plus the sender's
/// refreshed wallet (buying balance + holdings).
#[derive(Debug, Clone, Deserialize)]
pub struct SendTransferResponse {
    pub transfer: Transfer,
    #[serde(default)]
    pub wallet: Option<Wallet>,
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
    #[serde(default = "Vec::new")]
    pub items: Vec<T>,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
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

#[cfg(test)]
mod transfer_model_tests {
    use super::*;

    #[test]
    fn wallet_without_holdings_still_parses() {
        // Older server: no network_holdings field at all.
        let w: Wallet = serde_json::from_str(
            r#"{"user_id":"u1","demo_credit_balance":500,"updated_at":"2026-12-24"}"#,
        )
        .unwrap();
        assert_eq!(w.demo_credit_balance, 500.0);
        assert!(w.network_holdings.is_empty());
        assert_eq!(w.holdings_total(), 0.0);
    }

    #[test]
    fn wallet_with_holdings_and_send_response_parse() {
        let env: WalletEnvelope = serde_json::from_str(
            r#"{"wallet":{"demo_credit_balance":500,"network_holdings":[
                {"network":"TRC20","amount":3000,"orders":1},
                {"network":"bep20","amount":1000.5,"orders":2}]}}"#,
        )
        .unwrap();
        assert_eq!(env.wallet.holding_amount("trc20"), 3000.0);
        assert_eq!(env.wallet.holdings_total(), 4000.5);

        let sent: SendTransferResponse = serde_json::from_str(
            r#"{"transfer":{"receiver_name":"Aman","amount":250,"source":"holding",
                "network":"TRC20","status":"completed","reference":"TL-TR-1"},
               "wallet":{"demo_credit_balance":500,"network_holdings":[
                {"network":"TRC20","amount":2750,"orders":1}]}}"#,
        )
        .unwrap();
        assert_eq!(sent.transfer.counterparty_display_name(), "Aman");
        assert_eq!(sent.wallet.unwrap().holding_amount("TRC20"), 2750.0);

        let list: Paginated<Transfer> = serde_json::from_str(
            r#"{"items":[{"direction":"received","counterparty_name":"Bhuvan",
                "counterparty_email":"b@example.com","amount":100,"source":"balance",
                "network":null,"status":"completed","created_at":"2026-12-24T00:00:00Z",
                "reference":"TL-TR-2"}],"total":1,"page":1,"page_size":20}"#,
        )
        .unwrap();
        assert!(list.items[0].is_received());
        // Items-only payload (no pagination fields) also parses.
        let bare: Paginated<Transfer> =
            serde_json::from_str(r#"{"items":[]}"#).unwrap();
        assert!(bare.items.is_empty());
    }

    #[test]
    fn send_request_serializes_contract_shape() {
        let holding = serde_json::to_value(SendTransferRequest {
            receiver_email: "a@example.com".into(),
            amount: 250.0,
            source: "holding".into(),
            network: Some("TRC20".into()),
        })
        .unwrap();
        assert_eq!(holding["source"], "holding");
        assert_eq!(holding["network"], "TRC20");
        let balance = serde_json::to_value(SendTransferRequest {
            receiver_email: "a@example.com".into(),
            amount: 10.0,
            source: "balance".into(),
            network: None,
        })
        .unwrap();
        assert!(balance.get("network").is_none());
        let lookup: TransferLookup = serde_json::from_str(
            r#"{"found":true,"display_name":"Aman","email":"a@example.com"}"#,
        )
        .unwrap();
        assert!(lookup.found);
    }
}
