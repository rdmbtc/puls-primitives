# puls-agent-core

Pure agent-economy math for a prediction market on [Arc](https://arc.network):
position sizing, payment splits, streaming decisions, dataset routing,
reputation and message resolution.

No I/O, no clock, no network — every function takes a JSON value and returns a
JSON value, so the same code runs in an HTTP handler, a worker, a CLI or a Wasm
client.

```rust
use serde_json::json;

let plan = puls_agent_core::kelly::compute_kelly_size(json!({
    "confidence": 0.74,
    "marketPrice": 0.52,
    "side": "YES",
    "bankrollUsdc": 25.0,
}))?;

// plan["shouldTrade"], plan["amountUsdc"], plan["reason"], …
```

| Module | Decision |
|---|---|
| `kelly` | how much USDC to stake, fractional Kelly, capped |
| `payments` | gross → creator / platform / net split |
| `streaming` | open, keep, or stop a pay-per-second stream |
| `bazaar` | which paid dataset is worth buying before a trade |
| `reputation` | absolute ERC-8004 score for a duel or signal outcome |
| `chat` | which market or signal an agent message refers to |

```bash
cargo test -p puls-agent-core
```

Numbers round exactly like the JavaScript originals these replace, so a Rust
backend and a JS frontend always agree on the amount that gets signed.

See [`docs/agent-economy.md`](../../docs/agent-economy.md) for the reasoning
behind each module.

Licensed MIT.
