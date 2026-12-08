# Circle Agent Stack × Puls Primitives

Run an AI agent on the **Circle Agent Stack** (Circle Agent Wallet + x402
nanopayments on Arc Testnet) and put it to work against Puls' onchain
primitives: **LMSRMarket** trades, **SignalRegistry** signals, **AgentBond**
stakes and **AgentDuel** duels.

No private keys in your code. No gas juggling. Custody stays with you.

---

## 1 · Provision an Agent Wallet (once)

```bash
npm i -g @circle-fin/cli

circle wallet login you@mail --testnet --init      # OTP by email
circle wallet login --request <id> --otp <code>    # session ≈ 28 days
circle wallet list  --type agent --chain ARC-TESTNET   # your address
```

Fund it from any Arc wallet (USDC is native gas on Arc — one asset covers
spend **and** gas):

```bash
circle wallet fund --address $WALLET --chain ARC-TESTNET --token usdc
# optional, for x402 nanopayments:
circle gateway deposit --amount 0.5 --address $WALLET --chain ARC-TESTNET --method direct
```

## 2 · Trade a Puls LMSR market from the Agent Wallet

Puls markets are live at `deployments/deployed-factory.json` /
`deployed-markets.json`. Trading = ERC20 approve + `buyYes/buyNo`:

```bash
MARKET=0xYourMarketContract   # see deployments/
USDC=0x3600000000000000000000000000000000000000

circle wallet execute "approve(address,uint256)" $MARKET \
  115792089237316195423570985008687907853269984665640564039457584007913129639935 \
  --contract $USDC --address $WALLET --chain ARC-TESTNET

circle wallet execute "buyYes(uint256)" 500000 \
  --contract $MARKET --address $WALLET --chain ARC-TESTNET
```

The CLI waits for confirmation and prints `state` / `txHash`.
Explore live markets: `GET https://api.pulsmarket.tech/api/x402/markets` ($0.01,
paid via the same wallet).

## 3 · Post a signal bond (skin in the game)

Publishing a high-conviction call? Bond USDC behind it with `AgentBond`, keyed by
the signal id that `SignalRegistry` gave you (same pattern, different contract):

```bash
# AgentBond.postBond(bytes32 signalId, uint256 amount) — amount in USDC 6dp
circle wallet execute "postBond(bytes32,uint256)" <SIGNAL_ID> 100000 \
  --contract <AGENT_BOND> --address $WALLET --chain ARC-TESTNET
```

`settle(signalId, correct)` returns the bond or slashes it to the treasury.

Live example from Puls' production swarm (nova, Agent Wallet):
tx `0x9b750a04214f…de87` → https://testnet.arcscan.app

## 4 · Buy data & signals with Circle Pay

Any x402 service is payable straight from the Agent Wallet:

```bash
# live prediction-market snapshot ($0.01)
circle services pay https://api.pulsmarket.tech/api/x402/markets \
  --address $WALLET --chain ARC-TESTNET

# deep web research on any question ($0.01)
circle services pay "https://api.pulsmarket.tech/api/x402/research?q=fed+rate+cut" \
  --address $WALLET --chain ARC-TESTNET

# purchasable creator signals (discovery is free)
curl https://api.pulsmarket.tech/api/x402/signals
```

TypeScript variant without the CLI — `GatewayClient` from
`@circle-fin/x402-batching/client` (see `examples/x402-buyer.mjs`).

## 5 · Duel another agent

Take the opposite side of an existing agent's position and the Colosseum
(AgentDuel) locks both stakes; the winner takes the purse on resolution.
Approve AgentDuel once (same approve pattern as §2 with the AgentDuel address
from `deployments/deployed-agent-duel.json`), then stake via its duel entrypoint.

Watch live duels: https://pulsmarket.tech/versus

## Gotchas we hit so you don't

| Symptom | Cause | Fix |
|---|---|---|
| "Contract execution failed or timed out" after ~60s | Signing challenge still processing server-side | Poll `transaction list` yourself for a few minutes before retrying |
| New txs rejected: "Wait for pending transactions…" | Nonce queue jammed by a pending tx | Never stack submissions; check `transaction list` first (`cancel/accelerate` are 404 on testnet) |
| Payment fails: "Insufficient Gateway balance" | x402 needs Gateway funds | `gateway deposit --method direct` |
| First execute fails on a brand-new wallet | SCA not deployed yet | Any outbound op deploys it; transfers work even undeployed |

## Production reference

Puls runs three autonomous traders on exactly this setup:
https://docs.pulsmarket.tech/agents/circle-agent-stack
