//! Native client contract test against a fresh isolated API store.
//! Run: TETHERLAB_TEST_API=http://127.0.0.1:8799 cargo test --test api_contract -- --ignored

use tetherlab_desktop_native::api::{new_idempotency_key, ApiClient};

#[tokio::test]
#[ignore = "requires fresh isolated TETHERLAB API store"]
async fn native_client_full_flow() {
    let base = std::env::var("TETHERLAB_TEST_API").expect("TETHERLAB_TEST_API");
    let api = ApiClient::new(base);
    assert_eq!(api.health().await.unwrap().status, "ok");
    let config = api.public_config().await.unwrap();
    assert_eq!(config.networks.len(), 3);
    assert!(config.networks.iter().all(|n| !n.broadcast_available));
    assert!(config
        .networks
        .iter()
        .filter(|n| n.id == "erc20" || n.id == "bep20")
        .all(|n| n.official_test_token_contract.is_none()));

    let email = format!("native-{}@example.com", uuid::Uuid::new_v4().simple());
    // Phase 6C native session: client_type=native, 15-minute access token
    // in memory, rotating refresh token persisted via the persister.
    let persisted = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = persisted.clone();
    api.set_refresh_persister(move |token| {
        recorded.lock().unwrap().push(token.map(str::to_owned));
        true
    });
    let auth = api
        .register("Native Tester", &email, "Native-Test-1")
        .await
        .unwrap();
    assert_eq!(auth.expires_in, Some(900));
    let first_refresh = auth
        .refresh_token
        .clone()
        .expect("native register returns refresh_token");
    assert!(api.adopt_auth(&auth));
    assert_eq!(api.refresh_token().as_deref(), Some(first_refresh.as_str()));
    assert_eq!(api.me().await.unwrap().user.email, email);

    let products = api.products("?page=1&page_size=12").await.unwrap();
    assert_eq!(products.total, 6);
    let wallet = api.wallet().await.unwrap().wallet;
    assert!(wallet.demo_credit_balance > 0.0);

    let product = products
        .items
        .iter()
        .find(|p| p.demo_credit_cost <= wallet.demo_credit_balance)
        .expect("affordable product")
        .clone();
    let key = new_idempotency_key();
    let first = api.run_simulation(&product.id, &key, 180).await.unwrap();
    let replay = api.run_simulation(&product.id, &key, 180).await.unwrap();
    assert_eq!(first.run.id, replay.run.id, "idempotent replay");
    assert_eq!(first.run.duration_days, 180);
    assert!(first.run.reference.starts_with("TL-"));
    assert_eq!(
        first.wallet.demo_credit_balance,
        wallet.demo_credit_balance - product.price_180()
    );

    let history = api.simulations("?page=1&page_size=15").await.unwrap();
    assert!(history.items.iter().any(|run| run.id == first.run.id));
    let searched = api
        .simulations(&format!(
            "?search={}&page=1&page_size=15",
            first.run.reference
        ))
        .await
        .unwrap();
    assert_eq!(searched.total, 1);

    // Purchase flow: needs admin-set payment wallet in the test store;
    // without it the server must refuse (409), never invent an address.
    let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    match api
        .request_credits(
            100,
            "contract test",
            &"a".repeat(64),
            png_b64,
            "image/png",
            &new_idempotency_key(),
        )
        .await
    {
        Ok(request) => assert_eq!(request.request.status, "pending"),
        Err(error) => assert!(
            error.message.to_lowercase().contains("wallet"),
            "{}",
            error.message
        ),
    }

    let plans = api.plans().await.unwrap();
    assert!(!plans.items.is_empty());
    let invoice = api
        .create_invoice(&plans.items[0].id, "trc20", &new_idempotency_key())
        .await
        .unwrap()
        .invoice;
    assert!(invoice.provider_is_test_double);
    assert!(invoice.payment_address.is_none());
    let verified = api
        .simulate_verified_test_webhook(&invoice.id)
        .await
        .unwrap()
        .invoice;
    assert_eq!(verified.status, "verified_paid");

    let notifications = api.notifications("?page=1&page_size=15").await.unwrap();
    assert!(!notifications.items.is_empty());
    api.mark_all_notifications_read().await.unwrap();

    // Error format preserved.
    let error = api.login(&email, "wrong-password").await.unwrap_err();
    assert!(error.status >= 400);
    assert!(!error.code.is_empty());

    // Forgot is generic; a bogus reset token is rejected.
    assert!(!api
        .forgot_password("nobody@example.com")
        .await
        .unwrap()
        .message
        .is_empty());
    assert!(api
        .reset_password("bogus-reset-token", "Native-Test-2")
        .await
        .is_err());

    // Refresh rotates: new refresh token persisted, session still valid.
    api.refresh_session().await.unwrap();
    let rotated_refresh = api.refresh_token().expect("refresh token after rotation");
    assert_ne!(rotated_refresh, first_refresh);
    assert_eq!(
        persisted.lock().unwrap().last().cloned().flatten(),
        Some(rotated_refresh)
    );
    assert_eq!(api.me().await.unwrap().user.email, email);

    // Logout revokes server-side and clears locally.
    api.logout().await.unwrap();
    assert!(!api.has_session());
    assert_eq!(api.me().await.unwrap_err().status, 401);

    // Login again, then logout-all revokes every session.
    let auth = api.login(&email, "Native-Test-1").await.unwrap();
    assert_eq!(auth.expires_in, Some(900));
    assert!(auth.refresh_token.is_some());
    assert!(api.adopt_auth(&auth));
    api.logout_all().await.unwrap();
    assert!(!api.has_session());
    assert_eq!(api.me().await.unwrap_err().status, 401);

    // Password change revokes sessions: local session cleared, old
    // password rejected, new password signs in.
    let auth = api.login(&email, "Native-Test-1").await.unwrap();
    assert!(api.adopt_auth(&auth));
    api.change_password("Native-Test-1", "Native-Test-2")
        .await
        .unwrap();
    assert!(!api.has_session());
    assert!(api.login(&email, "Native-Test-1").await.is_err());
    let auth = api.login(&email, "Native-Test-2").await.unwrap();
    assert!(api.adopt_auth(&auth));
    assert_eq!(api.me().await.unwrap().user.email, email);
    api.logout().await.unwrap();
}
