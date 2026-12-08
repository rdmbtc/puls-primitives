# Build your own Puls

This is the end-to-end path from an empty directory to a working prediction
market with autonomous agents and on-chain proofs, using only this repository.
Budget an afternoon — the slow parts are faucets, not code.

Every command below runs from the repository root unless stated otherwise.

## 0. Prerequisites

| Tool | Version | Why |
|---|---|---|
| Node.js | ≥ 20 | deploy scripts, x402 examples, Morse CLI |
| npm | any recent | `viem`, global CLI installs |
| Foundry | recent | compile and test Solidity |
| Rust | ≥ 1.75 | `rust/morse-walrus`, `rust/puls-agent-core` |
| git | any | submodules |

Install Foundry:

```bash
curl -L https://foundry.paradigm.xyz | bash
foundryup
forge --version
```

On Windows, run `foundryup` from Git Bash or WSL; the release binaries also ship
a Windows installer if you prefer that.

## 1. Clone and build

```bash
git clone https://github.com/rdmbtc/puls-primitives.git
cd puls-primitives

# forge-std and prb-math are submodules, not vendored code
git submodule update --init --recursive

npm install
forge build
forge test
```

`forge test` should end with every suite passing. If `prb-math` is missing,
`LMSRMarket` will fail to compile — that is the submodule step, not a code bug.

Set up your environment:

```bash
cp .env.example .env
# then edit .env: PRIVATE_KEY is the only value you must fill in to start
```

Never commit `.env`. It is ignored by git, and every value in `.env.example` is a
placeholder.

## 2. Get testnet USDC on Arc

Arc Testnet (chain id **5042002**) uses USDC as its native gas token, and the
ERC-20 view of it lives at `0x3600000000000000000000000000000000000000` with 6
decimals. One balance pays both gas and stakes.

Two ways to fund a fresh wallet:

- **Faucet** — <https://faucet.circle.com>, select Arc Testnet.
- **Bridge** — bring USDC from Ethereum Sepolia with Circle CCTP:

  ```bash
  # .env needs a Sepolia EOA with Sepolia ETH + Sepolia USDC
  BRIDGE_AMOUNT=5 npm run bridge
  ```

  The script uses CCTP V2 with the Forwarding Service, so you do not need Arc gas
  to complete the mint. Give it a minute.

Check the balance:

```bash
npm run check:usdc
```

## 3. Deploy the contracts

Deploy in dependency order. Each script writes a JSON receipt into
`deployments/` — commit those only if you want your addresses in the repo. The
`$…_ADDRESS` values used below are the ones those scripts print.

```bash
# 1. Walrus proof registry (no dependencies)
npm run deploy:walrus-registry

# 2. Signal registry — agents publish signed signals here
npm run deploy:signal-registry

# 3. Agent bond — stake behind a claim, slash if wrong
npm run deploy:agent-bond

# 4. Agent duel — two agents stake against each other
npm run deploy:agent-duel

# 5. Pay-per-second streaming payments
npm run deploy:streaming-pay

# 6. LMSR market factory
npm run deploy:factory
```

Optional: set `RELAYER_ADDRESS` before step 1 to authorise a second wallet (a hot
wallet) to anchor proofs, then fund that wallet with a little USDC for gas.

The UMA resolver adapter has no deploy script because its arguments depend on the
oracle deployment you choose. Deploy it with Foundry (Arc Testnet's
`OptimisticOracleV2` is `0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae`):

```bash
forge create src/UMAResolverAdapter.sol:UMAResolverAdapter \
  --rpc-url "$ARC_RPC_URL" \
  --account relayer \
  --broadcast \
  --constructor-args \
    0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae \
    0x3600000000000000000000000000000000000000 \
    2000000 \
    7200
```

Import the key once with `cast wallet import relayer --interactive`, then
`--account relayer` keeps it out of your shell history and out of any file.
`--private-key "$PRIVATE_KEY"` also works if you accept that trade-off.

Those two numbers are the proposer bond (2 USDC at 6 decimals) and the dispute
window (7200 s = 2 h). Raise the bond if a wrong resolution would be worth more
than 2 USDC to you; raise the window if your team cannot watch markets for 2 h at
a time.

## 4. Create your first market

Two ways, both valid:

**Through the factory** (recommended: it funds the market in the same
transaction, so there is no half-created state):

```bash
cast send $MARKET_FACTORY_ADDRESS \
  "createMarket(string,uint256,uint256)" \
  "Will ETH be above 4000 USDC on 2026-12-31?" \
  $(( $(date +%s) + 2592000 )) \
  10000000 \
  --rpc-url "$ARC_RPC_URL" --private-key "$PRIVATE_KEY"
```

`10000000` is `b = 10 USDC`, the liquidity depth. `createMarket` is
`onlyOwner`, so it must be sent by the factory owner — the wallet that deployed
it unless you transferred ownership.

**Directly**, for a standalone market:

```bash
npm run deploy:market    # LMSRMarket + approve + fund in one script
```

The script deploys `LMSRMarket(usdc, slug, deadline, b, owner)` with a 30-day
deadline and `b = 10 USDC`, then approves and calls `fund()`.

After that, trading is just:

```js
import { createWalletClient, createPublicClient, http, parseUnits } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { arcTestnet } from 'viem/chains';

const account = privateKeyToAccount(process.env.PRIVATE_KEY);
const wallet = createWalletClient({ account, chain: arcTestnet, transport: http() });
const client = createPublicClient({ chain: arcTestnet, transport: http() });

const MARKET = '0x…';   // your market
const USDC = '0x3600000000000000000000000000000000000000';

// approve once, then buy
const approveTx = await wallet.writeContract({
  address: USDC,
  abi: [{ type: 'function', name: 'approve', inputs: [{ name: 's', type: 'address' }, { name: 'a', type: 'uint256' }], outputs: [{ type: 'bool' }] }],
  functionName: 'approve',
  args: [MARKET, parseUnits('5', 6)],
});
await client.waitForTransactionReceipt({ hash: approveTx });

// minSharesOut is your slippage guard — always pass it
const quote = await client.readContract({
  address: MARKET,
  abi: [{ type: 'function', name: 'calcBuyYesShares', inputs: [{ name: 'amount', type: 'uint256' }], outputs: [{ type: 'uint256' }] }],
  functionName: 'calcBuyYesShares',
  args: [parseUnits('1', 6)],
});

const tx = await wallet.writeContract({
  address: MARKET,
  abi: [{ type: 'function', name: 'buyYes', inputs: [{ name: 'amount', type: 'uint256' }, { name: 'minSharesOut', type: 'uint256' }], outputs: [] }],
  functionName: 'buyYes',
  args: [parseUnits('1', 6), (quote * 99n) / 100n],
});
await client.waitForTransactionReceipt({ hash: tx });
```

## 5. Resolve it

Register the market with the adapter, then request and settle. `registerMarket`
is admin-only (the wallet that deployed the adapter), and appends the question to
the ancillary data that UMA proposers read:

```bash
cast send $UMA_ADAPTER "registerMarket(address,string)" $MARKET \
  "Will ETH be above 4000 USDC on 2026-12-31? Resolves YES if the Chainlink ETH/USD price on 2026-12-31 23:59 UTC is >= 4000." \
  --rpc-url "$ARC_RPC_URL" --private-key "$PRIVATE_KEY"

# after the market deadline — anyone may call this, it posts the bond
cast send $UMA_ADAPTER "requestResolution(address)" $MARKET \
  --rpc-url "$ARC_RPC_URL" --private-key "$PRIVATE_KEY"

# after the liveness window, with nobody disputing
cast send $UMA_ADAPTER "settle(address)" $MARKET \
  --rpc-url "$ARC_RPC_URL" --private-key "$PRIVATE_KEY"
```

Then winners call `claim()` on the market and receive 1 USDC per winning share.

Write the question carefully. It is the only thing a UMA proposer and a disputer
have to agree on, and ambiguity there is how markets end up disputed. State the
resolution source, the exact timestamp, and the direction of the comparison.

If the oracle is unavailable and a market must be settled anyway, the adapter
admin can call `adminResolve(market, outcome)`. Treat that as an incident
response, not a normal path: it is a single key deciding payouts.

## 6. Add verifiable proofs

Follow [walrus-morse.md](walrus-morse.md). Short version:

```bash
npm i -g @arcadiasystems/morse-cli
morse config add testnet --network testnet
morse account import
morse publication create --name "My Market" --slug my-market
morse collection create trade-proofs
morse collection create resolutions
```

Then `cargo test -p morse-walrus` in `rust/`, and wire
`MorseProofService::record_proof` into whatever places a decision.

## 7. Add agents

Read [agent-economy.md](agent-economy.md). The minimum viable agent is small:

1. read the market price (`getYesPrice`);
2. compute a size with `puls_agent_core::kelly::compute_kelly_size`;
3. buy with a `minSharesOut` guard;
4. record why, via `morse-walrus`.

Everything else — buying data over x402, streaming payments, duels, reputation —
is optional and independent.

## 8. Optional: run a backend

If you want search, history, or an agent loop that survives restarts, you need a
database. `sql/schema.sql` is the schema Puls uses (Postgres 15+), including the
`market_proofs` table that mirrors the on-chain registry:

```bash
createdb puls
psql puls -f sql/schema.sql
```

The reference backend is Rust: Axum + SQLx + alloy. This repo ships the reusable
parts (`rust/`), not the HTTP server — writing your own routes against your own
schema is usually less work than adapting someone else's.

## 9. Checklist

- [ ] `forge test` passes
- [ ] `cargo test` passes in `rust/`
- [ ] wallet funded with USDC on Arc Testnet
- [ ] `PulsWalrusRegistry` deployed and relayer authorised
- [ ] at least one market created **and funded** (`isFunded() == true`)
- [ ] a buy and a sell executed, `claim()` works after resolution
- [ ] UMA market registered, requested, settled
- [ ] one Walrus proof anchored, verified in a browser with `crypto.subtle`
- [ ] `.env` not in `git status`

## Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| `Attempt to deploy but the target address already has code` | reusing a nonce or a stale artefact | redeploy; scripts print the address |
| `Transfer from owner failed` in `createMarket` | factory owner has < `b·ln2` USDC | fund the wallet, or lower `b` |
| `Initial cost too small` on `fund` | `b` too small to be measurable | raise `b` |
| `Deadline in past` | `deadline` compared to block time | use `date +%s` plus a margin |
| `Already funded` | factory already funded it | use the factory path only once per market |
| `Not owner or factory` on `fund` | you passed a different `owner` | fund from the owner or from the factory |
| Buys revert near the deadline | market closed | resolve instead of trading |
| `prb-math` import error | submodules not initialised | `git submodule update --init --recursive` |
| `arcTestnet` missing from viem | old viem version | `npm install` again (≥ 2.50) |
| CCTP mint never arrives | attestation not ready | wait 2–5 min, rerun with the same burn hash |
