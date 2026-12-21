mod auth;
mod db;
mod firestore;
mod import;
mod models;
mod payments;
mod routes;
mod seed;
mod simulator;
mod store;
mod uploads;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

/// Security headers on every API response (found missing by local
/// non-destructive security probes, 2026-12-17). API serves JSON only.
async fn security_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        axum::http::header::X_FRAME_OPTIONS,
        axum::http::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        axum::http::HeaderName::from_static("permissions-policy"),
        axum::http::HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    response
}

fn db_path_from_env(data_dir: &std::path::Path) -> PathBuf {
    std::env::var("TETHERLAB_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_dir.join("tetherlab.db"))
}

/// Operator commands (Phase 6D). Deliberate, local, explicit; none run
/// automatically at server startup and none touch production data.
///   db-status | db-migrate | db-backup <dest> | db-restore <src> <dest>
///   import-json --dry-run <source.json>
///   import-json --apply <source.json> --checksum <sha256>
fn operator_command(args: &[String], data_dir: &std::path::Path) -> Option<i32> {
    let command = args.get(1)?.as_str();
    let db_path = db_path_from_env(data_dir);
    // Read/operator commands must not create a database beside a legacy
    // JSON store and thereby defeat the import guard (H4), except the
    // explicit importer itself.
    let legacy_json = data_dir.join("tetherlab-local.json");
    if command != "import-json" && legacy_json.exists() && !db_path.exists() {
        eprintln!(
            "error: legacy JSON store {legacy_json:?} exists but no database {db_path:?}; run `import-json --dry-run` then `import-json --apply --checksum <sha256>` first. Nothing created."
        );
        return Some(2);
    }
    if command == "db-status" && !db_path.exists() {
        eprintln!("error: database {db_path:?} does not exist; db-status never creates it");
        return Some(2);
    }
    let result: Result<String, String> = match command {
        "db-status" => (|| {
            let database = db::Database::open(&db_path)?;
            let mut out = format!("database={db_path:?}\nbackend=sqlite_relational\n");
            for (version, name, applied_at) in database.migration_status()? {
                out.push_str(&format!(
                    "migration {version} {name} applied_at={applied_at}\n"
                ));
            }
            for (table, count) in database.table_counts()? {
                out.push_str(&format!("count.{table}={count}\n"));
            }
            database.verify_integrity()?;
            out.push_str("integrity=ok\n");
            Ok(out)
        })(),
        "db-migrate" => (|| {
            let database = db::Database::open(&db_path)?;
            Ok(format!(
                "migrations current: {:?}\n",
                database.migration_status()?
            ))
        })(),
        "db-backup" => (|| {
            let dest = args.get(2).ok_or("usage: db-backup <dest>")?;
            let database = db::Database::open(&db_path)?;
            let checksum = database.backup_to(&PathBuf::from(dest))?;
            Ok(format!("backup={dest} sha256={checksum}\n"))
        })(),
        "db-restore" => (|| {
            let src = args.get(2).ok_or("usage: db-restore <src> <dest>")?;
            let dest = args.get(3).ok_or("usage: db-restore <src> <dest>")?;
            let checksum = db::restore_backup(&PathBuf::from(src), &PathBuf::from(dest))?;
            Ok(format!("restored={dest} sha256={checksum}\n"))
        })(),
        "import-json" => (|| {
            let mode = args.get(2).map(|s| s.as_str()).unwrap_or("");
            let source = args.get(3).ok_or(
                "usage: import-json --dry-run <source.json> | --apply <source.json> --checksum <sha256>",
            )?;
            match mode {
                "--dry-run" => Ok(import::dry_run(&PathBuf::from(source))?.render()),
                "--apply" => {
                    let checksum = args
                        .windows(2)
                        .find(|w| w[0] == "--checksum")
                        .map(|w| w[1].clone())
                        .ok_or("import-json --apply requires --checksum <sha256> from a dry-run")?;
                    Ok(import::apply(&PathBuf::from(source), &db_path, &checksum)?.render())
                }
                _ => Err("usage: import-json --dry-run|--apply <source.json>".to_string()),
            }
        })(),
        other => Err(format!(
            "unknown command {other:?}; expected db-status|db-migrate|db-backup|db-restore|import-json (no server started)"
        )),
    };
    match result {
        Ok(out) => {
            print!("{out}");
            Some(0)
        }
        Err(e) => {
            eprintln!("error: {e}");
            Some(2)
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tetherlab_api=info,tower_http=warn".into()),
        )
        .init();

    let data_dir =
        PathBuf::from(std::env::var("TETHERLAB_DATA_DIR").unwrap_or_else(|_| "data".to_string()));
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = operator_command(&args, &data_dir) {
        std::process::exit(code);
    }
    // AuthConfig::from_env validates AUTH_MODE, TETHERLAB_ENV, cookie
    // config, CORS_ORIGINS, JWT_SECRET and Firebase project, exiting
    // non-zero on any invalid value (fail closed at startup).
    let auth = auth::AuthConfig::from_env(&data_dir);
    let port = match auth::parse_port(std::env::var("PORT").ok().as_deref()) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!("{e}");
            std::process::exit(2);
        }
    };
    let db_path = db_path_from_env(&data_dir);
    let legacy_json = data_dir.join("tetherlab-local.json");
    if legacy_json.exists() && !db_path.exists() {
        // Never auto-migrate or overwrite owner JSON data. The operator
        // must run the explicit importer (dry-run first).
        tracing::error!(
            "legacy JSON store {legacy_json:?} exists but no database {db_path:?}; run `import-json --dry-run` then `import-json --apply --checksum <sha256>`. JSON file preserved untouched."
        );
        std::process::exit(2);
    }
    let store = match store::Store::open(db_path) {
        Ok(store) => store,
        Err(e) => {
            tracing::error!("database open failed (fail closed, no JSON fallback): {e}");
            std::process::exit(2);
        }
    };
    let provider = match payments::provider_from_env() {
        Ok(p) => p,
        Err(e) => {
            tracing::error!("{e}");
            std::process::exit(2);
        }
    };
    if let Some(fs) = firestore::FirestoreConfig::from_env() {
        tracing::warn!(
            "Firestore configured for project {} (emulator: {:?}) — adapter is PARTIAL in this build; relational database remains authoritative until emulator verification",
            fs.project_id,
            fs.emulator_host
        );
    }
    tracing::info!(
        "auth_mode={} env={} store={} payment_provider={} test_double={}",
        auth.mode,
        auth.env,
        store.backend_name,
        provider.name(),
        provider.is_test_double()
    );

    // CORS: exact origin allowlist (validated in AuthConfig), credentials
    // enabled for the HttpOnly refresh cookie, explicit method/header
    // allowlists — never Any.
    let origins: Vec<axum::http::HeaderValue> = auth
        .cors_origins
        .iter()
        .map(|o| {
            o.parse()
                .unwrap_or_else(|_| panic!("validated CORS origin must parse: {o}"))
        })
        .collect();
    let state = Arc::new(routes::AppState::new(store, auth, provider));
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PATCH,
            axum::http::Method::DELETE,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderName::from_static("idempotency-key"),
            axum::http::HeaderName::from_static("x-tetherlab-csrf"),
            axum::http::HeaderName::from_static("x-tetherlab-app"),
        ]);
    let app = routes::router(state)
        .layer(axum::middleware::from_fn(security_headers))
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tracing::info!("TETHERLAB API listening on http://{addr} (local development)");
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind API port");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .expect("serve API");
}
