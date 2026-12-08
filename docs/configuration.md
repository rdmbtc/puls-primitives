# Configuration reference

Everything the repo reads from the environment, and the network facts you need
to fill it in. All values in `.env.example` are placeholders.

## Networks

| | Arc Testnet |
|---|---|
| Chain id | `5042002` |
| Gas token | USDC (native, 18-decimal display, 6-decimal ERC-20 view) |
| USDC ERC-20 | `0x3600000000000000000000000000000000000000` |
| Explorer | <https://testnet.arcscan.app> |
| Faucet | <https://faucet.circle.com> |
| CCTP domain | `26` (Ethereum Sepolia is `0`) |

viem ships `arcTestnet` (import from `viem/chains`), including a default public
RPC, so the scripts in this repo run without `ARC_RPC_URL`.

## Deployed reference addresses

Puls's own testnet deployment, recorded in `deployments/`. Use them to read a
live market, or ignore them and deploy your own.

| Contract | Address |
|---|---|
| `PulsWalrusRegistry` | `0x50cbe4a7803797fec7e6a3542f38de2ed5bb81f6` |
| `LMSRMarketFactory` | `0x92c2fd35c0f1a501993be8e0fdae7caa34a8b80b` |
| `SignalRegistry` | `0x242a4f9b8f892a95c80fab0e32a14fe471e80b76` |
| `AgentBond` | `0xc3bbfccfd885d14898dff697435a090ba5919497` |
| `AgentDuel` | `0x994de4bfd8adb6e882cc5432a0c8ceb54da84e49` |
| UMA `OptimisticOracleV2` | `0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae` |
| `UMAResolverAdapter` | `0x013675668842505839fdc581f56746593fDAB85D` |

These are addresses, not endorsements: a testnet contract can be redeployed or
abandoned at any time. For anything real, deploy your own copy.

## Environment variables

### Required to deploy

| Variable | Example | Notes |
|---|---|---|
| `PRIVATE_KEY` | `0xabc…` | Deployer and relayer. Use a dedicated hot wallet with a small balance. |

### Optional, used by deploy scripts

| Variable | Default | Used by |
|---|---|---|
| `ARC_RPC_URL` | viem's public Arc RPC | every `scripts/*.mjs` |
| `USDC_ADDRESS` | `0x3600…0000` | bond, duel, streaming, market |
| `RELAYER_ADDRESS` | deployer | `deployWalrusRegistry.mjs` — extra wallet allowed to `anchorProof` |
| `TREASURY_ADDRESS` | deployer | bond, duel — where slashed stake and fees go |
| `AGENT_DUEL_FEE_BPS` | `0` | `deployAgentDuel.mjs`, capped at 1000 (10%) |
| `MARKET_QUESTION` | a BTC question | `deployMarket.mjs` — also used as the slug |
| `BRIDGE_AMOUNT` | `1` | `cctp-bridge-to-arc.mjs`, USDC to bridge |
| `DEST_ADDRESS` | source EOA | `cctp-bridge-to-arc.mjs` — Arc recipient |

### Walrus and Morse

| Variable | Default | Notes |
|---|---|---|
| `MORSE_PRIVATE_KEY` | — | Bech32 Sui key `suiprivkey1…`. Prefer exporting it in the shell for CI rather than writing it to a file. |
| `MORSE_BIN` | `morse` on `PATH` | Absolute path to the CLI (or to `dist/index.js` on Windows). |
| `MORSE_PUB_SLUG` | `puls-market` | Publication that owns the proof entries. |
| `MORSE_WALRUS_UPLOAD_RELAY` | `auto` | Passed through to the CLI as `--upload-relay`. |
| `MORSE_AUTO_PROOFS` | `true` | Whether the app writes a proof after every decision. |
| `WALRUS_AGGREGATOR_URL` | Walrus Testnet aggregator | Where proofs are read back for verification. |

### x402 examples

| Variable | Default | Notes |
|---|---|---|
| `X402_SELLER_ADDRESS` | — | Wallet receiving x402 nanopayments in `examples/x402-server.js`. |
| `X402_URL` | `http://localhost:3000` | Server the buyer pays. |
| `PORT` | `3000` | Example server port. |

### Optional backend

| Variable | Notes |
|---|---|
| `DATABASE_URL` | Postgres 15+; apply `sql/schema.sql` |
| `DEMO_MARKET_ADDRESS` | Market the demo scripts talk to |

## Rules that keep you out of trouble

1. **`.env` is git-ignored; keep it that way.** `git status` before every commit.
   If a key ever lands in a commit, rotate it — rewriting history is not enough.
2. **One wallet per role.** Deployer, relayer, and treasury should be different
   keys. A relayer is online by definition; it should hold hours of gas, not
   your treasury.
3. **Never put a provider URL with an API key in this repo.** Set
   `ARC_RPC_URL` locally instead; the public default is fine for testnets and
   unusable for production traffic.
4. **Sui and Arc keys are different keys.** Morse needs a Sui key with SUI + WAL;
   anchoring needs an Arc key with USDC. The split is deliberate: a compromise of
   one does not drain the other.

## Testnet caveats

- Walrus Testnet and Sui Testnet **reset periodically**. Blobs you anchored can
  disappear; the on-chain digest survives, which is exactly why the digest — not
  the blob — is what the contract stores.
- Faucets are rate-limited per address and sometimes per network. Keep one funded
  wallet rather than creating ten.
- UMA's testnet oracle has its own bond currency and liveness minimums; if
  `requestPrice` reverts, check `setConfig` values against the oracle's
  `getRequest` defaults.
