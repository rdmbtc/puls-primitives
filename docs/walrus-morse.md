# Walrus + Morse: verifiable proofs on-chain

A prediction market that cannot explain itself is not auditable. When an agent
buys YES because a paid dataset said so, or when a market resolves NO because a
human read three news articles, the reason is the interesting part — and it is
the part a blockchain is worst at storing.

This guide shows the pattern Puls uses in production: put the reasoning on
Walrus, put a 32-byte commitment to it on Arc, and let anyone re-derive the
commitment to check it.

```text
   agent decision                     Walrus                       Arc
  ─────────────────                 ──────────                  ─────────
  { side: "YES",                    content-addressed            struct ProofAnchor {
    amountUsdc: "1.00",      ──►      blob, 3 epochs,     ──►        sha256Hash,
    reasons: [...] }                 paid in WAL                   morseEntryId,
        │                                  │                       walrusBlobId,
        └──── SHA-256 ─────────────────────┘                       timestamp }
                    │                                                  │
                    └────────────── identical digest ──────────────────┘
```

Three properties fall out of this:

- **Integrity** — a different payload has a different digest, so the anchored
  hash cannot be reused for another explanation.
- **Availability** — Walrus stores the bytes on a decentralised set of storage
  nodes for a fixed number of epochs, not on the operator's disk.
- **Cost** — the chain stores 32 bytes per proof instead of kilobytes.

## What runs where

| Piece | Role |
|---|---|
| `PulsWalrusRegistry.sol` | Stores `(marketId, sha256, morseEntryId, walrusBlobId, proofType)` and verifies a digest for a market |
| `scripts/deployWalrusRegistry.mjs` | Deploys the registry and registers the relayer |
| `rust/morse-walrus` | Hashes the payload, drives the Morse CLI, anchors on Arc, and verifies blobs |
| Morse CLI | Turns a JSON file into a Walrus blob and a Sui entry (the index) |

Morse is a headless CMS on Sui: it gives you a named publication with
collections and entries, and every entry's content is a Walrus blob. You get a
readable index (`puls-market / trade-proofs / #42`) for free, which makes support
and debugging far easier than a bare list of blob IDs.

## 1. Install and configure Morse

```bash
npm i -g @arcadiasystems/morse-cli
morse config add testnet --network testnet

# Either interactively:
morse account import
# …or for CI, from an environment variable:
export MORSE_PRIVATE_KEY=suiprivkey1…      # never commit this
```

The account needs two balances on **testnet**:

- **SUI** for gas — <https://faucet.sui.io>
- **WAL** for storage — stake or acquire at <https://stake-wal.wal.app>

Create the publication and the two collections once:

```bash
morse publication create --name "Puls Market" --slug puls-market
morse collection create trade-proofs
morse collection create resolutions
```

Verify it worked before you write code — this is where most setups fail:

```bash
echo '{"ping":true}' > /tmp/ping.json
morse --json entry add ping-1 --file /tmp/ping.json -P puls-market -C trade-proofs
```

A healthy run prints one JSON object with `entryId`, `digest` (Sui) and `blobId`
(Walrus). If instead you see `InsufficientGas`, `NoValidWalrusGases`, or an
object-lock error, see [Troubleshooting](#troubleshooting).

## 2. Record a proof from Rust

The `morse-walrus` crate does the whole pipeline. The important detail is that it
hashes the **exact bytes it uploads** — pretty-printed JSON, UTF-8, no trailing
newline — because a verifier that re-serialises the JSON will get a different
digest.

```toml
# Cargo.toml
[dependencies]
morse-walrus = { path = "rust/morse-walrus" }
tokio = { version = "1", features = ["full"] }
```

```rust,ignore
use std::sync::Arc;
use morse_walrus::{
    CliMorseRunner, MorseProofConfig, MorseProofService, NoopAnchorer,
    RecordProofInput, PROOF_TYPE_AI_TRADE_RECEIPT,
};

#[tokio::main]
async fn main() -> Result<(), String> {
    let proofs = MorseProofService::new(
        MorseProofConfig::new("puls-market"),   // Morse publication slug
        Arc::new(CliMorseRunner::default()),    // the real CLI
        Arc::new(NoopAnchorer),                 // Walrus only, no chain anchor
    );

    let result = proofs
        .record_proof(RecordProofInput {
            market_id: 42,
            slug: "btc-150k-2026-agent-7",
            proof_type: PROOF_TYPE_AI_TRADE_RECEIPT,
            payload: serde_json::json!({
                "agent": "agent-7",
                "marketId": 42,
                "side": "YES",
                "amountUsdc": "1.000000",
                "confidence": 0.74,
                "marketPrice": 0.52,
                "reasons": ["ETF inflows accelerated", "funding flipped positive"],
            }),
            anchor_onchain: false,
        })
        .await?;

    println!("blob {} sha256 {}", result.walrus_blob_id, result.sha256_hash);
    Ok(())
}
```

`RecordProofResult` returns the digest, the byte length, the Morse entry id, the
Sui digest, the Walrus blob id, the aggregator URL, and — when anchoring ran —
the anchor receipt. It is `Serialize`, so an HTTP handler can return it as-is.

### Why there is a queue inside

Walrus writes are Sui transactions that consume an owned object. Two concurrent
`morse entry add` calls from the same account conflict, and one fails with an
object-lock error that is indistinguishable from a real failure. So the crate
runs a single FIFO worker:

- one CLI invocation at a time, ever;
- callers await their turn through a oneshot channel;
- the channel is bounded at 64, so overload applies back-pressure instead of
  spawning 200 node processes;
- each job retries up to 3 times with exponential backoff (2 s, 4 s, 8 s);
- the temporary plaintext JSON file is deleted by a guard on every path,
  including panics and timeouts.

If you would rather not use the queue, `CliMorseRunner` and `parse_morse_stdout`
are public and independent.

## 3. Anchor the digest on Arc

Deploy the registry once:

```bash
forge build
node scripts/deployWalrusRegistry.mjs
# writes deployments/deployed-walrus-registry.json
```

Then give the service an anchorer instead of `NoopAnchorer`:

```rust,ignore
use morse_walrus::ArcRegistryAnchor;

let anchorer = ArcRegistryAnchor::from_key(
    "0x50cbe4a7803797fec7e6a3542f38de2ed5bb81f6", // PulsWalrusRegistry
    &std::env::var("PRIVATE_KEY").unwrap(),       // relayer hot wallet
    "https://rpc.testnet.arc.network",
)?;

let proofs = MorseProofService::new(
    MorseProofConfig::new("puls-market"),
    Arc::new(CliMorseRunner::default()),
    Arc::new(anchorer),
);
```

`anchor_onchain: true` then calls:

```solidity
anchorProof(uint256 marketId, bytes32 sha256Hash, string morseEntryId, string walrusBlobId, uint8 proofType)
```

`proofType` is `1` for an agent trade receipt and `2` for a market resolution
(`PROOF_TYPE_AI_TRADE_RECEIPT` / `PROOF_TYPE_MARKET_RESOLUTION`). Only relayers
may anchor, so users trading from a Circle MPC wallet never need a second wallet,
SUI, or WAL — the operator pays, and the contract records who did.

Anchor failures are deliberately **not** treated as proof failures: the blob is
already durable on Walrus, so the pipeline returns the result with
`anchor: None` and logs the reason. `AlreadyAnchored` (`0xa0094ce3`) is treated
as success — it means a retry is idempotent.

## 4. Verify

The point of the design is that verification needs no trust in you. All three
ways below compute the same digest.

**In the browser** — no backend, no CORS problem if you fetch from an aggregator
that allows it:

```js
const res = await fetch(`https://aggregator.walrus-testnet.walrus.space/v1/blobs/${blobId}`);
const bytes = new Uint8Array(await res.arrayBuffer());
const digest = await crypto.subtle.digest("SHA-256", bytes);
const computed = "0x" + [...new Uint8Array(digest)].map(b => b.toString(16).padStart(2, "0")).join("");
console.log(computed === anchoredSha256); // true
```

**From the shell:**

```bash
curl -s "https://aggregator.walrus-testnet.walrus.space/v1/blobs/$BLOB_ID" \
  | sha256sum
# compare with: cast call $REGISTRY "getMarketProofs(uint256)" 42 --rpc-url $ARC_RPC
```

**From Rust**, which also parses the payload only after it matches:

```rust,ignore
use morse_walrus::WalrusClient;

let client = WalrusClient::testnet();
let (report, payload) = client.fetch_verified(&blob_id, &anchored_sha256).await?;
assert!(report.matches);
println!("{}", payload["reasons"]);
```

`fetch_verified` refuses to return a payload whose digest does not match, which
is the behaviour you want in a UI: either show a verified receipt, or show
nothing.

## Payload conventions

There is no schema on-chain — the contract only sees a hash — so agree on a
schema between your writer and your verifier. Puls uses:

```json
{
  "agent": "agent-7",
  "marketId": 42,
  "side": "YES",
  "amountUsdc": "1.000000",
  "confidence": 0.74,
  "marketPrice": 0.52,
  "reasons": ["ETF inflows accelerated", "funding flipped positive"],
  "createdAt": "2026-12-08T00:00:00Z"
}
```

Two rules that prevent most verification bugs:

1. **Hash what you store.** Serialise once, hash those bytes, upload those bytes.
   `record_proof` does this; if you write your own, do not re-serialise after
   hashing.
2. **Amounts as strings.** `"1.000000"` (6 decimals, USDC) survives a round trip
   through any language; `0.1 + 0.2` does not.

## Cost

Indicative testnet numbers, useful for budgeting:

| Item | Cost |
|---|---|
| Arc anchor transaction | ~0.0001 USDC of gas |
| Walrus storage, small JSON (65–900 B), 3 epochs | a few hundredths of WAL |
| Morse entry registration | negligible SUI |

Anchoring one proof per trade is affordable; anchoring one per quote is not.
Batch per decision, not per price tick.

## Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| `Failed to spawn morse CLI` | CLI not on `PATH` | `npm i -g @arcadiasystems/morse-cli`, or set `MORSE_BIN` to the executable |
| `InsufficientGas` | Sui account has no SUI | <https://faucet.sui.io> |
| `NoValidWalrusGases` / WAL errors | no WAL to pay for storage | <https://stake-wal.wal.app> |
| Object-lock / "already mutably borrowed" | two writes at once | use `MorseProofService`, never call the CLI concurrently |
| `Failed to parse Morse CLI output` | new CLI version changed its text | pass `--json` (the crate already does) and, if needed, extend `parse_morse_stdout` |
| Digest mismatch on verify | payload re-serialised, or a newline added | hash and upload the same byte buffer |
| Testnet blobs disappeared | Walrus/Sui testnet reset | re-upload; expiry is epochs, not forever |
| Anchor skipped, blob fine | relayer out of gas, or not a relayer | fund the relayer, or `setRelayer` from the registry owner |

## Design notes

- **Why SHA-256 and not keccak?** The verifier is usually a browser or a data
  pipeline with `sha256` built in, and Walrus blob IDs already rely on a
  SHA-256-family hash. `cast` and viem can compute both; pick one and never
  mix them within a release.
- **Why one registry instead of one per market?** Proofs are cross-market
  evidence: a resolution proof often cites trade receipts from several markets.
  A single registry with a `marketId` field keeps that query cheap
  (`getMarketProofs`, `getMarketProofCount`, `totalProofs`).
- **Why not store the JSON in the event log?** Calldata is priced per byte
  forever; a 900-byte rationale costs more than the storage it would replace and
  bloats every node's history.
