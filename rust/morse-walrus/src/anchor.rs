//! Anchoring the digest on-chain.
//!
//! Walrus proves *what* was stored; Arc proves *when* and *for which market* it
//! was committed. [`ProofAnchorer`] is the seam between the two, so this crate
//! works with `PulsWalrusRegistry.sol`, an equivalent registry of your own, or
//! no chain at all.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Everything a registry needs to record one proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofAnchor {
    /// Numeric market id (the same id the app uses in its database).
    pub market_id: u64,
    /// `0x`-prefixed SHA-256 digest of the exact bytes uploaded to Walrus.
    pub sha256_hash: String,
    /// Morse entry id (index inside the collection).
    pub morse_entry_id: String,
    /// Walrus blob id.
    pub walrus_blob_id: String,
    /// 1 = trade receipt, 2 = market resolution.
    pub proof_type: u8,
}

/// The receipt returned once the anchor transaction is mined.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorReceipt {
    /// Anchor transaction hash.
    pub tx_hash: String,
    /// Block the transaction landed in.
    pub block_number: String,
    /// Relayer address that paid for the anchor.
    pub relayer: String,
    /// Registry contract address.
    pub registry_address: String,
    /// Chain id (5042002 on Arc Testnet).
    pub chain_id: u64,
}

/// Implement this for your registry. The pipeline only ever calls
/// [`ProofAnchorer::anchor`], so a mock, an L2, or a queue is a drop-in.
#[async_trait]
pub trait ProofAnchorer: Send + Sync {
    /// Record `anchor` on-chain and return the mined receipt.
    async fn anchor(&self, anchor: &ProofAnchor) -> Result<AnchorReceipt, String>;
}

/// Anchors nothing. Use it when you want Walrus proofs without a chain, or in
/// tests where the payload hash is what matters.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopAnchorer;

#[async_trait]
impl ProofAnchorer for NoopAnchorer {
    async fn anchor(&self, _anchor: &ProofAnchor) -> Result<AnchorReceipt, String> {
        Err("NoopAnchorer: on-chain anchoring is disabled".to_string())
    }
}

/// Anchors proofs on `PulsWalrusRegistry.sol` from a relayer wallet.
///
/// Available with `features = ["arc"]`. The relayer — not the end user — pays
/// gas, so a user who trades from a Google-login Circle wallet never needs a
/// Sui key or a second EVM wallet.
///
/// ```no_run
/// # #[cfg(feature = "arc")]
/// # async fn demo() -> Result<(), String> {
/// use morse_walrus::ArcRegistryAnchor;
///
/// let anchorer = ArcRegistryAnchor::from_key(
///     "0x50cbe4a7803797fec7e6a3542f38de2ed5bb81f6", // PulsWalrusRegistry
///     std::env::var("RELAYER_PRIVATE_KEY").unwrap(), // never hard-code this
///     "https://rpc.testnet.arc.network",
/// )?;
/// # let _ = anchorer;
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "arc")]
pub use alloy_anchor::ArcRegistryAnchor;

#[cfg(feature = "arc")]
mod alloy_anchor {
    use alloy::network::EthereumWallet;
    use alloy::primitives::{hex, Address, B256, U256};
    use alloy::providers::ProviderBuilder;
    use alloy::signers::local::PrivateKeySigner;
    use alloy::sol;
    use async_trait::async_trait;
    use tokio::sync::Mutex as AsyncMutex;

    use super::{AnchorReceipt, ProofAnchor, ProofAnchorer};

    sol! {
        #[allow(missing_docs)]
        #[sol(rpc)]
        interface IPulsWalrusRegistry {
            function anchorProof(
                uint256 marketId,
                bytes32 sha256Hash,
                string calldata morseEntryId,
                string calldata walrusBlobId,
                uint8 proofType
            ) external;

            function totalProofs() external view returns (uint256);
        }
    }

    /// The Arc Testnet chain id.
    pub const ARC_CHAIN_ID: u64 = 5_042_002;

    /// A [`ProofAnchorer`] that signs `anchorProof` with a local relayer key.
    pub struct ArcRegistryAnchor {
        registry: Address,
        signer: PrivateKeySigner,
        rpc_url: String,
        /// One anchor at a time per relayer keeps the nonce queue predictable.
        send_lock: AsyncMutex<()>,
    }

    impl ArcRegistryAnchor {
        /// Builds an anchorer from a hex private key.
        ///
        /// The key is read here, never logged, and never embedded in a proof.
        pub fn from_key(registry: &str, private_key: &str, rpc_url: &str) -> Result<Self, String> {
            let registry: Address = registry
                .trim()
                .parse()
                .map_err(|e| format!("invalid registry address: {e}"))?;
            let signer: PrivateKeySigner = private_key
                .trim()
                .strip_prefix("0x")
                .unwrap_or(private_key.trim())
                .parse()
                .map_err(|e| format!("invalid relayer private key: {e}"))?;
            Ok(Self {
                registry,
                signer,
                rpc_url: rpc_url.to_string(),
                send_lock: AsyncMutex::new(()),
            })
        }

        /// The relayer address that will appear on-chain.
        pub fn relayer(&self) -> Address {
            self.signer.address()
        }

        /// Total number of proofs ever anchored (any market).
        pub async fn total_proofs(&self) -> Result<u64, String> {
            let provider = ProviderBuilder::new().connect_http(
                self.rpc_url
                    .parse()
                    .map_err(|e| format!("invalid RPC URL: {e}"))?,
            );
            let reg = IPulsWalrusRegistry::new(self.registry, &provider);
            let total = reg
                .totalProofs()
                .call()
                .await
                .map_err(|e| format!("totalProofs failed: {e}"))?;
            Ok(total.try_into().unwrap_or(u64::MAX))
        }
    }

    fn hash_to_b256(sha256_hex_str: &str, fallback_seed: &str) -> B256 {
        let clean = sha256_hex_str.strip_prefix("0x").unwrap_or(sha256_hex_str);
        match hex::decode(clean) {
            Ok(bytes) if bytes.len() == 32 => B256::from_slice(&bytes),
            _ => alloy::primitives::keccak256(fallback_seed.as_bytes()),
        }
    }

    #[async_trait]
    impl ProofAnchorer for ArcRegistryAnchor {
        async fn anchor(&self, anchor: &ProofAnchor) -> Result<AnchorReceipt, String> {
            let wallet = EthereumWallet::from(self.signer.clone());
            let provider = ProviderBuilder::new().wallet(wallet).connect_http(
                self.rpc_url
                    .parse()
                    .map_err(|e| format!("invalid RPC URL: {e}"))?,
            );

            let hash = hash_to_b256(&anchor.sha256_hash, &anchor.walrus_blob_id);
            let relayer = self.signer.address();

            let _guard = self.send_lock.lock().await;
            let reg = IPulsWalrusRegistry::new(self.registry, &provider);

            let mut last_err = String::new();
            for attempt in 0..3u64 {
                match reg
                    .anchorProof(
                        U256::from(anchor.market_id),
                        hash,
                        anchor.morse_entry_id.clone(),
                        anchor.walrus_blob_id.clone(),
                        anchor.proof_type,
                    )
                    .send()
                    .await
                {
                    Ok(pending) => {
                        let receipt = pending
                            .get_receipt()
                            .await
                            .map_err(|e| format!("anchorProof receipt failed: {e}"))?;
                        return Ok(AnchorReceipt {
                            tx_hash: format!("{:#x}", receipt.transaction_hash),
                            block_number: receipt.block_number.unwrap_or(0).to_string(),
                            relayer: format!("{relayer:#x}"),
                            registry_address: format!("{:#x}", self.registry),
                            chain_id: ARC_CHAIN_ID,
                        });
                    }
                    Err(e) => {
                        last_err = format!("anchorProof tx failed: {e}");
                        // Public RPCs throttle; a short backoff turns a 429 into
                        // a slow anchor instead of a lost proof.
                        if last_err.contains("429") && attempt < 2 {
                            tokio::time::sleep(std::time::Duration::from_millis(
                                1_200 * (attempt + 1),
                            ))
                            .await;
                            continue;
                        }
                        return Err(last_err);
                    }
                }
            }
            Err(last_err)
        }
    }
}
