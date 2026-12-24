//! Strongly typed domain models. Field names mirror `@tetherlab/shared`
//! TypeScript contracts exactly (snake_case on the wire).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub fn now() -> DateTime<Utc> {
    Utc::now()
}
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn reference(prefix: &str) -> String {
    // Internal reference only — explicitly NOT a blockchain transaction hash.
    format!(
        "{}-{}",
        prefix,
        uuid::Uuid::new_v4().simple().to_string()[..12].to_uppercase()
    )
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Admin,
    SuperAdmin,
}
impl Role {
    pub fn is_admin(&self) -> bool {
        matches!(self, Role::Admin | Role::SuperAdmin)
    }
    pub fn is_super(&self) -> bool {
        matches!(self, Role::SuperAdmin)
    }
    pub fn parse(value: &str) -> Option<Role> {
        match value {
            "user" => Some(Role::User),
            "admin" => Some(Role::Admin),
            "super_admin" => Some(Role::SuperAdmin),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Admin => "admin",
            Role::SuperAdmin => "super_admin",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserRecord {
    pub id: String,
    pub email: String,
    pub full_name: String,
    pub role: Role,
    pub status: String, // active | suspended
    pub email_verified: bool,
    pub auth_provider: String, // local | firebase | google
    /// Argon2 PHC string for local auth. Persisted in the server-side store
    /// only; API responses use `PublicUser`, which has no hash field.
    #[serde(default)]
    pub password_hash: Option<String>,
    /// Immutable Firebase subject (`sub`) bound to this account, if any.
    /// Email is never an identity key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_subject: Option<String>,
    /// Immutable Google subject (`sub`, via Supabase) bound to this
    /// account, if any. Email is never an identity key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_subject: Option<String>,
    /// Google profile photo URL (public), if provided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_linked_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_google_login_at: Option<DateTime<Utc>>,
    /// Sanitized Google identity claims JSON (admin only, v0.1.41).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_identity_json: Option<String>,
    #[serde(default)]
    pub google_login_count: i64,
    /// Bumped on password change/reset and role/status change; access
    /// tokens and sessions carrying an older version are rejected.
    #[serde(default)]
    pub auth_version: u64,
    pub subscription_tier: String, // free | pro
    pub subscription_expires_at: Option<DateTime<Utc>>,
    pub is_demonstration_account: bool,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
    /// Admin-only IP/device/geo (never in self/public responses).
    #[serde(default)]
    pub registration_ip: Option<String>,
    #[serde(default)]
    pub last_login_ip: Option<String>,
    #[serde(default)]
    pub last_seen_ip: Option<String>,
    #[serde(default)]
    pub last_seen_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_device: Option<DeviceInfo>,
    #[serde(default)]
    pub last_device_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub geo_country: Option<String>,
    #[serde(default)]
    pub geo_region: Option<String>,
    #[serde(default)]
    pub geo_city: Option<String>,
    #[serde(default)]
    pub geo_ip: Option<String>,
}

/// Allowlisted device info sent by software on register/login.
/// No serials, MAC addresses or fingerprinting fields.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DeviceInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_mb: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}
impl DeviceInfo {
    pub fn sanitized(self) -> Option<Self> {
        fn clean(v: Option<String>) -> Option<String> {
            v.map(|s| s.trim().chars().take(120).collect::<String>())
                .filter(|s| !s.is_empty())
        }
        let out = Self {
            os: clean(self.os),
            os_version: clean(self.os_version),
            device_name: clean(self.device_name),
            app_version: clean(self.app_version),
            cpu: clean(self.cpu),
            arch: clean(self.arch),
            ram_mb: self.ram_mb.filter(|r| *r > 0 && *r < 1_048_576),
            screen: clean(self.screen),
            timezone: clean(self.timezone),
            language: clean(self.language),
        };
        if out == Self::default() {
            None
        } else {
            Some(out)
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceHistoryEntry {
    pub id: String,
    pub user_id: String,
    pub event: String,
    pub ip: Option<String>,
    pub device: Option<DeviceInfo>,
    pub created_at: DateTime<Utc>,
}

/// Server-side session. Only the SHA-256 hash of the opaque refresh token
/// is stored; `previous_refresh_hashes` enables reuse detection (presenting
/// a rotated-out token revokes the whole session).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub user_id: String,
    pub refresh_hash: String,
    #[serde(default)]
    pub previous_refresh_hashes: Vec<String>,
    pub auth_version: u64,
    pub client_type: String, // browser | admin-browser | native | tauri
    /// When the refresh token last rotated. Presenting the immediately
    /// previous token within a short grace window after this instant is a
    /// concurrent-refresh conflict (409), not reuse; after the grace it
    /// revokes the session. `None` until the first rotation (and on
    /// records written before this field existed).
    #[serde(default)]
    pub last_rotated_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// Absolute expiry (12h from creation); refresh never extends it.
    pub expires_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// Password-reset token record; only the SHA-256 hash is stored.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasswordResetRecord {
    pub id: String,
    pub user_id: String,
    pub token_hash: String,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Google account info for admin views. Google never provides the
/// user's password or tokens; nothing secret is stored or shown.
#[derive(Clone, Debug, Serialize)]
pub struct GoogleInfo {
    pub provider: String,
    pub subject: String,
    pub name: String,
    pub email: String,
    pub avatar_url: Option<String>,
    pub email_verified: bool,
    pub linked_at: Option<DateTime<Utc>>,
    pub last_google_login_at: Option<DateTime<Utc>>,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
    pub locale: Option<String>,
    pub hosted_domain: Option<String>,
    pub supabase_user_id: Option<String>,
    pub providers: Option<Vec<String>>,
    pub identity_created_at: Option<String>,
    pub last_sign_in_at: Option<String>,
    pub login_count: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PublicUser {
    pub id: String,
    pub email: String,
    pub full_name: String,
    pub role: Role,
    pub status: String,
    pub email_verified: bool,
    pub auth_provider: String,
    pub subscription_tier: String,
    pub subscription_expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration_ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_login_ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_device: Option<DeviceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_device_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geo_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geo_region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geo_city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geo_ip: Option<String>,
    pub avatar_url: Option<String>,
    /// Admin-only; absent on self/public responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google: Option<GoogleInfo>,
}
impl PublicUser {
    /// Admin-only view including IP/device/geo (nulls serialized as absent;
    /// admin UI shows — for unknown).
    pub fn admin_from(u: &UserRecord) -> Self {
        let mut out = Self::from(u);
        out.registration_ip = u
            .registration_ip
            .clone()
            .or_else(|| Some(String::new()))
            .filter(|v| !v.is_empty());
        out.last_login_ip = u.last_login_ip.clone();
        out.last_seen_ip = u.last_seen_ip.clone();
        out.last_seen_at = u.last_seen_at;
        out.last_device = u.last_device.clone();
        out.last_device_at = u.last_device_at;
        out.geo_country = u.geo_country.clone();
        out.geo_region = u.geo_region.clone();
        out.geo_city = u.geo_city.clone();
        out.geo_ip = u.geo_ip.clone();
        out.google = u.google_subject.as_ref().map(|subject| {
            let identity: serde_json::Value = u.google_identity_json.as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .unwrap_or(serde_json::Value::Null);
            let claim = |k: &str| identity[k].as_str().map(str::to_owned);
            GoogleInfo {
                provider: "google".into(),
                subject: subject.clone(),
                name: claim("name").unwrap_or_else(|| u.full_name.clone()),
                email: claim("email").unwrap_or_else(|| u.email.clone()),
                avatar_url: u.avatar_url.clone().or_else(|| claim("picture")),
                email_verified: u.email_verified,
                linked_at: u.google_linked_at,
                last_google_login_at: u.last_google_login_at,
                given_name: claim("given_name"),
                family_name: claim("family_name"),
                locale: claim("locale"),
                hosted_domain: claim("hd"),
                supabase_user_id: claim("supabase_user_id"),
                providers: identity["providers"].as_array().map(|a| a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned)).collect()),
                identity_created_at: claim("identity_created_at"),
                last_sign_in_at: claim("last_sign_in_at"),
                login_count: if u.google_login_count > 0 {
                    Some(u.google_login_count)
                } else { None },
            }
        });
        out
    }
}
impl From<&UserRecord> for PublicUser {
    fn from(u: &UserRecord) -> Self {
        Self {
            id: u.id.clone(),
            email: u.email.clone(),
            full_name: u.full_name.clone(),
            role: u.role.clone(),
            status: u.status.clone(),
            email_verified: u.email_verified,
            auth_provider: u.auth_provider.clone(),
            subscription_tier: u.subscription_tier.clone(),
            subscription_expires_at: u.subscription_expires_at,
            created_at: u.created_at,
            last_login_at: u.last_login_at,
            registration_ip: None,
            last_login_ip: None,
            last_seen_ip: None,
            last_seen_at: None,
            last_device: None,
            last_device_at: None,
            geo_country: None,
            geo_region: None,
            geo_city: None,
            geo_ip: None,
            avatar_url: u.avatar_url.clone(),
            google: None,
        }
    }
}

/// Catalogue product with 90/180-day duration pricing (fictional
/// credits). `price_90_credits` / `price_180_credits` default to 0 on
/// old JSON/DB rows; 0 means "fall back" (price_90 = demo_credit_cost,
/// price_180 = price_90). Serialization always emits the effective
/// values, and `demo_credit_cost` is emitted as the effective 90-day
/// price so old clients keep working.
#[derive(Clone, Debug, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub network: String, // trc20 | erc20 | bep20
    /// Fictional amount. Never redeemable, never real USDT.
    pub simulated_usdt_amount: f64,
    /// Fictional credits. No cash value. Legacy alias of the 90-day
    /// price; kept in sync with `price_90_credits` on every write.
    pub demo_credit_cost: i64,
    /// 90-day price in fictional credits; 0 = fall back to
    /// `demo_credit_cost` (rows predating duration pricing).
    #[serde(default)]
    pub price_90_credits: i64,
    /// 180-day price in fictional credits; 0 = fall back to the
    /// effective 90-day price.
    #[serde(default)]
    pub price_180_credits: i64,
    pub description: String,
    pub icon: String,
    pub active: bool,
    pub sort_order: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
impl Product {
    pub fn effective_price_90(&self) -> i64 {
        if self.price_90_credits == 0 {
            self.demo_credit_cost
        } else {
            self.price_90_credits
        }
    }
    pub fn effective_price_180(&self) -> i64 {
        if self.price_180_credits == 0 {
            self.effective_price_90()
        } else {
            self.price_180_credits
        }
    }
    /// Server-side price for a buy duration; only 90/180 are sold.
    pub fn price_for_duration(&self, duration_days: i64) -> Option<i64> {
        match duration_days {
            90 => Some(self.effective_price_90()),
            180 => Some(self.effective_price_180()),
            _ => None,
        }
    }
    /// Materialize effective prices into the stored fields and re-sync
    /// the legacy alias. Idempotent; safe on old (0-price) rows.
    pub fn normalize_prices(&mut self) {
        let price_90 = self.effective_price_90();
        let price_180 = self.effective_price_180();
        self.price_90_credits = price_90;
        self.price_180_credits = price_180;
        self.demo_credit_cost = price_90;
    }
}
impl Serialize for Product {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("Product", 13)?;
        out.serialize_field("id", &self.id)?;
        out.serialize_field("name", &self.name)?;
        out.serialize_field("network", &self.network)?;
        out.serialize_field("simulated_usdt_amount", &self.simulated_usdt_amount)?;
        // Legacy alias stays equal to the effective 90-day price.
        out.serialize_field("demo_credit_cost", &self.effective_price_90())?;
        out.serialize_field("price_90_credits", &self.effective_price_90())?;
        out.serialize_field("price_180_credits", &self.effective_price_180())?;
        out.serialize_field("description", &self.description)?;
        out.serialize_field("icon", &self.icon)?;
        out.serialize_field("active", &self.active)?;
        out.serialize_field("sort_order", &self.sort_order)?;
        out.serialize_field("created_at", &self.created_at)?;
        out.serialize_field("updated_at", &self.updated_at)?;
        out.end()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub id: String,
    pub label: String,
    pub standard: String,
    pub testnet_name: String,
    pub chain_id: Option<i64>,
    pub explorer_url: String,
    pub faucet_url: Option<String>,
    /// Only set when an official source publishes a test-token contract.
    pub official_test_token_contract: Option<String>,
    pub official_test_token_note: String,
    /// Always false in this build: no signing/broadcast integration exists.
    pub broadcast_available: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Wallet {
    pub user_id: String,
    /// Fictional credits. No cash value.
    pub demo_credit_balance: i64,
    pub updated_at: DateTime<Utc>,
}

/// Derived per-network F USDT holding (v0.1.45): completed orders
/// minus sent holding transfers plus received holding transfers.
/// Computed on read (Db::network_holdings), never stored.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NetworkHolding {
    pub network: String,
    pub amount: f64,
    /// Completed orders on this network (0 for received-only holdings).
    pub orders: i64,
}

/// In-app F USDT transfer between accounts (v0.1.45). Holding source
/// moves a derived network holding; balance source moves whole USDT
/// (credits) through the ledger. Internal reference only — nothing
/// moves on any blockchain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransferRecord {
    pub id: String,
    pub reference: String,
    pub sender_id: String,
    pub receiver_id: String,
    pub amount: f64,
    pub source: String, // holding | balance
    pub network: Option<String>,
    pub status: String, // completed
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: String,
    pub user_id: String,
    pub entry_type: String,
    pub amount: i64,
    pub balance_after: i64,
    pub reason: String,
    pub reference_id: Option<String>,
    pub actor_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Credit purchase request (1 USDT = 1 credit). `screenshot_file` /
/// `screenshot_mime` are server-side storage details: the manual Serialize
/// impl below never emits them, only `has_screenshot`. Screenshots are
/// served solely by the admin-authenticated endpoint.
#[derive(Clone, Debug, Deserialize)]
pub struct CreditRequest {
    pub id: String,
    pub user_id: String,
    pub amount: i64,
    /// USDT the user was asked to pay; equals `amount`. None on rows
    /// predating credit purchases (serialized as `amount`).
    #[serde(default)]
    pub usdt_amount: Option<f64>,
    /// User-supplied payment transaction hash (normalized). Evidence only;
    /// credits require admin approval after verifying payment.
    #[serde(default)]
    pub tx_hash: Option<String>,
    /// Snapshot of the payment destination shown at submission time.
    #[serde(default)]
    pub wallet_address_shown: Option<String>,
    #[serde(default)]
    pub payment_network: Option<String>,
    #[serde(default)]
    pub screenshot_file: Option<String>,
    #[serde(default)]
    pub screenshot_mime: Option<String>,
    pub reason: String,
    pub status: String, // pending | approved | rejected
    pub reviewed_by: Option<String>,
    pub review_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub reviewed_at: Option<DateTime<Utc>>,
}

impl Serialize for CreditRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("CreditRequest", 15)?;
        out.serialize_field("id", &self.id)?;
        out.serialize_field("user_id", &self.user_id)?;
        out.serialize_field("amount", &self.amount)?;
        out.serialize_field(
            "usdt_amount",
            &self.usdt_amount.unwrap_or(self.amount as f64),
        )?;
        out.serialize_field("tx_hash", &self.tx_hash)?;
        out.serialize_field("wallet_address_shown", &self.wallet_address_shown)?;
        out.serialize_field("payment_network", &self.payment_network)?;
        out.serialize_field("has_screenshot", &self.screenshot_file.is_some())?;
        // Admin listing overwrites this when legacy duplicate hashes exist.
        out.serialize_field("tx_hash_duplicate", &false)?;
        out.serialize_field("reason", &self.reason)?;
        out.serialize_field("status", &self.status)?;
        out.serialize_field("reviewed_by", &self.reviewed_by)?;
        out.serialize_field("review_note", &self.review_note)?;
        out.serialize_field("created_at", &self.created_at)?;
        out.serialize_field("reviewed_at", &self.reviewed_at)?;
        out.end()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimulationStep {
    pub label: String,
    pub detail: String,
    pub at_offset_ms: i64,
}

pub fn default_duration_days() -> i64 {
    90
}

/// LOCAL record. Fictional values; no blockchain interaction.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimulationRun {
    pub id: String,
    /// Internal reference, explicitly not a transaction hash.
    pub reference: String,
    pub user_id: String,
    pub product_id: String,
    pub product_name: String,
    pub network: String,
    pub mode: String, // always "local_simulation"
    pub simulated_usdt_amount: f64,
    /// Snapshot of the price actually charged for `duration_days`.
    pub demo_credits_spent: i64,
    /// Bought duration: 90 or 180. Rows predating duration pricing
    /// load as 90.
    #[serde(default = "default_duration_days")]
    pub duration_days: i64,
    pub status: String, // pending | completed | failed | refunded
    pub steps: Vec<SimulationStep>,
    pub created_at: DateTime<Utc>,
}

/// TESTNET record — deliberately separate schema from SimulationRun.
/// `tx_hash` stays null until a real independently-confirmed testnet
/// transaction exists; this build never creates one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TestnetRecord {
    pub id: String,
    pub user_id: String,
    pub network: String,
    pub mode: String, // always "testnet"
    pub status: String,
    pub tx_hash: Option<String>,
    pub confirmations: Option<i64>,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

/// Subscription plan. `price_amount` (string, legacy) and the derived
/// numeric `price_usdt` are the USDT price; `price_credits` is what
/// POST /subscription/purchase actually charges (1 USDT = 1 credit).
/// `features_text` is the stored newline list; the wire form emits both
/// `features` (array) and `features_text` (newline string).
#[derive(Clone, Debug, Deserialize)]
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
    pub credits_included: i64,
    #[serde(default)]
    pub features_text: String,
    #[serde(default)]
    pub popular: bool,
    #[serde(default)]
    pub sort_order: i64,
}
impl SubscriptionPlan {
    pub fn features(&self) -> Vec<String> {
        self.features_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    }
    pub fn price_usdt(&self) -> f64 {
        self.price_amount.trim().parse().unwrap_or(0.0)
    }
}
impl Serialize for SubscriptionPlan {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("SubscriptionPlan", 15)?;
        out.serialize_field("id", &self.id)?;
        out.serialize_field("name", &self.name)?;
        out.serialize_field("tier", &self.tier)?;
        out.serialize_field("duration_days", &self.duration_days)?;
        out.serialize_field("price_amount", &self.price_amount)?;
        out.serialize_field("price_currency", &self.price_currency)?;
        out.serialize_field("price_usdt", &self.price_usdt())?;
        out.serialize_field("price_credits", &self.price_credits)?;
        out.serialize_field("credits_included", &self.credits_included)?;
        out.serialize_field("features", &self.features())?;
        out.serialize_field("features_text", &self.features_text)?;
        out.serialize_field("popular", &self.popular)?;
        out.serialize_field("sort_order", &self.sort_order)?;
        out.serialize_field("description", &self.description)?;
        out.serialize_field("active", &self.active)?;
        out.end()
    }
}

/// One subscription purchase/assignment. Stacking creates a new row whose
/// expires_at extends past the previous expiry; history is preserved.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserSubscription {
    pub id: String,
    pub user_id: String,
    pub plan_id: Option<String>,
    pub plan_name: String,
    pub status: String, // active | cancelled | expired
    pub source: String, // credits | admin
    pub credits_paid: i64,
    pub started_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
impl UserSubscription {
    /// Computed status: active past expiry reads as expired even before
    /// the lazy-expiry write lands.
    pub fn computed_status(&self, at: DateTime<Utc>) -> &str {
        if self.status == "active" && self.expires_at <= at {
            "expired"
        } else {
            &self.status
        }
    }
}

/// Support-thread message; one thread per user.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SupportMessage {
    pub id: String,
    pub user_id: String,
    pub sender: String, // user | admin
    pub sender_id: Option<String>,
    pub body: String,
    pub read_by_user: bool,
    pub read_by_admin: bool,
    pub created_at: DateTime<Utc>,
}

/// Crypto subscription invoice. Buys software access only — never tokens,
/// never credits.
#[derive(Clone, Debug, Serialize, Deserialize)]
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
    /// Only ever set from a verified provider response; null in local mode.
    pub payment_address: Option<String>,
    pub provider_invoice_id: Option<String>,
    pub verification: String, // unverified | webhook_verified | provider_requeried
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationItem {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub read: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Announcement {
    pub id: String,
    pub title: String,
    pub body: String,
    pub active: bool,
    /// Schedule window; None = open-ended. Live when active and
    /// starts_at <= now < ends_at (see announcement_is_live).
    #[serde(default)]
    pub starts_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeatureFlags {
    pub simulator_enabled: bool,
    pub testnet_mode_visible: bool,
    pub crypto_payments_enabled: bool,
    pub credit_requests_enabled: bool,
    pub registrations_open: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemSettings {
    pub app_name: String,
    pub maintenance_mode: bool,
    pub maintenance_message: String,
    pub announcement_banner: String,
    pub feature_flags: FeatureFlags,
    /// Credit-purchase destination shown to users (public config).
    /// Admin-configured only, empty until set — never hardcoded.
    #[serde(default)]
    pub payment_wallet_address: String,
    #[serde(default)]
    pub payment_wallet_network: String,
    pub version: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: String,
    pub actor_id: Option<String>,
    pub actor_email: Option<String>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

/// Verified payment event. Unique fingerprint prevents a duplicate or
/// concurrent webhook from granting entitlement twice.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaymentEventRecord {
    pub id: String,
    pub provider: String,
    pub invoice_id: String,
    pub invoice_reference: String,
    pub event_fingerprint: String,
    pub status: String,
    pub amount: String,
    pub currency: String,
    pub verification: String,
    pub created_at: DateTime<Utc>,
}

/// Stored idempotency record: replaying the same key with the same
/// canonical request fingerprint returns the same response instead of
/// re-executing the mutation; the same key with a different request is
/// rejected. Legacy records have an empty fingerprint.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IdempotencyRecord {
    pub scope: String,
    pub key: String,
    pub user_id: String,
    #[serde(default)]
    pub request_fingerprint: String,
    pub response_json: serde_json::Value,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> UserRecord {
        UserRecord {
            id: "u1".into(),
            email: "a@example.com".into(),
            full_name: "A".into(),
            role: Role::User,
            status: "active".into(),
            email_verified: false,
            auth_provider: "local".into(),
            password_hash: Some("$argon2id$test-hash".into()),
            firebase_subject: None,
            google_subject: None,
            avatar_url: None,
            google_linked_at: None,
            last_google_login_at: None,
            google_identity_json: None,
            google_login_count: 0,
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: None,
            registration_ip: None,
            last_login_ip: None,
            last_seen_ip: None,
            last_seen_at: None,
            last_device: None,
            last_device_at: None,
            geo_country: None,
            geo_region: None,
            geo_city: None,
            geo_ip: None,
        }
    }

    #[test]
    fn password_hash_persists_in_store_serialization_but_not_public_user() {
        let json = serde_json::to_string(&user()).unwrap();
        assert!(json.contains("password_hash"));
        let back: UserRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back.password_hash.as_deref(), Some("$argon2id$test-hash"));
        let public = serde_json::to_string(&PublicUser::from(&user())).unwrap();
        assert!(!public.contains("password_hash"));
        assert!(!public.contains("test-hash"));
    }

    #[test]
    fn old_session_record_without_last_rotated_at_loads_as_none() {
        let session = SessionRecord {
            id: "s1".into(),
            user_id: "u1".into(),
            refresh_hash: "hash".into(),
            previous_refresh_hashes: vec!["old-hash".into()],
            auth_version: 0,
            client_type: "admin-browser".into(),
            last_rotated_at: Some(now()),
            created_at: now(),
            expires_at: now(),
            last_used_at: now(),
            revoked_at: None,
        };
        let mut value = serde_json::to_value(&session).unwrap();
        value.as_object_mut().unwrap().remove("last_rotated_at");
        let back: SessionRecord = serde_json::from_value(value).unwrap();
        assert!(back.last_rotated_at.is_none());
        assert_eq!(back.client_type, "admin-browser");
        // Round-trip preserves a set rotation time.
        let text = serde_json::to_string(&session).unwrap();
        let back: SessionRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(back.last_rotated_at, session.last_rotated_at);
    }

    #[test]
    fn old_store_record_without_hash_or_subject_loads_as_none() {
        // Pre-Phase-6B stores have no password_hash key (it was skipped on
        // serialize) and no firebase_subject. They must load, fail password
        // auth safely (None), and preserve unrelated fields.
        let mut value = serde_json::to_value(user()).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.remove("password_hash");
        obj.remove("firebase_subject");
        obj.remove("auth_version");
        let back: UserRecord = serde_json::from_value(value).unwrap();
        assert!(back.password_hash.is_none());
        assert!(back.firebase_subject.is_none());
        assert_eq!(back.auth_version, 0);
        assert_eq!(back.email, "a@example.com");
    }

    #[test]
    fn plan_wire_shape_has_credit_price_features_and_usdt() {
        let plan = SubscriptionPlan {
            id: "p1".into(),
            name: "Pro".into(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: "9.50".into(),
            price_currency: "USDT".into(),
            description: String::new(),
            active: true,
            price_credits: 10,
            credits_included: 5,
            features_text: "Fast support\nBonus credits".into(),
            popular: true,
            sort_order: 2,
        };
        let v: serde_json::Value = serde_json::to_value(&plan).unwrap();
        assert_eq!(v["price_usdt"], 9.5);
        assert_eq!(v["price_credits"], 10);
        assert_eq!(v["credits_included"], 5);
        assert_eq!(
            v["features"],
            serde_json::json!(["Fast support", "Bonus credits"])
        );
        assert_eq!(v["features_text"], "Fast support\nBonus credits");
        assert_eq!(v["popular"], true);
        assert_eq!(v["sort_order"], 2);
        // Legacy stored plan JSON without the new fields still loads.
        let old = r#"{"id":"p0","name":"Old","tier":"pro","duration_days":30,
            "price_amount":"10","price_currency":"USDT","description":"","active":true}"#;
        let back: SubscriptionPlan = serde_json::from_str(old).unwrap();
        assert_eq!(back.price_credits, 0);
        assert!(back.features().is_empty());
    }

    #[test]
    fn old_product_and_run_json_default_duration_pricing() {
        // Pre-duration-pricing JSON: no price_90/price_180, no
        // duration_days. Both must load with fallback semantics and
        // serialize effective values.
        let old_product = r#"{"id":"p0","name":"Old","network":"trc20",
            "simulated_usdt_amount":1000.0,"demo_credit_cost":60,
            "description":"","icon":"zap","active":true,"sort_order":1,
            "created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let product: Product = serde_json::from_str(old_product).unwrap();
        assert_eq!(product.price_90_credits, 0);
        assert_eq!(product.price_180_credits, 0);
        assert_eq!(product.effective_price_90(), 60);
        assert_eq!(product.effective_price_180(), 60);
        assert_eq!(product.price_for_duration(90), Some(60));
        assert_eq!(product.price_for_duration(180), Some(60));
        assert_eq!(product.price_for_duration(30), None);
        let v: serde_json::Value = serde_json::to_value(&product).unwrap();
        assert_eq!(v["demo_credit_cost"], 60);
        assert_eq!(v["price_90_credits"], 60);
        assert_eq!(v["price_180_credits"], 60);
        // Distinct prices: demo_credit_cost serializes as price_90 even
        // when the stored legacy alias is stale.
        let mut distinct = product.clone();
        distinct.price_90_credits = 50;
        distinct.price_180_credits = 90;
        let v: serde_json::Value = serde_json::to_value(&distinct).unwrap();
        assert_eq!(v["demo_credit_cost"], 50);
        assert_eq!(v["price_90_credits"], 50);
        assert_eq!(v["price_180_credits"], 90);
        distinct.normalize_prices();
        assert_eq!(distinct.demo_credit_cost, 50);

        let old_run = r#"{"id":"r0","reference":"TL-OLD","user_id":"u1",
            "product_id":"p0","product_name":"Old","network":"trc20",
            "mode":"local_simulation","simulated_usdt_amount":1000.0,
            "demo_credits_spent":60,"status":"completed","steps":[],
            "created_at":"2026-01-01T00:00:00Z"}"#;
        let run: SimulationRun = serde_json::from_str(old_run).unwrap();
        assert_eq!(run.duration_days, 90);
        let v: serde_json::Value = serde_json::to_value(&run).unwrap();
        assert_eq!(v["duration_days"], 90);
    }

    #[test]
    fn credit_request_serialization_hides_screenshot_storage() {
        let request = CreditRequest {
            id: "cr1".into(),
            user_id: "u1".into(),
            amount: 10,
            usdt_amount: None,
            tx_hash: Some("a".repeat(64)),
            wallet_address_shown: Some("TTestWallet123".into()),
            payment_network: Some("TRC20".into()),
            screenshot_file: Some("0123456789abcdef0123456789abcdef.png".into()),
            screenshot_mime: Some("image/png".into()),
            reason: "purchase".into(),
            status: "pending".into(),
            reviewed_by: None,
            review_note: None,
            created_at: now(),
            reviewed_at: None,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(!json.contains("screenshot_file"));
        assert!(!json.contains("screenshot_mime"));
        assert!(!json.contains("0123456789abcdef"));
        assert!(json.contains("\"has_screenshot\":true"));
        // usdt_amount falls back to amount on pre-purchase rows.
        assert!(json.contains("\"usdt_amount\":10.0"));
        // Old stored JSON without purchase fields still loads.
        let old = r#"{"id":"cr0","user_id":"u1","amount":5,"reason":"old",
            "status":"pending","reviewed_by":null,"review_note":null,
            "created_at":"2026-01-01T00:00:00Z","reviewed_at":null}"#;
        let back: CreditRequest = serde_json::from_str(old).unwrap();
        assert!(back.tx_hash.is_none());
        assert!(back.screenshot_file.is_none());
    }
}
