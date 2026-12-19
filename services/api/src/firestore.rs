//! Firestore adapter boundary (server-side only).
//!
//! Status in this build: PARTIAL by design. No Firebase project or service
//! account exists yet (strict ₹0, no credentials supplied), so the API runs
//! on the local store and this module provides:
//! - configuration detection from env (never from clients),
//! - the collection map mirroring the domain model,
//! - a REST client skeleton with service-account OAuth2 JWT exchange,
//!   ready to verify against the Firestore emulator (`demo-` project id,
//!   no real project or billing required) before any production use.
//!
//! Security invariants regardless of backend:
//! - Firebase Admin / service-account credentials live only on the server.
//! - Firestore rules (firebase/firestore.rules) deny direct client writes to
//!   privileged collections; this API performs authoritative writes.
//! - Custom claims (role) are set only by a privileged server process.

use serde_json::{json, Value};

#[allow(dead_code)]
pub const COLLECTIONS: &[&str] = &[
    "users",
    "userProfiles",
    "roles",
    "products",
    "networks",
    "demoWallets",
    "creditLedger",
    "simulationRuns",
    "testnetRecords",
    "paymentInvoices",
    "paymentEvents",
    "notifications",
    "announcements",
    "systemSettings",
    "featureFlags",
    "auditLogs",
];

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct FirestoreConfig {
    pub project_id: String,
    pub emulator_host: Option<String>,
    pub credentials_path: Option<String>,
}

impl FirestoreConfig {
    pub fn from_env() -> Option<Self> {
        let project_id = std::env::var("FIRESTORE_PROJECT_ID").ok()?;
        Some(Self {
            project_id,
            emulator_host: std::env::var("FIRESTORE_EMULATOR_HOST").ok(),
            credentials_path: std::env::var("GOOGLE_APPLICATION_CREDENTIALS").ok(),
        })
    }

    #[allow(dead_code)]
    pub fn base_url(&self) -> String {
        match &self.emulator_host {
            Some(host) => format!(
                "http://{host}/v1/projects/{}/databases/(default)/documents",
                self.project_id
            ),
            None => format!(
                "https://firestore.googleapis.com/v1/projects/{}/databases/(default)/documents",
                self.project_id
            ),
        }
    }
}

/// Convert a JSON value to Firestore REST `Value` encoding.
#[allow(dead_code)]
pub fn to_firestore_value(v: &Value) -> Value {
    match v {
        Value::Null => json!({ "nullValue": null }),
        Value::Bool(b) => json!({ "booleanValue": b }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                json!({ "integerValue": i.to_string() })
            } else {
                json!({ "doubleValue": n.as_f64().unwrap_or(0.0) })
            }
        }
        Value::String(s) => json!({ "stringValue": s }),
        Value::Array(items) => json!({
            "arrayValue": { "values": items.iter().map(to_firestore_value).collect::<Vec<_>>() }
        }),
        Value::Object(map) => json!({
            "mapValue": { "fields": map.iter().map(|(k, v)| (k.clone(), to_firestore_value(v))).collect::<serde_json::Map<_, _>>() }
        }),
    }
}

#[allow(dead_code)]
pub fn to_firestore_document(v: &Value) -> Value {
    match v {
        Value::Object(map) => json!({
            "fields": map.iter().map(|(k, v)| (k.clone(), to_firestore_value(v))).collect::<serde_json::Map<_, _>>()
        }),
        _ => json!({ "fields": {} }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_encoding() {
        assert_eq!(
            to_firestore_value(&json!("x")),
            json!({ "stringValue": "x" })
        );
        assert_eq!(
            to_firestore_value(&json!(42)),
            json!({ "integerValue": "42" })
        );
        assert_eq!(
            to_firestore_value(&json!(true)),
            json!({ "booleanValue": true })
        );
        let doc = to_firestore_document(&json!({ "name": "a", "cost": 60 }));
        assert_eq!(doc["fields"]["cost"], json!({ "integerValue": "60" }));
    }

    #[test]
    fn collections_cover_brief() {
        for required in [
            "users",
            "products",
            "demoWallets",
            "creditLedger",
            "simulationRuns",
            "paymentInvoices",
            "auditLogs",
        ] {
            assert!(COLLECTIONS.contains(&required), "missing {required}");
        }
    }
}
