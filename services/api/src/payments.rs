//! Crypto subscription payments — provider adapter architecture.
//!
//! Rules enforced here:
//! - Payments buy software access only; they never buy tokens or demo credits.
//! - Entitlement is granted ONLY after independent verification: a webhook
//!   whose HMAC signature validates against the provider secret, matched to
//!   an open invoice by reference, amount and currency, processed
//!   idempotently. Client claims and admin "manual approve" can never grant
//!   access (admin review can only reject / mark refunded).
//! - No seed phrases or private keys are ever requested or stored.
//! - This build ships `LocalTestDoubleProvider`, clearly labelled in API
//!   responses and UI. It invents no receiving address (`payment_address`
//!   stays null) and its "verified" events are test events, usable only when
//!   `ALLOW_TEST_PAYMENTS=1` (local development).
//!
//! A real provider (e.g. self-hosted BTCPay Server, or a hosted processor)
//! implements `PaymentProvider` server-side with credentials from env/secret
//! manager; webhook verification follows that provider's documented scheme
//! (BTCPay: HMAC-SHA256 `BTCPay-Sig` over the raw body).

use hmac::{Hmac, Mac};
use sha2::Sha256;

pub trait PaymentProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn is_test_double(&self) -> bool;
    /// Create a provider-side invoice. Returns (provider_invoice_id,
    /// payment_address). The test double returns (None, None): it must never
    /// fabricate a receiving address.
    fn create_invoice(
        &self,
        reference: &str,
        amount: &str,
        currency: &str,
        network: &str,
    ) -> Result<(Option<String>, Option<String>), String>;
    /// Verify a webhook signature over the exact raw body.
    fn verify_webhook(&self, secret: &str, raw_body: &[u8], signature_hex: &str) -> bool;
}

pub struct LocalTestDoubleProvider;

impl PaymentProvider for LocalTestDoubleProvider {
    fn name(&self) -> &'static str {
        "local_test_double"
    }
    fn is_test_double(&self) -> bool {
        true
    }
    fn create_invoice(
        &self,
        _reference: &str,
        _amount: &str,
        _currency: &str,
        _network: &str,
    ) -> Result<(Option<String>, Option<String>), String> {
        Ok((None, None))
    }
    fn verify_webhook(&self, secret: &str, raw_body: &[u8], signature_hex: &str) -> bool {
        verify_hmac_sha256(secret, raw_body, signature_hex)
    }
}

pub fn sign_hmac_sha256(secret: &str, raw_body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC key");
    mac.update(raw_body);
    hex::encode(mac.finalize().into_bytes())
}

pub fn verify_hmac_sha256(secret: &str, raw_body: &[u8], signature_hex: &str) -> bool {
    let expected = sign_hmac_sha256(secret, raw_body);
    // Constant-time comparison.
    let a = expected.as_bytes();
    let b = signature_hex.trim().to_lowercase();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Select the configured provider. Only the labelled test double exists in
/// this build; unknown names fail closed instead of silently faking payments.
pub fn provider_from_env() -> Result<Box<dyn PaymentProvider>, String> {
    match std::env::var("PAYMENT_PROVIDER")
        .unwrap_or_else(|_| "local_test_double".into())
        .as_str()
    {
        "local_test_double" => Ok(Box::new(LocalTestDoubleProvider)),
        other => Err(format!(
            "payment provider '{other}' is not implemented in this build; refusing to fake payments"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_signature_roundtrip() {
        let body = br#"{"reference":"INV-1","status":"paid"}"#;
        let sig = sign_hmac_sha256("secret", body);
        assert!(verify_hmac_sha256("secret", body, &sig));
        assert!(!verify_hmac_sha256("secret", body, "00"));
        assert!(!verify_hmac_sha256("wrong", body, &sig));
        assert!(!verify_hmac_sha256("secret", b"tampered", &sig));
    }

    #[test]
    fn test_double_never_invents_address() {
        let p = LocalTestDoubleProvider;
        let (id, addr) = p.create_invoice("INV-1", "10", "USDT", "trc20").unwrap();
        assert!(id.is_none() && addr.is_none());
        assert!(p.is_test_double());
    }
}
