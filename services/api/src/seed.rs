//! Product configuration defaults. A fresh store is seeded ONLY with the
//! catalogue (6 packages), the 3 network configs, the subscription plan and
//! system settings. There are no seeded accounts, balances, runs, ledger
//! entries, notifications or announcements: every user starts empty and
//! every record is created by real use. The first administrator is created
//! only through the explicit offline bootstrap
//! (`TETHERLAB_BOOTSTRAP_ADMIN_EMAIL` + password file), never silently.

use crate::auth::hash_password;
use crate::models::*;
use crate::store::Db;

fn product(
    name: &str,
    network: &str,
    amount: f64,
    cost: i64,
    icon: &str,
    sort: i64,
    description: &str,
) -> Product {
    Product {
        id: new_id(),
        name: name.to_string(),
        network: network.to_string(),
        simulated_usdt_amount: amount,
        demo_credit_cost: cost,
        description: description.to_string(),
        icon: icon.to_string(),
        active: true,
        sort_order: sort,
        created_at: now(),
        updated_at: now(),
    }
}

pub fn seed_catalogue(db: &mut Db) {
    db.networks = vec![
        NetworkConfig {
            id: "trc20".into(),
            label: "TRC20 · TRON".into(),
            standard: "TRC-20".into(),
            testnet_name: "TRON Shasta testnet".into(),
            chain_id: Some(2494104990),
            explorer_url: "https://shasta.tronscan.org".into(),
            faucet_url: Some("https://shasta.tronex.io/join/getJoinPage".into()),
            official_test_token_contract: Some("TG3XXyExBkPp9nzdajDZsozEu4BkaSJozs".into()),
            official_test_token_note:
                "TRON-provided test token used in official TRON docs (Shasta). Not a Tether-issued contract; testnet only, no value."
                    .into(),
            broadcast_available: false,
            enabled: true,
        },
        NetworkConfig {
            id: "erc20".into(),
            label: "ERC20 · Ethereum".into(),
            standard: "ERC-20".into(),
            testnet_name: "Ethereum Sepolia testnet".into(),
            chain_id: Some(11155111),
            explorer_url: "https://sepolia.etherscan.io".into(),
            faucet_url: None,
            official_test_token_contract: None,
            official_test_token_note:
                "No official Tether USDT contract exists on Sepolia. Any Sepolia 'USDT' is a third-party mock; TETHERLAB does not present one as USDT."
                    .into(),
            broadcast_available: false,
            enabled: true,
        },
        NetworkConfig {
            id: "bep20".into(),
            label: "BEP20 · BNB Chain".into(),
            standard: "BEP-20".into(),
            testnet_name: "BNB Smart Chain testnet".into(),
            chain_id: Some(97),
            explorer_url: "https://testnet.bscscan.com".into(),
            faucet_url: Some("https://testnet.bnbchain.org/faucet-smart".into()),
            official_test_token_contract: None,
            official_test_token_note:
                "No official USDT testnet contract on BSC testnet. BSC 'USDT' is a bridged Binance-Peg token, not Tether-issued."
                    .into(),
            broadcast_available: false,
            enabled: true,
        },
    ];

    db.products = vec![
        product(
            "TRC20 Starter",
            "trc20",
            1000.0,
            60,
            "zap",
            1,
            "A 1,000 USDT TRC20 transfer flow. Fictional values, no blockchain interaction.",
        ),
        product(
            "TRC20 Volume",
            "trc20",
            5000.0,
            250,
            "layers",
            2,
            "A 5,000 USDT TRC20 transfer flow with fee and confirmation-step education.",
        ),
        product(
            "ERC20 Starter",
            "erc20",
            1000.0,
            75,
            "hexagon",
            3,
            "A 1,000 USDT ERC20 transfer flow, including gas-estimation education.",
        ),
        product(
            "ERC20 Volume",
            "erc20",
            5000.0,
            320,
            "boxes",
            4,
            "A 5,000 USDT ERC20 transfer flow with approval-step education.",
        ),
        product(
            "BEP20 Starter",
            "bep20",
            1000.0,
            55,
            "diamond",
            5,
            "A 1,000 USDT BEP20 transfer flow. Fictional values, no blockchain interaction.",
        ),
        product(
            "BEP20 Volume",
            "bep20",
            5000.0,
            230,
            "gem",
            6,
            "A 5,000 USDT BEP20 transfer flow with confirmation-step education.",
        ),
    ];

    db.plans = vec![SubscriptionPlan {
        id: new_id(),
        name: "TETHERLAB Pro — 30 days".into(),
        tier: "pro".into(),
        duration_days: 30,
        price_amount: "10".into(),
        price_currency: "USDT".into(),
        description:
            "Software subscription access only. Payment never buys tokens or credits. Price is admin-configurable pricing until a real payment provider is connected."
                .into(),
        active: true,
        price_credits: 10,
        credits_included: 0,
        features_text: String::new(),
        popular: true,
        sort_order: 1,
    }];

    db.settings = Some(SystemSettings {
        app_name: "TETHERLAB".into(),
        maintenance_mode: false,
        maintenance_message: "Scheduled maintenance. Runs are temporarily unavailable.".into(),
        announcement_banner: String::new(),
        feature_flags: FeatureFlags {
            simulator_enabled: true,
            testnet_mode_visible: true,
            crypto_payments_enabled: true,
            credit_requests_enabled: true,
            registrations_open: true,
        },
        payment_wallet_address: String::new(),
        payment_wallet_network: String::new(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        updated_at: now(),
    });

    // No seeded announcements: the list starts empty.
    db.announcements = Vec::new();
}

/// Secure first-administrator bootstrap. Operator-only: the server process
/// must be started with `TETHERLAB_BOOTSTRAP_ADMIN_EMAIL` and
/// `TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE` (path to a file containing the
/// chosen password, ideally mode 0600, deleted after use). There is no HTTP
/// endpoint, no default password, and it refuses to run when any admin
/// already exists or the email is taken. Ordinary users cannot invoke it.
pub struct BootstrapAdmin {
    pub email: String,
    pub password: String,
}

impl BootstrapAdmin {
    pub fn from_env() -> Option<Result<Self, String>> {
        let email = std::env::var("TETHERLAB_BOOTSTRAP_ADMIN_EMAIL").ok()?;
        let path = match std::env::var("TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE") {
            Ok(p) if !p.trim().is_empty() => p,
            _ => {
                return Some(Err(
                    "bootstrap admin email set without password file; refusing".into(),
                ))
            }
        };
        match std::fs::read_to_string(&path) {
            Ok(password) => Some(Ok(Self {
                email: email.trim().to_lowercase(),
                password: password.trim_end_matches(['\n', '\r']).to_string(),
            })),
            Err(e) => Some(Err(format!("cannot read bootstrap password file: {e}"))),
        }
    }
}

/// Returns Ok(true) when an administrator was created.
pub fn bootstrap_admin(db: &mut Db, spec: &BootstrapAdmin) -> Result<bool, String> {
    if !crate::auth::valid_email(&spec.email) {
        return Err("bootstrap admin email is invalid".into());
    }
    let issues = crate::auth::password_issues(&spec.password);
    if !issues.is_empty() {
        return Err(format!(
            "bootstrap admin password needs {}",
            issues.join(", ")
        ));
    }
    if db.users.iter().any(|u| u.role.is_admin()) {
        return Err("an administrator already exists; bootstrap refused".into());
    }
    if db.users.iter().any(|u| u.email == spec.email) {
        return Err("bootstrap admin email is already registered; refused".into());
    }
    let admin = UserRecord {
        id: new_id(),
        email: spec.email.clone(),
        full_name: "TETHERLAB Administrator".into(),
        role: Role::SuperAdmin,
        status: "active".into(),
        email_verified: true,
        auth_provider: "local".into(),
        password_hash: Some(hash_password(&spec.password)?),
        firebase_subject: None,
        auth_version: 0,
        subscription_tier: "pro".into(),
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
    };
    let admin_id = admin.id.clone();
    db.wallets.push(Wallet {
        user_id: admin_id.clone(),
        demo_credit_balance: 0,
        updated_at: now(),
    });
    db.users.push(admin);
    db.audit(
        None,
        "auth.bootstrap_admin",
        "user",
        Some(&admin_id),
        "first administrator created via offline bootstrap",
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> BootstrapAdmin {
        BootstrapAdmin {
            email: "owner@example.com".into(),
            password: "Bootstrap-Test-1".into(),
        }
    }

    #[test]
    fn catalogue_seed_creates_no_accounts() {
        let mut db = Db::default();
        seed_catalogue(&mut db);
        assert_eq!(db.products.len(), 6);
        assert!(db.users.is_empty());
    }

    #[test]
    fn bootstrap_creates_first_admin_once_and_refuses_second() {
        let mut db = Db::default();
        seed_catalogue(&mut db);
        assert!(bootstrap_admin(&mut db, &spec()).unwrap());
        assert_eq!(db.users.len(), 1);
        assert_eq!(db.users[0].role, Role::SuperAdmin);
        assert!(db.users[0].password_hash.is_some());
        // Second bootstrap (even different email) refused: admin exists.
        let other = BootstrapAdmin {
            email: "second@example.com".into(),
            password: "Bootstrap-Test-2".into(),
        };
        assert!(bootstrap_admin(&mut db, &other).is_err());
        assert_eq!(db.users.len(), 1);
    }

    #[test]
    fn bootstrap_refuses_taken_email_and_weak_password() {
        let mut db = Db::default();
        seed_catalogue(&mut db);
        db.users.push(UserRecord {
            id: new_id(),
            email: "owner@example.com".into(),
            full_name: "User".into(),
            role: Role::User,
            status: "active".into(),
            email_verified: false,
            auth_provider: "local".into(),
            password_hash: None,
            firebase_subject: None,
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
        });
        assert!(bootstrap_admin(&mut db, &spec()).is_err());
        let weak = BootstrapAdmin {
            email: "new@example.com".into(),
            password: "short".into(),
        };
        assert!(bootstrap_admin(&mut db, &weak).is_err());
        assert_eq!(db.users.len(), 1);
        assert_eq!(db.users[0].role, Role::User);
    }
    #[test]
    fn catalogue_seed_contains_no_user_data() {
        let mut db = Db::default();
        seed_catalogue(&mut db);
        assert_eq!(db.products.len(), 6);
        assert_eq!(db.networks.len(), 3);
        assert_eq!(db.plans.len(), 1);
        assert!(db.settings.is_some());
        assert!(db.users.is_empty());
        assert!(db.wallets.is_empty());
        assert!(db.ledger.is_empty());
        assert!(db.simulations.is_empty());
        assert!(db.notifications.is_empty());
        assert!(db.announcements.is_empty());
        assert!(db.invoices.is_empty());
        assert!(db.credit_requests.is_empty());
    }
}
