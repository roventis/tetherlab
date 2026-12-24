//! LOCAL engine.
//!
//! Produces order step logs for fictional orders. It performs no
//! blockchain interaction, creates no hashes, and claims no confirmations.
//! Testnet mode is a separate, read-only configuration surface (see
//! `NetworkConfig::broadcast_available`, always false in this build).

use crate::models::SimulationStep;

/// Trimmed amount for user-facing text ("1000", "12.5"), same as PHP.
pub fn format_amount(amount: f64) -> String {
    let s = format!("{amount:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Order step logs, same content as php-api/lib/domain.php. Buying
/// creates a PENDING order: credits are held (already debited) until an
/// administrator completes or rejects it. Fictional, in-app only —
/// nothing is ever sent to any external wallet.
pub fn pending_order_steps(credits: i64, duration_days: i64) -> Vec<SimulationStep> {
    vec![SimulationStep {
        label: "Pending admin review".into(),
        detail: format!(
            "{credits} fictional credits are held for this {duration_days}-day order while an administrator reviews it. Fictional and in-app only — nothing is sent to any external wallet."
        ),
        at_offset_ms: 0,
    }]
}

pub fn completed_order_steps(amount: f64, duration_days: i64) -> Vec<SimulationStep> {
    vec![SimulationStep {
        label: "Completed".into(),
        detail: format!(
            "Administrator completed this {duration_days}-day order. {} USDT is fictional and in-app only — nothing was sent to any external wallet and there is no transaction hash.",
            format_amount(amount)
        ),
        at_offset_ms: 0,
    }]
}

pub fn rejected_order_steps(credits: i64, duration_days: i64) -> Vec<SimulationStep> {
    vec![SimulationStep {
        label: "Rejected — credits refunded".into(),
        detail: format!(
            "{credits} fictional credits were refunded to the in-app balance for this {duration_days}-day order. Fictional and in-app only — nothing was sent to any external wallet."
        ),
        at_offset_ms: 0,
    }]
}
