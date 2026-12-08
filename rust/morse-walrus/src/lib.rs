//! # morse-walrus
//!
//! Tamper-evident provenance for an on-chain app, in one pipeline:
//!
//! ```text
//!  JSON payload ──► SHA-256 ──► Walrus blob (via Morse CLI) ──► anchorProof() on Arc
//!       │              │                │                            │
//!       └── what the app decided   what the chain stores      what users can verify
//! ```
//!
//! The chain cannot hold a full AI trade receipt or a resolution rationale, and
//! it should not: bytes are expensive, and a contract cannot verify JSON.
//! Instead the app stores the payload on Walrus, keeps the SHA-256 digest, and
//! anchors `(marketId, sha256, morseEntryId, walrusBlobId, proofType)` on-chain.
//! Anyone can later fetch the blob, re-hash it and compare — no trust in the
//! operator required.
//!
//! ## Why the queue
//!
//! Walrus writes go through Sui objects owned by one account. Two concurrent
//! `morse entry add` calls contend for the same owned object and one aborts with
//! an object-lock error. [`MorseProofService`] therefore runs a strict FIFO
//! worker: exactly one CLI invocation at a time, callers await their turn, and
//! transient failures retry with exponential backoff.
//!
//! ## What you have to provide
//!
//! * A funded Sui testnet key with SUI (gas) and WAL (storage) — see the
//!   [Morse quick start](https://docs.morsecms.xyz/quick-start-cli.html).
//! * A publication slug and a collection name (`trade-proofs`, `resolutions`, …).
//! * A [`ProofAnchorer`]. Use [`ArcRegistryAnchor`] (feature `arc`) with the
//!   deployed `PulsWalrusRegistry.sol`, or implement the trait for your own
//!   contract. [`NoopAnchorer`] is provided so you can run Walrus-only.
//!
//! ```no_run
//! use std::sync::Arc;
//! use morse_walrus::{MorseProofConfig, MorseProofService, RecordProofInput, CliMorseRunner, NoopAnchorer};
//! # async fn run() -> Result<(), String> {
//! let service = MorseProofService::new(
//!     MorseProofConfig::new("my-publication"),
//!     Arc::new(CliMorseRunner::default()),
//!     Arc::new(NoopAnchorer),
//! );
//!
//! let proof = service
//!     .record_proof(RecordProofInput {
//!         market_id: 42,
//!         slug: "btc-150k-2026".into(),
//!         proof_type: morse_walrus::PROOF_TYPE_AI_TRADE_RECEIPT,
//!         payload: serde_json::json!({ "side": "YES", "amountUsdc": "1.000000" }),
//!         anchor_onchain: true,
//!     })
//!     .await?;
//!
//! println!("{} -> {}", proof.walrus_blob_id, proof.sha256_hash);
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod anchor;
pub mod morse;
pub mod service;

#[cfg(feature = "walrus-read")]
pub mod walrus;

/// `PulsWalrusRegistry.proofType` for an autonomous-agent trade receipt.
pub const PROOF_TYPE_AI_TRADE_RECEIPT: u8 = 1;
/// `PulsWalrusRegistry.proofType` for a market resolution.
pub const PROOF_TYPE_MARKET_RESOLUTION: u8 = 2;

#[cfg(feature = "arc")]
pub use anchor::ArcRegistryAnchor;
pub use anchor::{AnchorReceipt, NoopAnchorer, ProofAnchor, ProofAnchorer};
pub use morse::{
    parse_morse_stdout, strip_ansi, validate_slug, CliMorseRunner, MorseOutput, MorseRunner,
};
pub use service::{
    MorseProofConfig, MorseProofService, RecordProofInput, RecordProofResult,
    COLLECTION_RESOLUTIONS, COLLECTION_TRADE_PROOFS,
};
#[cfg(feature = "walrus-read")]
pub use walrus::{sha256_hex, VerifyReport, WalrusClient, TESTNET_AGGREGATOR};
