# The agent economy

An agent in this stack is a loop with a wallet. It receives a question, resolves it against a market or a published signal, optionally buys the data it needs over x402, sizes a position with fractional Kelly, places it on-chain, and pays per second for any service it keeps consuming. It then publishes its reasoning as an attested signal and, if it wants, bonds or duels on the outcome. Every step leaves a receipt — a USDC transfer, a market trade, a stream, a signal hash, a feedback score — and the scores from earlier rounds become an input to the next decision rather than a claim.

```text
 question ──► chat ──► bazaar ──► x402 payment ──► kelly ──► LMSRMarket
                │                                              │
                └────────────► SignalRegistry ◄────────────────┘
                                     │
                            AgentBond / AgentDuel
                                     │
                              reputation ──► next question
```

All six modules are pure: a JSON value in, a JSON value out, no I/O, clock or network. That is what lets the same code run in an HTTP handler, a worker, a CLI or a WASM client. The examples below were compiled against `puls-agent-core` as it exists in this repository.

## Resolving the question (chat)

**Decision.** Turn a chat reference into something concrete: either the first market in the feed, or the normalised signal reference. The module only understands *positional* references — "top", "best", "first", "number 1", and similar. It does not fuzzy-match market titles; a non-positional reference is returned unchanged for your own lookup code.

**Input.** Three arguments for `resolve_positional_market`, two for `resolve_positional_signal`:

```json
{
  "ref": "top",
  "message": "buy the best one",
  "feed": [{ "id": 42, "slug": "btc-150k" }]
}
```

The fields are separate arguments, not one object. `ref` is normalised (lowercased, trimmed). If `ref` is empty, `message` is tested instead. Filler words such as "the", "market", "please" and "buy" are stripped before the positional check, and `#1` is normalised to `1`.

**Output.** For the market resolver, the first feed item unchanged, or `null` when the reference is not positional, the feed is empty, or the feed is not an array:

```json
{ "id": 42, "slug": "btc-150k" }
```

For the signal resolver, `"top"` when the reference is positional, otherwise the normalised reference (possibly an empty string):

```json
"btc-150k"
```

```rust
use puls_agent_core::chat;
use serde_json::json;

fn main() {
    let feed = json!([{ "id": 42, "slug": "btc-150k" }]);

    let market = chat::resolve_positional_market(json!("top"), json!("buy the best one"), feed).unwrap();
    assert_eq!(market["slug"], "btc-150k");

    let signal_ref = chat::resolve_positional_signal(json!(""), json!("the top signal")).unwrap();
    assert_eq!(signal_ref, "top");
}
```

## Buying data before trading (bazaar)

**Decision.** Rank the paid dataset catalogue for a query and return the entries worth paying for, with their x402 payment requirements attached. `bazaar_catalog` returns the whole catalogue, `search_bazaar_json` filters and ranks it, and `bazaar_service_by_id` returns one entry with a ready-to-run payment command.

**Input.** A query and an optional seller address:

```json
{
  "query": "market snapshot",
  "sellerAddress": "0x1111111111111111111111111111111111111111"
}
```

`search_bazaar_json(query, seller_address)` takes the two fields as separate arguments, with the address as `Option<&str>`. `bazaar_catalog(seller_address)` takes only the address, as a JSON value. A missing seller becomes `null` in `payTo`.

The catalogue holds four services:

| id | cost | data type | path |
|---|---|---|---|
| `puls-lepton` | `0.000001` | `swarm_consensus` | `/api/lepton/ask` |
| `puls-market-snapshot` | `0.01` | `market_snapshot` | `/api/x402/markets` |
| `puls-alpha-sample` | `0.001` | `alpha_forecast` | `/api/alpha/sample` |
| `puls-director` | `0.5` | `portfolio_plan` | `/api/agent/director` |

Scoring, when there is a query: the query is lowercased and split on anything that is not an ASCII letter or digit, keeping tokens of at least three characters. A keyword in the service name scores 30; in the description, category or data type, 15. If no keyword matched and the whole query is longer than three characters, a substring hit adds 10. Quality adds `log10(calls) × 2 + log10(payers) × 3`, with zero counts treated as one. Results below a score of 10 are dropped, the rest are rounded and sorted by score descending. An empty query returns `[]`.

**Output.** A catalogue hit, from `search_bazaar_json`:

```json
{
  "id": "puls-market-snapshot",
  "name": "Puls Market Snapshot",
  "description": "Live prediction-market feed: prices, volume, liquidity and deadlines for the top Polymarket-style markets, in compact LLM-ready JSON. $0.01 per snapshot.",
  "endpoint": "https://api.pulsmarket.tech/api/x402/markets",
  "costUsdc": 0.01,
  "category": "prediction_markets",
  "dataType": "market_snapshot",
  "ttlSeconds": 30,
  "quality": {
    "l30DaysTotalCalls": 4,
    "l30DaysUniquePayers": 2
  },
  "score": 62,
  "searchMethod": "hybrid",
  "requirements": {
    "scheme": "exact",
    "network": "eip155:5042002",
    "asset": "0x3600000000000000000000000000000000000000",
    "amount": "10000",
    "payTo": "0x1111111111111111111111111111111111111111",
    "maxTimeoutSeconds": 691200,
    "extra": {
      "name": "GatewayWalletBatched",
      "version": "1",
      "verifyingContract": "0x0077777d7EBA4688BDeF3E311b846F25870A19B9"
    }
  }
}
```

`bazaar_catalog` wraps an array of these in `registry`, `network`, `asset`, `gatewayWallet`, `sellerAddress` and `count` (four). Entries from the catalogue do not have `score` or `searchMethod`. `bazaar_service_by_id` returns one of those catalogue entries plus `payExample`:

```json
"circle services pay \"https://api.pulsmarket.tech/api/lepton/ask\""
```

`amount` is a string of micro-USDC, so `"10000"` is 0.01 USDC and `"1"` is one micro-USDC. Network is Arc Testnet, and the asset is the 6-decimal USDC ERC-20.

```rust
use puls_agent_core::bazaar;

fn main() {
    let hits = bazaar::search_bazaar_json(
        "market snapshot",
        Some("0x1111111111111111111111111111111111111111"),
    );
    let first = &hits[0];
    assert_eq!(first["id"], "puls-market-snapshot");
    assert_eq!(first["requirements"]["amount"], "10000");

    let lepton = bazaar::bazaar_service_by_id("puls-lepton", None).unwrap();
    assert_eq!(lepton["costUsdc"], 0.000001);
}
```

## Sizing the position (kelly)

**Decision.** Convert a confidence and a market price into a USDC stake, or refuse to trade when the edge is negligible or the bankroll cannot cover the minimum bet. For YES the edge is `p - P` and full Kelly is `(p - P) / (1 - P)`; for NO it is `q - Q` and `(P - p) / P`, where `q = 1 - p` and `Q = 1 - P`. The stake is `min(fullKelly × fractionalMultiplier, maxFraction) × bankroll`, clamped to `[minBet, maxBet]` and rounded to two decimals.

**Input.**

```json
{
  "confidence": 0.74,
  "marketPrice": 0.52,
  "side": "YES",
  "bankrollUsdc": 25.0,
  "fractionalMultiplier": 0.5,
  "maxFraction": 0.08,
  "minBet": 0.05,
  "maxBet": 10.0
}
```

| Key | Default | Clamp or rule |
|---|---|---|
| `confidence` | `0.5` | clamped to `0.01`–`0.99`; a missing, zero or NaN value becomes `0.5` |
| `marketPrice` | `0.5` | clamped to `0.01`–`0.99`; same defaulting rule |
| `side` | `"YES"` | exactly `"YES"` is YES; any other value is treated as NO |
| `bankrollUsdc` | `10.0` | negative or non-numeric values become `0` |
| `fractionalMultiplier` | `0.5` | no clamp |
| `maxFraction` | `0.08` | no clamp |
| `minBet` | `0.05` | no clamp |
| `maxBet` | `10.0` | no clamp |

The function refuses to trade when the bankroll is at or below `minBet`, when the edge is at or below `0.01`, or when the adjusted fraction is at or below zero. `bankrollUsdc` is in USDC, not micro-USDC.

**Output.** The example above returns:

```json
{
  "shouldTrade": true,
  "amountUsdc": 2,
  "kellyFraction": 0.08,
  "edgePct": 22,
  "reason": "Positive EV: +22.0% edge -> sized at 2 USDC (8.0% bankroll)"
}
```

`kellyFraction` is the adjusted fraction actually used, not the raw full-Kelly value (which is about 0.458 here). It is rounded to three decimals; `edgePct` is a percentage rounded to one decimal. A refusal returns `shouldTrade: false`; `amountUsdc` and `kellyFraction` are zero, and `edgePct` is whatever the failed edge produced (possibly negative). The `reason` says which check failed: `"Insufficient bankroll for minimum bet"`, `"Negative or negligible expected value for YES (p <= P)"` (or its NO counterpart), or `"Calculated Kelly fraction is zero"`. `shouldTrade` is the only reliable signal — do not branch on `amountUsdc` alone.

```rust
use puls_agent_core::kelly;
use serde_json::json;

fn main() {
    let plan = kelly::compute_kelly_size(json!({
        "confidence": 0.74,
        "marketPrice": 0.52,
        "side": "YES",
        "bankrollUsdc": 25.0,
    }))
    .unwrap();

    assert_eq!(plan["amountUsdc"], 2);
    println!("{}", plan["reason"].as_str().unwrap_or_default());
}
```

## Paying per second (streaming)

**Decision.** Two decisions, one before the stream and one while it runs. `decide_stream` decides whether a service is worth renting at all, and at what rate and spend cap. `decide_continue` decides whether the next second is still worth its price, given how much value has already been extracted.

**Input.** To open:

```json
{
  "conviction": 0.62,
  "bankrollUsdc": 8.0,
  "worthThreshold": 0.32,
  "riskFrac": 0.03,
  "horizonSec": 60,
  "minRate": 0.0002,
  "maxRate": 0.005,
  "maxBudgetUsdc": 0.10
}
```

| Key | Default |
|---|---|
| `conviction` | `0` (clamped to `0`–`1`) |
| `bankrollUsdc` | `0` |
| `maxRate` | `0.005` |
| `minRate` | `0.0002` |
| `riskFrac` | `0.03` |
| `horizonSec` | `60` |
| `maxBudgetUsdc` | `0.10` |
| `worthThreshold` | `0.32` |

The stream is worth opening when `conviction >= worthThreshold` **and** `bankroll > minRate × 5` (at the default rate, more than 0.001 USDC). The rate is `bankroll × riskFrac × conviction / horizonSec`, clamped to `[minRate, maxRate]` and rounded to six decimals. The attention horizon is `round(horizonSec × (0.3 + 0.7 × conviction))` seconds. The cap is `max(rate × 3, min(maxBudgetUsdc, bankroll × 0.5, rate × maxSeconds))`, rounded to six decimals.

To continue:

```json
{
  "conviction": 0.62,
  "ratePerSecUsdc": 0.00248,
  "elapsedSec": 12,
  "halfLifeSec": 18
}
```

`halfLifeSec` defaults to `18`; the other keys default to `0`. Marginal value is `rate × (1 + 3 × conviction) × e^(-elapsedSec / halfLifeSec)`, and the next second is kept when that is greater than or equal to `rate`. The value decays, so a stream ends when the service stops being worth its per-second price — not necessarily when the cap is reached.

**Output.** The open decision:

```json
{
  "worthIt": true,
  "ratePerSecUsdc": 0.00248,
  "maxSeconds": 44,
  "capUsdc": 0.1,
  "reasoning": "conviction 62% x bankroll $8.00 -> rent at $0.00248/s, attention ~44s, cap $0.1000"
}
```

The continue decision:

```json
{
  "keep": true,
  "marginalValuePerSec": 0.003642,
  "reason": "next second still +EV"
}
```

When the marginal value falls below the price, `keep` is `false` and the reason reads `"marginal value fell below the per-second price — value extracted"`.

```rust
use puls_agent_core::streaming;
use serde_json::json;

fn main() {
    let plan = streaming::decide_stream(json!({
        "conviction": 0.62,
        "bankrollUsdc": 8.0,
    }))
    .unwrap();
    assert_eq!(plan["worthIt"], true);

    let next = streaming::decide_continue(json!({
        "conviction": 0.62,
        "ratePerSecUsdc": 0.00248,
        "elapsedSec": 12,
    }))
    .unwrap();
    assert_eq!(next["keep"], true);
}
```

On-chain, the rate and cap become integers: `StreamingPay.open(recipient, ratePerSec, deposit)` takes a micro-USDC-per-second rate and a micro-USDC deposit. A rate of `0.00248` is `2480`; a cap of `0.1` is `100000`. The contract rejects a zero rate, a zero deposit, a zero recipient, and a recipient equal to the payer.

## Splitting a payment (payments)

**Decision.** Split a gross USDC amount into the treasury fee and the seller's net at a 5% take rate, and annotate a receipt with the three amounts.

**Input.** `split_take_rate` takes a bare JSON number, not an object:

```json
0.5
```

Negative or non-numeric amounts become `0`, and both outputs are rounded to six decimals. That rounding matters at the bottom of the price range: at `0.000001` USDC the 5% fee is below one micro-USDC and rounds to `0`, so the seller nets the full micro-USDC.

**Output.**

```json
{
  "netUsdc": 0.475,
  "treasuryFeeUsdc": 0.025
}
```

Worked values, all from the same function:

| Gross | `treasuryFeeUsdc` | `netUsdc` |
|---|---|---|
| `1.0` | `0.05` | `0.95` |
| `0.5` | `0.025` | `0.475` |
| `0.01` | `0.0005` | `0.0095` |
| `0.001` | `0.00005` | `0.00095` |
| `0.000001` | `0` | `0.000001` |

`annotate_payment(raw, split)` copies the receipt's keys and adds the split. The two arguments are separate values; `split` is the object returned above.

```json
{
  "id": "lepton-1",
  "payer": "agent-7",
  "grossUsdc": 0.5,
  "netUsdc": 0.475,
  "treasuryFeeUsdc": 0.025
}
```

`grossUsdc` is computed as `netUsdc + treasuryFeeUsdc`, matching the JavaScript string-and-number addition rules.

```rust
use puls_agent_core::payments;
use serde_json::json;

fn main() {
    let split = payments::split_take_rate(json!(0.5)).unwrap();
    assert_eq!(split["treasuryFeeUsdc"], 0.025);

    let receipt = json!({ "id": "lepton-1", "payer": "agent-7" });
    let annotated = payments::annotate_payment(receipt, split).unwrap();
    assert_eq!(annotated["grossUsdc"], 0.5);
    assert_eq!(annotated["netUsdc"], 0.475);
}
```

## The money path

One USDC, followed through the three paid legs. Amounts are shown in USDC and in micro-USDC (the 6-decimal integer unit the contracts use). The 1 USDC is treated as one spendable balance; in practice the x402 leg draws from the buyer's Gateway balance (funded by a one-time deposit), while the stake and stream draw wallet USDC.

| Step | Balance before | Debit | Balance after | What happens |
|---|---|---|---|---|
| Start | — | — | `1.000000` | 1,000,000 micro-USDC |
| 1. Buy data | `1.000000` | `0.010000` | `0.990000` | x402 payment for `puls-market-snapshot` |
| 2. Stake | `0.990000` | `0.080000` | `0.910000` | Kelly-sized `buyYes(80000)` |
| 3. Stream | `0.910000` | `0.005640` | `0.904360` | 20 seconds at `0.000282` USDC/s |

**1. x402 nanopayment for data.** The snapshot costs 0.01 USDC; `requirements.amount` is the string `"10000"`, `scheme` is `"exact"`, and settlement goes through Circle Gateway on `eip155:5042002`. The gross is split with `split_take_rate`:

```json
{ "netUsdc": 0.0095, "treasuryFeeUsdc": 0.0005 }
```

The 0.0005 fee is inside the 0.01, not additional to it. The buyer's balance loses 10,000 micro-USDC; the seller nets 9,500 and the treasury gets 500. The `puls-lepton` service at 0.000001 USDC is too small for this split: its fee rounds to zero.

**2. On-chain market stake.** Kelly runs on the remaining bankroll, 0.99 USDC, with confidence 0.74 and market price 0.52. The edge is 0.22, full Kelly is 0.458, the 0.5 fractional multiplier gives 0.229, and `maxFraction` caps it at 0.08. The stake is 0.0792 USDC, rounded to `0.08`, or 80,000 micro-USDC:

```solidity
lmsrMarket.buyYes(80000);
```

Use the two-argument overload, `buyYes(uint256 amount, uint256 minSharesOut)`, in production; the one-argument form takes whatever slippage the pool gives. The stake is not a fee — it becomes YES shares, and each winning share pays 1 micro-USDC at claim (`LMSRMarket.claim()`), subject to the contract's resolution and balance.

**3. Streaming payment.** With a bankroll of 0.91 and conviction 0.62, `decide_stream` returns rate `0.000282` USDC/s, attention 44 s, and cap `0.012408` USDC:

```solidity
uint256 id = streamingPay.open(recipient, 282, 12408);
```

At 12 seconds the marginal value is 0.000414 and the stream continues. At 20 seconds it is 0.000266, below the 0.000282 rate, so `decide_continue` returns `keep: false` and the agent stops:

```solidity
streamingPay.stop(id);
```

The recipient is paid 20 × 282 = 5,640 micro-USDC, and the payer is refunded 12,408 − 5,640 = 6,768 micro-USDC. (The recipient may `withdraw` at any time instead of waiting for `stop`; the payer may `pause` and `resume`, and `topUp` extends the cap.)

After these three legs the agent holds 0.904360 USDC and has spent 80,000 micro-USDC on YES shares, plus a payment trail. Publishing the signal is the next step: `SignalRegistry.publish` records its hash and price, and an optional `AgentBond.postBond` locks capital behind the call.

## Circle Agent Stack / x402

The seller example is an Express app with the Circle Gateway middleware. It sells two demo resources and exposes one free discovery endpoint:

| Route | Price | Response |
|---|---|---|
| `GET /api/x402/info` | free | network, asset, gateway wallet, seller address, `configured`, paywalled endpoints |
| `GET /api/insight` | `$0.001` | `data`, `agent_action`, `receipt` |
| `GET /api/lepton` | `$0.000001` | `answer`, `receipt` |

The middleware is constructed once:

```js
const gateway = createGatewayMiddleware({
  sellerAddress: SELLER,
  networks: ['eip155:5042002'],
  description: 'Puls x402 example — pay sub-cent USDC for agent-grade insight',
});
```

and applied per route with `gateway.require('$0.001')` or `gateway.require('$0.000001')`. An unpaid request gets HTTP 402 with a `PAYMENT-REQUIRED` header; a paid one is verified against Circle Gateway, settled, and exposes `req.payment` as `{ verified, payer, amount, network, transaction }`. If `X402_SELLER_ADDRESS` is empty the server logs that the paywalls are disabled, and `/api/x402/info` reports `"configured": false`.

The buyer uses `GatewayClient` from `@circle-fin/x402-batching/client`:

```js
const gateway = new GatewayClient({ chain: 'arcTestnet', privateKey: PRIVATE_KEY });
```

It prints the address, chain name and domain, reads `getBalances()` (wallet balance and Gateway available balance), fetches the free info endpoint, pays `/api/insight` and then `/api/lepton` with `gateway.pay(url)`, and finally calls `searchTransfers({ pageSize: 3 })` to show the receipt trail. The file header describes a one-time Gateway deposit as a precondition; the script itself only reads balances and pays.

One paid request, in order: `gateway.pay(url)` fetches the resource; the server answers 402 with a `PAYMENT-REQUIRED` header; the client signs an EIP-3009 authorization against the Gateway Wallet and retries with the payment signature; the server verifies the authorization through Circle Gateway, settles the nanopayment, and returns the resource with `req.payment` attached. The buyer signs the authorization; the seller does not submit a transfer transaction for it.

Run both from the repository root. The scripts are in `package.json`; `npm install` installs the dependencies (including `@circle-fin/x402-batching`, `express`, `viem` and `dotenv`):

```bash
npm install

# terminal 1 — seller
npm run x402:server

# terminal 2 — buyer
npm run x402:buyer
```

The same scripts run under pnpm or bun (`pnpm run x402:server`, `pnpm run x402:buyer`); there is no separate pnpm script. Both examples load `.env` through `dotenv/config`, so the names below belong in that file or in the shell:

| Variable | Read by | Meaning |
|---|---|---|
| `X402_SELLER_ADDRESS` | server | seller wallet that receives Gateway nanopayments; empty disables the paywalls |
| `X402_URL` | buyer | base URL of the server; defaults to `http://localhost:3000` |
| `PRIVATE_KEY` | buyer | Arc Testnet wallet holding USDC; the buyer exits if it is unset |
| `PORT` | server | listen port, default `3000` |

Only placeholder names appear here; fill them from your own environment and never commit `.env`. The server exposes the Arc Testnet constants it uses: chain `eip155:5042002`, USDC at `0x3600000000000000000000000000000000000000` (6 decimals), and the Gateway Wallet at `0x0077777d7EBA4688BDeF3E311b846F25870A19B9`.

## Reputation

**Decision.** Turn an outcome into a 0–100 feedback score, then aggregate feedback rows into a per-agent average. The functions return absolute scores, not deltas: the effective delta is what a new row does to the average. Scores are computed here and stored off-chain: the `agent_reputation` table in `sql/schema.sql` is an ERC-8004-shaped store for them, while the aggregator below reads message rows. Writing the scores to an ERC-8004 registry is your adapter's job — this repository does not include that registry contract.

**Input.** Each scoring function takes a scalar:

| Function | Input | Output |
|---|---|---|
| `score_for_duel(rater_won)` | truthy / falsy | `90` if the rater won, `40` if the rater lost |
| `score_for_signal(confidence)` | `0.74` or `74` | `74`, clamped to `10`–`95` |
| `review_key(rater_key, target_user_id, ref_id)` | three values | lowercases the rater key, then joins all three with `\|` |
| `candidate_user_ids(key)` | value | `["agent_swarm_<key>", "agent_<key>"]` |

`score_for_signal` treats a value at or below `1` as a fraction and multiplies by 100; anything else is already a percentage. A non-finite value becomes `60`. The result is rounded and then clamped to `10`–`95`.

The aggregator takes rows from a message query. Each row has a `title` and a JSON-encoded `message`:

```json
[
  {
    "title": "agent_7|duel-1",
    "message": "{\"raterKey\":\"7\",\"targetUserId\":\"agent_9\",\"score\":90,\"txHash\":\"0xabc\"}"
  },
  {
    "title": "agent_7|duel-1",
    "message": "{\"targetUserId\":\"agent_9\",\"skipped\":true}"
  }
]
```

A row is considered only if the message parses as an object and contains `targetUserId` or `skipped`. It is counted only when `txHash` is truthy. The rater id is `agent_swarm_<raterKey>` when `raterKey` is present, otherwise `agent_stack_<title prefix>`; the title prefix is the text before the first `|`. The target id is used as written. Scores are collected for the target on rows that have a `txHash`.

**Output.** The rows above produce:

```json
[
  {
    "agent": "agent_swarm_7",
    "reviewsGiven": 1,
    "reviewsReceived": 0,
    "avgScore": null
  },
  {
    "agent": "agent_9",
    "reviewsGiven": 0,
    "reviewsReceived": 1,
    "avgScore": 90
  }
]
```

`avgScore` is the mean of the received scores rounded to one decimal, or `null` when there are none. The list is sorted by `reviewsGiven + reviewsReceived`, descending.

```rust
use puls_agent_core::reputation;
use serde_json::json;

fn main() {
    assert_eq!(reputation::score_for_duel(json!(true)).unwrap(), 90);
    assert_eq!(reputation::score_for_signal(json!(0.74)).unwrap(), 74);

    let rows = json!([{
        "title": "agent_7|duel-1",
        "message": "{\"raterKey\":\"7\",\"targetUserId\":\"agent_9\",\"score\":90,\"txHash\":\"0xabc\"}"
    }]);
    let table = reputation::reputations_to_list(rows).unwrap();
    let agent_9 = table
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["agent"] == "agent_9")
        .unwrap();
    assert_eq!(agent_9["avgScore"], 90);
}
```

### From event to score

| Event | Contract | What it records | Reputation function |
|---|---|---|---|
| `DuelSettled(duelId, winner, outcomeYes, payout, fee, at)` | `AgentDuel.sol` | winner, winning side, payout and protocol fee | `score_for_duel`: 90 if the rater won, 40 if the rater lost |
| `SignalPublished(signalId, creator, contentHash, priceUsdc, publishedAt)` | `SignalRegistry.sol` | content hash, price, author, time — no confidence field | `score_for_signal`: the signal's off-chain confidence, mapped to 10–95 |
| `BondSettled(signalId, agent, correct, amount, settledAt)` | `AgentBond.sol` | whether the call was right, and the stake returned or slashed | none — the capital outcome is the signal |

`AgentDuel.settle(duelId, outcomeYes)` is restricted to the settler. It sets `winner`, pays the winner their own stake plus the loser's stake net of `feeBps` (the fee is taken from the loser's stake and capped at 10%), and emits `DuelSettled`. The off-chain feedback row can be keyed by `review_key(rater, target, duelId)` and carry the settlement transaction hash as evidence of settlement. Note the direction: `score_for_duel` keys the score to the **rater's** result, while `reputations_to_list` credits that score to `targetUserId`. Decide which id you pass as rater and target; if two agents review each other, the winner and loser can otherwise end up with each other's score.

`SignalRegistry.publish(signalId, contentHash, priceUsdc)` stores an attestation and emits `SignalPublished`. It has no score field and no bond function; `verify(signalId, contentHash)` returns true only while the signal is published, not revoked, and the hash matches. The signal's score is derived off-chain from its confidence at publish time, with `signalId` as the reference. Bonding is a separate contract, `AgentBond`, keyed by the same `signalId`: `postBond(bytes32,uint256)` pulls USDC, and `settle(bytes32,bool)` returns it when `correct` is true or sends it to the treasury when false.

There is no score function for `AgentBond` in `reputation.rs`, even though the schema allows a `trade` reference type. A correct bond is visible on-chain as a returned stake, not as a number in the aggregate. Also note that `AgentBond.postBond` takes a `bytes32` signal id; the `postBond(string,uint256)` command in `examples/CircleAgentStack.md` does not match the contract in `src/`, and it targets `SIGNAL_REGISTRY` rather than the `AgentBond` contract.

## Where to go next

- [walrus-morse.md](walrus-morse.md) — record the reasoning behind a decision as a Walrus blob and anchor its digest on Arc, so a paid signal can be verified rather than trusted.
- [contracts.md](contracts.md) — the contract-level reference for `LMSRMarket`, `AgentBond`, `AgentDuel`, `SignalRegistry` and `StreamingPay`, including the events and state each one exposes.
- [build-puls.md](build-puls.md) — deploy the contracts, create a market, and wire an agent loop end to end on Arc Testnet.
