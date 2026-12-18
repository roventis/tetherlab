//! Seed data. The catalogue/network/plan/settings seed is product
//! configuration (no accounts, no credentials) and runs on a fresh store.
//! Known development accounts are compiled only into debug builds or the
//! explicit `dev-tools` feature AND require `TETHERLAB_SEED_DEV_ACCOUNTS=1`
//! with a development/test environment; a production release build contains
//! neither the accounts nor their passwords. The first production
//! administrator is created only through the explicit offline bootstrap
//! (`TETHERLAB_BOOTSTRAP_ADMIN_EMAIL` + password file), never silently.

use crate::auth::hash_password;
use crate::models::*;
use crate::store::Db;
#[cfg(any(debug_assertions, feature = "dev-tools"))]
use chrono::Duration;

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
        version: env!("CARGO_PKG_VERSION").to_string(),
        updated_at: now(),
    });

    db.announcements = vec![Announcement {
        id: new_id(),
        title: "Welcome to TETHERLAB (local development)".into(),
        body: "This is educational. USDT and credits are fictional, have no cash value, and never touch a blockchain. Testnet mode is read-only configuration in this build."
            .into(),
        active: true,
        created_at: now(),
        updated_at: now(),
    }];
}

/// Development/test accounts with known passwords. Compiled out of release
/// builds unless the `dev-tools` feature is explicitly enabled, and even
/// then only invoked under explicit environment opt-in (see store.rs).
#[cfg(any(debug_assertions, feature = "dev-tools"))]
pub fn seed_dev_accounts(db: &mut Db) {
    // Local-dev admin. Credentials come from env when provided; the fallback
    // is a documented development-only password for localhost use.
    let admin_email =
        std::env::var("SEED_ADMIN_EMAIL").unwrap_or_else(|_| "admin@tetherlab.local".to_string());
    let admin_password = std::env::var("SEED_ADMIN_PASSWORD")
        .unwrap_or_else(|_| "TetherLab-Dev-Admin-1".to_string());
    let admin = UserRecord {
        id: new_id(),
        email: admin_email.to_lowercase(),
        full_name: "TETHERLAB Admin (local dev)".into(),
        role: Role::SuperAdmin,
        status: "active".into(),
        email_verified: true,
        auth_provider: "local".into(),
        password_hash: hash_password(&admin_password).ok(),
        firebase_subject: None,
        auth_version: 0,
        subscription_tier: "pro".into(),
        subscription_expires_at: None,
        is_demonstration_account: false,
        created_at: now(),
        last_login_at: None,
    };
    db.wallets.push(Wallet {
        user_id: admin.id.clone(),
        demo_credit_balance: 100_000,
        updated_at: now(),
    });
    db.users.push(admin);

    // account with labelled sample activity.
    let demo = UserRecord {
        id: new_id(),
        email: "user@tetherlab.local".into(),
        full_name: "User (data)".into(),
        role: Role::User,
        status: "active".into(),
        email_verified: true,
        auth_provider: "local".into(),
        password_hash: hash_password("TetherLab-User-1").ok(),
        firebase_subject: None,
        auth_version: 0,
        subscription_tier: "free".into(),
        subscription_expires_at: None,
        is_demonstration_account: true,
        created_at: now() - Duration::days(21),
        last_login_at: None,
    };
    let demo_id = demo.id.clone();
    let demo_created_at = demo.created_at;
    db.users.push(demo);
    db.wallets.push(Wallet {
        user_id: demo_id.clone(),
        demo_credit_balance: 0,
        updated_at: now(),
    });
    let _ = db.apply_credit_delta_at(
        &demo_id,
        1000,
        "welcome_grant",
        "Welcome grant (fictional credits)",
        None,
        None,
        demo_created_at,
    );
    // A few labelled runs across recent days.
    let picks = [0usize, 4, 2, 0, 5, 1];
    for (i, pick) in picks.iter().enumerate() {
        let p = db.products[*pick].clone();
        let run_id = new_id();
        let created = now() - Duration::days((picks.len() - i) as i64 * 2);
        // Ledger entry carries the run's own (backdated) date, not the
        // seed day, so wallet history matches run history.
        let _ = db.apply_credit_delta_at(
            &demo_id,
            -p.demo_credit_cost,
            "simulation_spend",
            &format!("Run: {}", p.name),
            Some(&run_id),
            None,
            created,
        );
        db.simulations.push(SimulationRun {
            id: run_id,
            reference: reference("TL"),
            user_id: demo_id.clone(),
            product_id: p.id.clone(),
            product_name: p.name.clone(),
            network: p.network.clone(),
            mode: "local_simulation".into(),
            simulated_usdt_amount: p.simulated_usdt_amount,
            demo_credits_spent: p.demo_credit_cost,
            status: "completed".into(),
            steps: crate::simulator::educational_steps(&p),
            created_at: created,
        });
    }
    db.notify(
        &demo_id,
        "Data loaded",
        "Your account contains labelled activity so you can explore the interface. All values are fictional.",
        "info",
    );
    tracing::info!("seeded development accounts (explicit dev/test opt-in only)");
}

#[cfg(not(any(debug_assertions, feature = "dev-tools")))]
pub fn seed_dev_accounts(_db: &mut Db) {}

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
    fn seeded_ledger_entries_match_seeded_run_dates() {
        let mut db = Db::default();
        seed_catalogue(&mut db);
        seed_dev_accounts(&mut db);
        assert!(!db.simulations.is_empty());
        for run in &db.simulations {
            let entry = db
                .ledger
                .iter()
                .find(|e| e.reference_id.as_deref() == Some(run.id.as_str()))
                .expect("ledger entry for seeded run");
            assert_eq!(entry.created_at, run.created_at, "run {}", run.id);
            assert_eq!(entry.amount, -run.demo_credits_spent);
        }
        // Welcome grant is dated at account creation, before the runs.
        let demo = db
            .users
            .iter()
            .find(|u| u.is_demonstration_account)
            .unwrap();
        let grant = db
            .ledger
            .iter()
            .find(|e| e.entry_type == "welcome_grant")
            .unwrap();
        assert_eq!(grant.created_at, demo.created_at);
    }
}
