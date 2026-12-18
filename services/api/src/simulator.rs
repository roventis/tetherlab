//! LOCAL SIMULATION engine.
//!
//! Produces an educational step log for a fictional transfer. It performs no
//! blockchain interaction, creates no hashes, and claims no confirmations.
//! Testnet mode is a separate, read-only configuration surface (see
//! `NetworkConfig::broadcast_available`, always false in this build).

use crate::models::{Product, SimulationStep};

pub fn educational_steps(product: &Product) -> Vec<SimulationStep> {
    let (fee_note, confirm_note) = match product.network.as_str() {
        "trc20" => (
            "On TRON, transfers consume bandwidth/energy instead of a gas auction; TRC-20 USDT moves on mainnet would need TRX for fees. This simulation charges fictional demo credits only.",
            "A real TRC-20 transfer is typically confirmed by solidified blocks in about a minute. No block exists here — this is a local step log, not a confirmation.",
        ),
        "erc20" => (
            "On Ethereum, an ERC-20 transfer pays gas priced in gwei; the sender needs ETH, not USDT, for fees. This simulation charges fictional demo credits only.",
            "A real ERC-20 transfer finalizes after block confirmations on-chain. No block exists here — this is a local step log, not a confirmation.",
        ),
        _ => (
            "On BNB Smart Chain, a BEP-20 transfer pays gas in BNB. This simulation charges fictional demo credits only.",
            "A real BEP-20 transfer confirms within seconds on-chain. No block exists here — this is a local step log, not a confirmation.",
        ),
    };
    vec![
        SimulationStep {
            label: "Simulation created (local only)".into(),
            detail: format!(
                "{} simulated USDT on {} — fictional educational value, not real USDT and not redeemable.",
                product.simulated_usdt_amount, product.network.to_uppercase()
            ),
            at_offset_ms: 0,
        },
        SimulationStep {
            label: "Demo credits debited".into(),
            detail: format!(
                "{} fictional demo credits were debited atomically by the server. Demo credits have no cash value.",
                product.demo_credit_cost
            ),
            at_offset_ms: 120,
        },
        SimulationStep {
            label: "Fee model explained".into(),
            detail: fee_note.into(),
            at_offset_ms: 450,
        },
        SimulationStep {
            label: "Confirmation model explained".into(),
            detail: confirm_note.into(),
            at_offset_ms: 900,
        },
        SimulationStep {
            label: "Simulation completed".into(),
            detail:
                "Local simulation finished. Nothing was broadcast to any network; there is no transaction hash."
                    .into(),
            at_offset_ms: 1400,
        },
    ]
}
