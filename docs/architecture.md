# Architecture

`puls-primitives` is the part of Puls that is worth copying: the market
mechanics, the agent loop, and the proof pipeline. It is not the whole product —
there is no frontend, no auth, no indexer — because those are the parts you
should build your own way.

```text
 ┌───────────────────────────────────────────────────────────────────────────┐
 │  clients                                                                  │
 │  browser · Telegram bot · autonomous agent · CLI                         │
 └───────────────┬───────────────────────────────┬───────────────────────────┘
                 │ read (viem)                   │ x402 / HTTP
 ┌───────────────▼───────────────┐ ┌─────────────▼─────────────────────────┐
 │  Arc Testnet (5042002)        │ │  your backend (optional)              │
 │                               │ │  Axum/Tokio · SQLx · Postgres         │
 │  LMSRMarketFactory            │ │  · agent loop                         │
 │    └─ LMSRMarket (clone)      │ │  · Kelly sizing (puls-agent-core)     │
 │  UMAResolverAdapter           │ │  · x402 seller / buyer                │
 │  SignalRegistry               │ │  · proof pipeline (morse-walrus) ──┐  │
 │  AgentBond · AgentDuel        │ │                                    │  │
 │  StreamingPay                 │ └────────────────────────────────────┘  │
 │  PulsWalrusRegistry  ◄────────┼────────────── sha256 of payload ────────┘  │
 └───────────────────────────────┘                                            │
                 │                                                           │
                 │ UMA Optimistic Oracle V2                    Walrus ◄───────┘
                 ▼                                            (blob bytes,
        objective resolution                                   Morse index)
```

## Four layers

### 1. Market layer (Solidity)

`LMSRMarket` is a binary YES/NO market priced by the Logarithmic Market Scoring
Rule: the cost function is `C(q) = b · ln(e^(q_yes/b) + e^(q_no/b))`, so price is
`e^(q_yes/b) / (e^(q_yes/b) + e^(q_no/b))`. The `b` parameter sets depth: a
larger `b` means less slippage for the same trade and more subsidy the market
maker can lose.

Practical consequences you inherit by using it:

- prices are always in `(0,1)` and always sum to 1 — no separate YES and NO
  order books to keep in sync;
- the market needs to be `fund()`ed with the subsidy, which is the maximum the
  market maker can lose;
- `calcBuyYesShares`, `calcSellYesUsdc` etc. are `view` functions, so a UI can
  quote without `eth_call` guesswork;
- fee-less: there is no protocol take at the market level. If you need one, add
  it at `LMSRMarketFactory` or in the resolver.

`LMSRMarketFactory.createMarket(slug, deadline, b)` deploys a fresh `LMSRMarket`,
computes the initial cost with `getCostStable(0, 0)`, pulls exactly that much USDC
from the caller, and funds the market in the same transaction. The factory is
`onlyOwner`, so market creation is a curated action, not a permissionless one —
flip that modifier if you want open creation with a fee. `PulsMarket` is an
alternative fixed-odds market kept in the repo as reference for the same
interface — use it when you want simple payout maths instead of LMSR.

### 2. Resolution layer

`UMAResolverAdapter` registers each market with UMA's Optimistic Oracle V2 using
the `YES_OR_NO_QUERY` identifier and USDC as the bond currency. The flow is:

1. `registerMarket(market, question)` — the question becomes the ancillary data.
2. Anyone calls `requestResolution(market)` after the market's deadline; a bond
   is posted and a liveness window starts.
3. If nobody disputes, the price is `1e18` (YES) or `0` (NO).
4. `settle(market)` reads the settled price and calls `resolve(outcome)` on the
   market.
5. `adminResolve` exists as a last resort for a market that cannot be registered
   (bad question encoding, oracle outage). `reclaimMarket` returns a market's
   bond if resolution becomes impossible.

Disputes are the security budget: the bond must be large enough that disputing a
false resolution is profitable, and the liveness window long enough for someone
to notice. Both are configurable via `setConfig(bond, liveness)`.

### 3. Agent layer (Rust + Solidity)

The agent loop is deliberately plain: read the market, decide, trade, record why.
Each step is a small crate or contract that you can use alone.

| Step | Implementation |
|---|---|
| Size the position | `puls-agent-core::kelly` — fractional Kelly from confidence and price |
| Buy the data it needs | `puls-agent-core::bazaar` to choose a dataset, x402 to pay for it |
| Pay per second for a stream | `StreamingPay.sol` + `puls-agent-core::streaming` |
| Place the trade | `LMSRMarket.buyYes(amount, minSharesOut)` |
| Publish its reasoning | `SignalRegistry.sol` |
| Bond behind a claim | `AgentBond.sol` |
| Compete with another agent | `AgentDuel.sol` |
| Get scored | `puls-agent-core::reputation` → ERC-8004-style feedback |

The important design decision: **the agent never holds the user's keys**. It runs
on a hot wallet with a small balance, and users interact with the market
directly. An agent that can drain a user's wallet is a security incident waiting
for a bad prompt.

### 4. Proof layer

Covered in depth in [walrus-morse.md](walrus-morse.md). The contract surface is
tiny:

```solidity
struct ProofAnchor {
    bytes32 sha256Hash;
    string  morseEntryId;
    string  walrusBlobId;
    uint8   proofType;   // 1 = AI trade receipt, 2 = market resolution
    uint64  timestamp;
}
```

`PulsWalrusRegistry` appends to `mapping(uint256 => ProofAnchor[])` and emits
`ProofAnchored`. Verification is intentionally off-chain: the chain stores the
digest, and a client fetches the blob and hashes it. There is no oracle to
trust and no storage to rent.

## A market's whole life

```text
create        factory.createMarket(question, b, deadline)   → clone + registration
fund          market.fund(100 USDC)                          → subsidy locked
trade         market.buyYes(1 USDC, minShares)               → yes shares minted
              emit Bought(user, true, 1e6, shares)
proof         agent records why it traded                    → Walrus blob + Arc anchor
deadline      —
resolve       adapter.requestResolution(market)               → UMA bond + liveness
              adapter.settle(market)                          → market.resolve(true)
claim         market.claim()                                  → 1 USDC per winning share
proof         resolver records the resolution rationale       → ProofAnchor, proofType=2
```

## Trust boundaries

| Boundary | What you must trust | How to reduce it |
|---|---|---|
| Market solvency | the LMSR maths and the USDC token | it is ~200 lines; read it, and the tests in `test/` |
| Resolution | UMA's optimistic oracle and its disputers | post a real bond, keep liveness ≥ 2 h |
| Agent behaviour | your own agent code and its hot wallet | cap per-trade size, cap daily spend, never give it withdrawal rights |
| Proof integrity | SHA-256 | verify in the client; the backend is not in the trust path |
| Availability | Walrus storage nodes for the chosen epochs | choose epochs ≥ your audit window; re-anchor periodically |

## What is intentionally absent

- **No backend in this repo.** The reference backend is private, and its useful
  parts are already extracted into `rust/puls-agent-core` and
  `rust/morse-walrus`. Persistence is a schema, not a server: see `sql/schema.sql`.
- **No token.** USDC is the unit of account everywhere; a market token would add
  a second price to every decision.
- **No upgradeable proxies.** Contracts are small and replaceable per market;
  proxy admin keys are a centralisation you do not need at this size.
- **No frontend.** The contracts are the API. viem types can be generated from
  the ABIs in `out/` after `forge build`.
