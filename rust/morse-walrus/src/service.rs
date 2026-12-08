//! The proof pipeline: hash → Walrus (via Morse) → anchor.
//!
//! A single FIFO worker owns the CLI. Callers enqueue and await a oneshot
//! reply, which gives us three properties that matter in production:
//!
//! 1. **No Sui object contention.** Two `morse entry add` calls never overlap,
//!    so the owned `PublisherCap` is never double-spent.
//! 2. **Bounded concurrency under load.** A burst of trades queues instead of
//!    spawning dozens of node processes.
//! 3. **Retries live in one place.** Transient Walrus 5xx and upload-relay
//!    stalls back off exponentially without the caller knowing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};
use tracing::warn;
use uuid::Uuid;

use crate::anchor::{AnchorReceipt, ProofAnchor, ProofAnchorer};
use crate::morse::{parse_morse_stdout, validate_slug, MorseOutput, MorseRunner};

/// Morse collection that holds autonomous-agent trade receipts.
pub const COLLECTION_TRADE_PROOFS: &str = "trade-proofs";
/// Morse collection that holds market resolutions.
pub const COLLECTION_RESOLUTIONS: &str = "resolutions";

/// Knobs for the FIFO writer.
#[derive(Debug, Clone)]
pub struct MorseProofConfig {
    /// Morse publication slug (the "publication" the proofs live under).
    pub pub_slug: String,
    /// Where the temporary proof JSON is written before it is uploaded.
    pub tmp_dir: PathBuf,
    /// Retries after the first failed upload.
    pub max_retries: usize,
    /// Base delay; attempt *n* waits `retry_delay * 2^n`.
    pub retry_delay: Duration,
    /// Hard timeout for one CLI invocation. Walrus uploads are slow — 180 s in
    /// production — so this is generous on purpose.
    pub exec_timeout: Duration,
}

impl MorseProofConfig {
    /// Production defaults: system temp dir, 3 retries, 2 s base backoff,
    /// 180 s CLI timeout.
    pub fn new(pub_slug: impl Into<String>) -> Self {
        Self {
            pub_slug: pub_slug.into(),
            tmp_dir: std::env::temp_dir(),
            max_retries: 3,
            retry_delay: Duration::from_secs(2),
            exec_timeout: Duration::from_secs(180),
        }
    }

    /// Overrides the temporary directory used for the pre-upload JSON file.
    pub fn with_tmp_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.tmp_dir = dir.into();
        self
    }

    /// Overrides the retry count and base delay.
    pub fn with_retries(mut self, max_retries: usize, retry_delay: Duration) -> Self {
        self.max_retries = max_retries;
        self.retry_delay = retry_delay;
        self
    }

    /// Overrides the per-invocation CLI timeout.
    pub fn with_timeout(mut self, exec_timeout: Duration) -> Self {
        self.exec_timeout = exec_timeout;
        self
    }
}

/// One proof to record.
#[derive(Debug, Clone)]
pub struct RecordProofInput {
    /// Numeric market id.
    pub market_id: u64,
    /// Entry slug inside the collection (unique per proof is easiest to verify).
    pub slug: String,
    /// 1 = trade receipt, 2 = market resolution.
    pub proof_type: u8,
    /// The exact JSON payload to store. Serialised pretty-printed, so the hash
    /// covers the bytes that a human will read later.
    pub payload: serde_json::Value,
    /// Whether to call [`ProofAnchorer::anchor`] after the upload succeeds.
    pub anchor_onchain: bool,
}

/// What the pipeline produced, safe to return from an HTTP handler.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordProofResult {
    /// Market the proof belongs to.
    pub market_id: String,
    /// Entry slug.
    pub slug: String,
    /// Morse collection used.
    pub collection: String,
    /// 1 = trade receipt, 2 = market resolution.
    pub proof_type: u8,
    /// `0x`-prefixed SHA-256 of the uploaded bytes.
    pub sha256_hash: String,
    /// Size of the uploaded payload in bytes.
    pub bytes_length: usize,
    /// Morse entry id.
    pub entry_id: String,
    /// Sui transaction digest, when reported.
    pub sui_tx_digest: Option<String>,
    /// Walrus blob id.
    pub walrus_blob_id: String,
    /// Aggregator URL for the blob.
    pub walrus_view_url: String,
    /// Anchor receipt, when anchoring ran and succeeded.
    pub anchor: Option<AnchorReceipt>,
}

struct QueuedJob {
    input: RecordProofInput,
    reply: oneshot::Sender<Result<RecordProofResult, String>>,
}

/// Serialises Morse writes and owns the retry/anchor policy.
pub struct MorseProofService {
    config: MorseProofConfig,
    sender: mpsc::Sender<QueuedJob>,
    pending: Arc<AtomicUsize>,
}

impl MorseProofService {
    /// Spawns the FIFO worker. Must be called inside a Tokio runtime.
    pub fn new<R, A>(config: MorseProofConfig, runner: Arc<R>, anchorer: Arc<A>) -> Self
    where
        R: MorseRunner + 'static,
        A: ProofAnchorer + 'static,
    {
        // Small buffer: back-pressure is a feature, a 10k-deep queue is not.
        let (sender, mut receiver) = mpsc::channel::<QueuedJob>(64);
        let pending = Arc::new(AtomicUsize::new(0));
        let worker_config = config.clone();
        let worker_pending = pending.clone();

        tokio::spawn(async move {
            while let Some(job) = receiver.recv().await {
                let outcome = process_job(
                    &job.input,
                    &worker_config,
                    runner.as_ref(),
                    anchorer.as_ref(),
                )
                .await;
                worker_pending.fetch_sub(1, Ordering::SeqCst);
                // The caller may have timed out; that is not an error here.
                let _ = job.reply.send(outcome);
            }
        });

        Self {
            config,
            sender,
            pending,
        }
    }

    /// How many proofs are queued or in flight.
    pub fn pending_count(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }

    /// Adds a proof to the queue and waits for the upload (and optional anchor).
    ///
    /// Returns an error string when validation fails, the CLI fails, or the
    /// worker is gone. An anchor failure after a successful upload is *not* an
    /// error: the Walrus proof is already durable, so the result carries
    /// `anchor: None` and the caller can retry anchoring later.
    pub async fn record_proof(&self, input: RecordProofInput) -> Result<RecordProofResult, String> {
        if input.proof_type != crate::PROOF_TYPE_AI_TRADE_RECEIPT
            && input.proof_type != crate::PROOF_TYPE_MARKET_RESOLUTION
        {
            return Err("proofType must be 1 (AI_TRADE_RECEIPT) or 2 (MARKET_RESOLUTION)".into());
        }
        validate_slug(&input.slug, "slug")?;
        validate_slug(&self.config.pub_slug, "MORSE_PUB_SLUG")?;

        let (reply, rx) = oneshot::channel();
        self.pending.fetch_add(1, Ordering::SeqCst);

        if self.sender.send(QueuedJob { input, reply }).await.is_err() {
            self.pending.fetch_sub(1, Ordering::SeqCst);
            return Err("Morse FIFO worker channel closed".into());
        }

        rx.await
            .map_err(|_| "Morse FIFO worker dropped job".to_string())?
    }
}

async fn process_job<R, A>(
    input: &RecordProofInput,
    config: &MorseProofConfig,
    runner: &R,
    anchorer: &A,
) -> Result<RecordProofResult, String>
where
    R: MorseRunner,
    A: ProofAnchorer,
{
    let collection = if input.proof_type == crate::PROOF_TYPE_MARKET_RESOLUTION {
        COLLECTION_RESOLUTIONS
    } else {
        COLLECTION_TRADE_PROOFS
    };

    let json_string = serde_json::to_string_pretty(&input.payload)
        .map_err(|e| format!("Failed to serialize proof JSON: {e}"))?;
    let raw_bytes = json_string.as_bytes();

    let mut hasher = Sha256::new();
    hasher.update(raw_bytes);
    let sha256_hash = format!("0x{}", hex::encode(hasher.finalize()));

    let morse_out = write_to_morse_with_retry(
        &input.slug,
        &config.pub_slug,
        collection,
        raw_bytes,
        &config.tmp_dir,
        config.max_retries,
        config.retry_delay,
        config.exec_timeout,
        runner,
    )
    .await?;

    let anchor = if input.anchor_onchain {
        let anchor_input = ProofAnchor {
            market_id: input.market_id,
            sha256_hash: sha256_hash.clone(),
            morse_entry_id: morse_out.entry_id.clone(),
            walrus_blob_id: morse_out.walrus_blob_id.clone(),
            proof_type: input.proof_type,
        };
        match anchorer.anchor(&anchor_input).await {
            Ok(receipt) => Some(receipt),
            Err(e) => {
                // `AlreadyAnchored` is an idempotent re-run, not a failure.
                if !e.contains("AlreadyAnchored") && !e.contains("0xa0094ce3") {
                    warn!("[morse] on-chain anchor skipped after Walrus upload: {e}");
                }
                None
            }
        }
    } else {
        None
    };

    Ok(RecordProofResult {
        market_id: input.market_id.to_string(),
        slug: input.slug.clone(),
        collection: collection.to_string(),
        proof_type: input.proof_type,
        sha256_hash,
        bytes_length: raw_bytes.len(),
        entry_id: morse_out.entry_id,
        sui_tx_digest: morse_out.sui_tx_digest,
        walrus_blob_id: morse_out.walrus_blob_id,
        walrus_view_url: morse_out.walrus_view_url,
        anchor,
    })
}

#[allow(clippy::too_many_arguments)]
async fn write_to_morse_with_retry<R: MorseRunner>(
    slug: &str,
    pub_slug: &str,
    collection: &str,
    raw_bytes: &[u8],
    tmp_dir: &Path,
    max_retries: usize,
    retry_delay: Duration,
    exec_timeout: Duration,
    runner: &R,
) -> Result<MorseOutput, String> {
    let mut last_err = None;
    for attempt in 0..=max_retries {
        match exec_morse_once(
            slug,
            pub_slug,
            collection,
            raw_bytes,
            tmp_dir,
            exec_timeout,
            runner,
        )
        .await
        {
            Ok(out) => return Ok(out),
            Err(err) => {
                last_err = Some(err);
                if attempt < max_retries && !retry_delay.is_zero() {
                    let factor = 1u32.checked_shl(attempt as u32).unwrap_or(16);
                    tokio::time::sleep(retry_delay * factor).await;
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "Morse write failed".to_string()))
}

async fn exec_morse_once<R: MorseRunner>(
    slug: &str,
    pub_slug: &str,
    collection: &str,
    raw_bytes: &[u8],
    tmp_dir: &Path,
    exec_timeout: Duration,
    runner: &R,
) -> Result<MorseOutput, String> {
    let tmp_path = tmp_dir.join(format!("puls-proof-{}.json", Uuid::new_v4()));
    tokio::fs::write(&tmp_path, raw_bytes)
        .await
        .map_err(|e| format!("Failed to write temp proof file: {e}"))?;

    // The guard removes the plaintext payload even on the error paths; callers
    // may put prices or strategy in there.
    let _guard = TempFileGuard::new(tmp_path.clone());

    let args: Vec<String> = vec![
        "--json".to_string(),
        "entry".to_string(),
        "add".to_string(),
        slug.to_string(),
        "--file".to_string(),
        tmp_path.to_string_lossy().into_owned(),
        "-P".to_string(),
        pub_slug.to_string(),
        "-C".to_string(),
        collection.to_string(),
    ];

    let stdout = runner.run_entry_add(args, exec_timeout).await?;
    parse_morse_stdout(&stdout)
}

struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchor::NoopAnchorer;
    use crate::morse::MorseRunner;
    use async_trait::async_trait;
    use serde_json::json;

    struct MockRunner;

    #[async_trait]
    impl MorseRunner for MockRunner {
        async fn run_entry_add(
            &self,
            args: Vec<String>,
            _timeout: Duration,
        ) -> Result<String, String> {
            assert!(args.contains(&"--json".to_string()));
            assert!(args.contains(&"trade-proofs".to_string()));
            Ok(r#"{"entryId":0,"digest":"suiDigest1","blobId":"blob_walrus_mock_12345","viewUrl":"https://aggregator.walrus-testnet.walrus.space/v1/blobs/blob_walrus_mock_12345"}"#.to_string())
        }
    }

    struct CountingAnchorer(Arc<std::sync::atomic::AtomicUsize>);

    #[async_trait]
    impl ProofAnchorer for CountingAnchorer {
        async fn anchor(&self, anchor: &ProofAnchor) -> Result<AnchorReceipt, String> {
            assert_eq!(anchor.proof_type, 1);
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(AnchorReceipt {
                tx_hash: "0xanchor".into(),
                block_number: "1".into(),
                relayer: "0xrelayer".into(),
                registry_address: "0xregistry".into(),
                chain_id: 5_042_002,
            })
        }
    }

    fn service<A: ProofAnchorer + 'static>(anchorer: Arc<A>) -> MorseProofService {
        MorseProofService::new(
            MorseProofConfig::new("my-pub").with_retries(0, Duration::from_millis(1)),
            Arc::new(MockRunner),
            anchorer,
        )
    }

    #[tokio::test]
    async fn records_a_proof_and_hashes_the_exact_bytes() {
        let svc = service(Arc::new(NoopAnchorer));
        let result = svc
            .record_proof(RecordProofInput {
                market_id: 42,
                slug: "btc-demo-bet".into(),
                proof_type: 1,
                payload: json!({ "side": "YES", "amountUsdc": "1.00" }),
                anchor_onchain: false,
            })
            .await
            .expect("record proof");

        let expected = {
            let pretty =
                serde_json::to_string_pretty(&json!({ "side": "YES", "amountUsdc": "1.00" }))
                    .unwrap();
            let mut h = Sha256::new();
            h.update(pretty.as_bytes());
            (format!("0x{}", hex::encode(h.finalize())), pretty.len())
        };

        assert_eq!(result.sha256_hash, expected.0);
        assert_eq!(result.sha256_hash.len(), 66);
        assert_eq!(result.bytes_length, expected.1);
        assert_eq!(result.entry_id, "0");
        assert_eq!(result.walrus_blob_id, "blob_walrus_mock_12345");
        assert_eq!(result.collection, COLLECTION_TRADE_PROOFS);
        assert!(result.anchor.is_none());
    }

    #[tokio::test]
    async fn anchors_when_asked_and_validates_input() {
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let svc = service(Arc::new(CountingAnchorer(counter.clone())));

        let ok = svc
            .record_proof(RecordProofInput {
                market_id: 7,
                slug: "res-7".into(),
                proof_type: 1,
                payload: json!({ "outcome": true }),
                anchor_onchain: true,
            })
            .await
            .expect("anchored proof");
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(ok.anchor.as_ref().unwrap().chain_id, 5_042_002);

        let bad = svc
            .record_proof(RecordProofInput {
                market_id: 7,
                slug: "res-7".into(),
                proof_type: 9,
                payload: json!({}),
                anchor_onchain: false,
            })
            .await;
        assert!(bad.is_err());

        let traversal = svc
            .record_proof(RecordProofInput {
                market_id: 7,
                slug: "../../etc/passwd".into(),
                proof_type: 1,
                payload: json!({}),
                anchor_onchain: false,
            })
            .await;
        assert!(traversal.is_err());
    }

    #[tokio::test]
    async fn handles_concurrent_calls_in_order() {
        let svc = Arc::new(service(Arc::new(NoopAnchorer)));
        let mut handles = Vec::new();
        for i in 0..8u64 {
            let svc = svc.clone();
            handles.push(tokio::spawn(async move {
                svc.record_proof(RecordProofInput {
                    market_id: i,
                    slug: format!("bet-{i}"),
                    proof_type: 1,
                    payload: json!({ "i": i }),
                    anchor_onchain: false,
                })
                .await
                .map(|r| r.market_id)
            }));
        }
        for h in handles {
            assert!(h.await.unwrap().is_ok());
        }
        assert_eq!(svc.pending_count(), 0);
    }
}
