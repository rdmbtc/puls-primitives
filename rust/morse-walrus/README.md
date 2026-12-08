# morse-walrus

Verifiable off-chain content for Arc: write a JSON payload to
[Walrus](https://walrus.space) through the [Morse](https://docs.morsecms.xyz)
CMS CLI, hash the exact bytes with SHA-256, and anchor the digest on-chain.

```text
 JSON payload ──► SHA-256 ──► Walrus blob (Morse) ──► anchorProof() on Arc
```

```rust
use std::sync::Arc;
use morse_walrus::{CliMorseRunner, MorseProofConfig, MorseProofService, NoopAnchorer, RecordProofInput};

let proofs = MorseProofService::new(
    MorseProofConfig::new("puls-market"),
    Arc::new(CliMorseRunner::default()),
    Arc::new(NoopAnchorer),        // or ArcRegistryAnchor with features = ["arc"]
);

let result = proofs.record_proof(RecordProofInput {
    market_id: 42,
    slug: "btc-150k-2026".into(),
    proof_type: morse_walrus::PROOF_TYPE_AI_TRADE_RECEIPT,
    payload: serde_json::json!({ "side": "YES", "amountUsdc": "1.000000" }),
    anchor_onchain: true,
}).await?;

println!("{} {}", result.walrus_blob_id, result.sha256_hash);
```

## Features

| Feature | Default | Adds |
|---|---|---|
| `walrus-read` | on | `WalrusClient` — download a blob and re-hash it to verify |
| `arc` | off | `ArcRegistryAnchor` — sign `anchorProof` with a local relayer key (alloy) |

## Why a queue

Walrus writes from one Sui account contend for the same owned object. The service
runs a single FIFO worker: one CLI call at a time, bounded queue, up to three
retries with exponential backoff, and the temporary plaintext payload deleted on
every exit path.

```bash
cargo test -p morse-walrus
cargo build -p morse-walrus --features arc
```

Full setup (Sui key, WAL, publication, collections, verification in a browser) is
in [`docs/walrus-morse.md`](../../docs/walrus-morse.md).

Licensed MIT.
