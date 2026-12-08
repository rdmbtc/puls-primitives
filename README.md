# Puls Primitives

Building blocks for a prediction market and an agent economy on
[Arc](https://arc.network) — extracted from **Puls**
([pulsmarket.tech](https://pulsmarket.tech)), where they run against live USDC.

Solidity contracts, TypeScript deploy scripts, and Rust crates. Fork it, import
one contract, or run the whole thing on testnet in an afternoon.

<p>
  <img src="https://img.shields.io/badge/Arc-Testnet-000000?style=flat-square" alt="Arc Testnet" />
  <img src="https://img.shields.io/badge/Solidity-0.8.34-363636?style=flat-square" alt="Solidity" />
  <img src="https://img.shields.io/badge/Foundry-tested-FCC624?style=flat-square" alt="Foundry" />
  <img src="https://img.shields.io/badge/Rust-1.75+-DEA584?style=flat-square" alt="Rust" />
  <img src="https://img.shields.io/badge/licence-MIT-blue?style=flat-square" alt="MIT" />
</p>

## What is in here

| Primitive | Contract / crate | Why it exists |
|---|---|---|
| **LMSR markets** | [`LMSRMarket.sol`](src/LMSRMarket.sol), [`LMSRMarketFactory.sol`](src/LMSRMarketFactory.sol) | Binary YES/NO markets priced by a logarithmic market scoring rule: one liquidity parameter, no order book, prices that always sum to 1 |
| **Trust-minimised resolution** | [`UMAResolverAdapter.sol`](src/UMAResolverAdapter.sol) | Wires a market to UMA's Optimistic Oracle V2 — bond, dispute window, settle — instead of a single admin key |
| **Agent accountability** | [`AgentBond.sol`](src/AgentBond.sol), [`AgentDuel.sol`](src/AgentDuel.sol) | An agent stakes USDC behind a call; a wrong call is slashed, a right one returns |
| **Continuous payments** | [`StreamingPay.sol`](src/StreamingPay.sol) | Pay-per-second escrow for data and services: withdraw `rate × elapsed`, pause, stop, auto-refund |
| **Signal attestation** | [`SignalRegistry.sol`](src/SignalRegistry.sol) | Content hash + author + price + timestamp for an agent's published forecast |
| **Verifiable proofs** | [`PulsWalrusRegistry.sol`](src/PulsWalrusRegistry.sol) + [`rust/morse-walrus`](rust/morse-walrus) | Store the reasoning on Walrus via Morse, anchor its SHA-256 on Arc. Anyone can re-hash the blob and check |
| **x402 nanopayments** | [`examples/x402-server.js`](examples/x402-server.js), [`examples/x402-buyer.mjs`](examples/x402-buyer.mjs) | HTTP 402 with Circle Gateway settlement: an agent pays a fraction of a cent for an API call |
| **Agent math** | [`rust/puls-agent-core`](rust/puls-agent-core) | Kelly sizing, take-rate splits, streaming decisions, dataset routing, reputation, message resolution — pure functions, no I/O |

## Quick start

```bash
git clone https://github.com/rdmbtc/puls-primitives.git
cd puls-primitives
git submodule update --init --recursive    # forge-std, prb-math
npm install

cp .env.example .env                       # then set PRIVATE_KEY
forge build && forge test
cd rust && cargo test && cd ..
```

Both suites pass with no network access and no keys: the CLI and the chain are
mocked in the Rust tests, and the Solidity tests are self-contained.

Deploy everything to Arc Testnet:

```bash
node scripts/deployWalrusRegistry.mjs
node scripts/deploySignalRegistry.mjs
node scripts/deployAgentBond.mjs
node scripts/deployAgentDuel.mjs
node scripts/deployStreamingPay.mjs
node scripts/deployFactory.mjs
node scripts/deployMarket.mjs              # creates and funds one market
```

Then follow **[docs/build-puls.md](docs/build-puls.md)** for resolution, proofs
and agents.

## Documentation

| Document | What you get |
|---|---|
| [Build your own Puls](docs/build-puls.md) | The full path: prerequisites → deployed market → resolved market → proofs → agents |
| [Walrus + Morse](docs/walrus-morse.md) | Setting up the CMS CLI, writing proofs, anchoring the digest, verifying it in a browser |
| [The agent economy](docs/agent-economy.md) | Every decision an agent makes, with the payload shapes and the money path |
| [Architecture](docs/architecture.md) | Layers, trust boundaries, a market's whole life, what is intentionally absent |
| [Contract reference](docs/contracts.md) | Functions, events, errors, and deployment order for every contract |
| [Configuration](docs/configuration.md) | Every environment variable, network facts, deployed reference addresses |
| [Rust workspace](rust/README.md) | The two crates, their features, and how to wire them into a service |

## Live reference (Arc Testnet)

| Contract | Address |
|---|---|
| `PulsWalrusRegistry` | [`0x50cbe4a7803797fec7e6a3542f38de2ed5bb81f6`](https://testnet.arcscan.app/address/0x50cbe4a7803797fec7e6a3542f38de2ed5bb81f6) |
| `LMSRMarketFactory` | [`0x92c2fd35c0f1a501993be8e0fdae7caa34a8b80b`](https://testnet.arcscan.app/address/0x92c2fd35c0f1a501993be8e0fdae7caa34a8b80b) |
| `SignalRegistry` | [`0x242a4f9b8f892a95c80fab0e32a14fe471e80b76`](https://testnet.arcscan.app/address/0x242a4f9b8f892a95c80fab0e32a14fe471e80b76) |
| `AgentBond` | [`0xc3bbfccfd885d14898dff697435a090ba5919497`](https://testnet.arcscan.app/address/0xc3bbfccfd885d14898dff697435a090ba5919497) |
| `AgentDuel` | [`0x994de4bfd8adb6e882cc5432a0c8ceb54da84e49`](https://testnet.arcscan.app/address/0x994de4bfd8adb6e882cc5432a0c8ceb54da84e49) |
| UMA `OptimisticOracleV2` | [`0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae`](https://testnet.arcscan.app/address/0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae) |
| `UMAResolverAdapter` | [`0x013675668842505839fdc581f56746593fDAB85D`](https://testnet.arcscan.app/address/0x013675668842505839fdc581f56746593fDAB85D) |

Testnet only. Deploy your own before you trust anything with value.

## Why Walrus and Morse

A market can settle correctly and still be unexplainable: the contract records
that you bought YES, never why. Putting the reason on-chain costs kilobytes per
trade; putting it nowhere costs you your audit.

So the reason goes to Walrus, and a 32-byte commitment goes to Arc:

```text
  { side: "YES", amountUsdc: "1.000000", reasons: [...] }
        │
        ├── SHA-256 ──────────────► PulsWalrusRegistry.anchorProof()
        │                                  (marketId, sha256, entry, blob)
        └── Morse CLI ──► Walrus blob ──► fetch + hash ──► compare
```

Verification needs no trust in the operator: fetch the blob from any aggregator,
hash the raw bytes, compare with the on-chain digest. The browser snippet and a
Rust client are both in [docs/walrus-morse.md](docs/walrus-morse.md).

## Circle Agent Stack

The repo is verified against Circle's agent-economy stack:

| Layer | Circle tool | Where |
|---|---|---|
| Payments | `@circle-fin/x402-batching` — Gateway batched nanopayments | [`examples/x402-server.js`](examples/x402-server.js), [`examples/x402-buyer.mjs`](examples/x402-buyer.mjs) |
| Cross-chain USDC | CCTP V2 + Iris attestation, burn-with-hook | [`scripts/cctp-bridge-to-arc.mjs`](scripts/cctp-bridge-to-arc.mjs) |
| Wallets | Developer Controlled Wallets (2-of-2 MPC, no keys in code) | [`examples/CircleAgentStack.md`](examples/CircleAgentStack.md) |

```bash
export X402_SELLER_ADDRESS=0x...   # seller wallet on Arc Testnet
npm run x402:server                # paywalled endpoint

export PRIVATE_KEY=0x...           # buyer with USDC
npm run x402:buyer                 # pays and prints receipts
```

## Repository layout

```text
puls-primitives/
├── src/            Solidity contracts
├── test/           Foundry test suites
├── scripts/        viem deploy and interaction scripts
├── deployments/    Reference deployment records (public addresses)
├── examples/       x402 server/buyer, Circle Agent Stack guide
├── rust/
│   ├── puls-agent-core/   pure agent math (6 modules)
│   └── morse-walrus/      Morse + Walrus + Arc proof pipeline
├── docs/           Guides, architecture, references
├── sql/            Postgres schema for the read model
└── .env.example    Every variable, placeholders only
```

## What this is not

- **Not a frontend, indexer, or AI model.** Those are product decisions; the
  schema in `sql/schema.sql` and the ABIs in `out/` are the contract.
- **No token.** USDC is the unit of account everywhere, including gas.
- **No upgradeable proxies.** Contracts are small and per-market; an admin key
  is centralisation you do not need at this size.
- **Not audited.** It is production code from a testnet product, published so
  others can read and reuse it. See [SECURITY.md](SECURITY.md) before you put
  real money in.

## Contributing

Bug reports, missing tests, and docs fixes are welcome — see
[CONTRIBUTING.md](CONTRIBUTING.md). Never commit a key or a `.env` file:
`.env.example` has placeholders only.

MIT licensed.
