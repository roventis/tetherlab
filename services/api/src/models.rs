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
    pub auth_provider: String, // local | firebase
    /// Argon2 PHC string for local auth. Persisted in the server-side store
    /// only; API responses use `PublicUser`, which has no hash field.
    #[serde(default)]
    pub password_hash: Option<String>,
    /// Immutable Firebase subject (`sub`) bound to this account, if any.
    /// Email is never an identity key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_subject: Option<String>,
    /// Bumped on password change/reset and role/status change; access
    /// tokens and sessions carrying an older version are rejected.
    #[serde(default)]
    pub auth_version: u64,
    pub subscription_tier: String, // free | pro
    pub subscription_expires_at: Option<DateTime<Utc>>,
    pub is_demonstration_account: bool,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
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

/// External identity (Phase 6E, e.g. Google). Identity is the immutable
/// `(provider, subject)` pair; `email_snapshot` is informational only and
/// is never used to merge accounts. `subject` is not a secret but is not
/// exposed by the identities API (data minimization).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExternalIdentity {
    pub id: String,
    pub user_id: String,
    pub provider: String, // google
    pub subject: String,
    pub email_snapshot: String,
    pub email_verified: bool,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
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
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub network: String, // trc20 | erc20 | bep20
    /// Fictional simulated amount. Never redeemable, never real USDT.
    pub simulated_usdt_amount: f64,
    /// Fictional demo credits. No cash value.
    pub demo_credit_cost: i64,
    pub description: String,
    pub icon: String,
    pub active: bool,
    pub sort_order: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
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
    /// Fictional demo credits. No cash value.
    pub demo_credit_balance: i64,
    pub updated_at: DateTime<Utc>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreditRequest {
    pub id: String,
    pub user_id: String,
    pub amount: i64,
    pub reason: String,
    pub status: String, // pending | approved | rejected
    pub reviewed_by: Option<String>,
    pub review_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub reviewed_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimulationStep {
    pub label: String,
    pub detail: String,
    pub at_offset_ms: i64,
}

/// LOCAL SIMULATION record. Fictional values; no blockchain interaction.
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
    pub demo_credits_spent: i64,
    pub status: String, // completed | failed | refunded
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubscriptionPlan {
    pub id: String,
    pub name: String,
    pub tier: String,
    pub duration_days: i64,
    pub price_amount: String,
    pub price_currency: String,
    pub description: String,
    pub active: bool,
}

/// Crypto subscription invoice. Buys software access only — never tokens,
/// never demo credits.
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
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: None,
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
}
