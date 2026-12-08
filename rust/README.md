# Rust workspace

Two crates, both extracted from the backend that runs Puls in production. They
are independent: use one, both, or neither.

```text
rust/
├── puls-agent-core/   pure math and decision helpers, no I/O
│   ├── kelly.rs       how much USDC to bet
│   ├── payments.rs    take-rate split of a payment
│   ├── streaming.rs   open/continue/stop a pay-per-second stream
│   ├── bazaar.rs      which paid dataset to buy before trading
│   ├── reputation.rs  ERC-8004-style scores
│   └── chat.rs        resolve an agent message to a market or signal
└── morse-walrus/      the proof pipeline (network + CLI + chain)
    ├── morse.rs       drive the Morse CLI, parse its output
    ├── service.rs     FIFO queue, hashing, retries
    ├── anchor.rs      ProofAnchorer trait + Arc registry client
    └── walrus.rs      read a blob back and re-hash it
```

## Build and test

```bash
cd rust
cargo test                    # everything, no network, no chain
cargo clippy --all-targets    # lints
cargo doc --open              # local API docs
```

`cargo test` needs nothing but Rust: the CLI is mocked, the chain is mocked, and
the Walrus HTTP client is never called by a test. That is deliberate — a test
suite that needs a faucet is a test suite nobody runs.

Optional features:

```bash
cargo build -p morse-walrus --features arc           # adds alloy + ArcRegistryAnchor
cargo build -p morse-walrus --no-default-features    # drops reqwest, write-only
```

## Using them from a bigger app

Both crates are `path`-friendly:

```toml
[dependencies]
puls-agent-core = { path = "rust/puls-agent-core" }
morse-walrus    = { path = "rust/morse-walrus", features = ["arc"] }
```

If you are building an HTTP service, the pattern that works well is:

- `puls-agent-core` behind a thin handler layer — it is pure, so it is trivially
  testable and safe to call from anywhere, including Wasm;
- `MorseProofService` created **once** at startup and cloned into handlers (it is
  internally an `Arc`-ish handle with a background worker);
- `ArcRegistryAnchor` created once per relayer wallet — it serialises its sends
  internally, so you do not need a mutex around it.

```rust
use std::sync::Arc;
use morse_walrus::{ArcRegistryAnchor, CliMorseRunner, MorseProofConfig, MorseProofService};

let anchorer = ArcRegistryAnchor::from_key(&registry, &key, &rpc_url)?;
let proofs = Arc::new(MorseProofService::new(
    MorseProofConfig::new("puls-market"),
    Arc::new(CliMorseRunner::default()),
    Arc::new(anchorer),
));

// …later, in a handler:
let result = proofs.record_proof(input).await?;
```

## MSRV

Both crates target Rust 1.75 (edition 2021). They avoid nightly-only features and
`unsafe` (`#![forbid(unsafe_code)]`), so they build on the stable toolchain your
CI already has.

## What these crates are not

- Not a trading engine: no order book, no strategy, no LLM calls.
- Not a database: `sql/schema.sql` is the schema, bring your own driver.
- Not a server: no routes, no auth, no metrics.

The boundary is "pure decisions and the proof pipeline". Everything else is
product, and your product should look like your product.
