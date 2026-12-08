# Security

These contracts hold real USDC. On testnet that is cheap; on mainnet it is not.
Read this before you deploy anything with value in it.

## Reporting a vulnerability

Do not open a public issue for a vulnerability that can move funds.

- Open a private security advisory on the repository
  (Security → Report a vulnerability), or
- Email the maintainer listed in the repository profile.

Include: the contract and function, a description of the loss, and ideally a
Foundry test that demonstrates it. Expect an acknowledgement within a few days.

## Threat model

| Risk | Where | Mitigation in this repo |
|---|---|---|
| LMSR maths pays out more than it holds | `LMSRMarket` | `fund()` locks `b·ln2`, `ownerWithdraw` only takes the surplus after resolution; property tests in `test/LMSRMarketV2.t.sol` |
| Slippage / sandwich on a trade | `buyYes`, `sellYes` | every entry point has a `minSharesOut` / `minUsdcOut` overload — **use it** |
| Repeated or forged resolution | `UMAResolverAdapter` | UMA bond + liveness window; `adminResolve` is an incident tool, not a path |
| Stale price used after deadline | `LMSRMarket` | trading closes at `deadline`; resolve before you accept late claims |
| Proof substitution | `PulsWalrusRegistry` | digest is per-payload; clients verify bytes, not metadata |
| Relayer key compromise | `morse-walrus` | a relayer can anchor proofs, not move user funds; keep the key hot and small |
| Operator lies about a proof | off-chain | verification is trustless: fetch blob, hash, compare — never rely on the API's word |
| Secret leak | `.env`, scripts | `.env` ignored; `.env.example` has placeholders only; see the rules below |

## What the contracts explicitly trust

- **USDC at a fixed address.** The constructor takes it; there is no upgrade path.
- **The owner.** `resolve`, `ownerWithdraw`, `createMarket` and the adapter's
  admin functions are privileged. Use `Ownable2Step`, keep the owner behind a
  multisig, and treat a compromised owner as a total loss for that deployment.
- **UMA's Optimistic Oracle V2.** If it settles incorrectly and nobody disputed,
  the market pays out on that settlement. Your only defence is the bond and the
  liveness window.

## What they do not trust

- The frontend, the indexer, and the API. All numbers a user sees should come
  from a `view` call or a receipt, not from a database field.
- The Walrus aggregator. A blob is accepted only if its digest matches the
  on-chain value.
- The Morse index. `morseEntryId` is a convenience pointer for humans; the digest
  is the evidence.

## Operating rules

1. **Never commit a key.** `.env` is in `.gitignore`; keep it that way. A key in
   a commit is compromised even after a force-push.
2. **Separate wallets.** Deployer (cold-ish), relayer (hot, hours of gas),
   treasury (multisig). Do not let the agent runtime hold any of them.
3. **Cap the agent.** Per-trade and per-day spend limits live in your code, not in
   the contract. An agent with an unlimited approval is a bug waiting for a
   prompt injection.
4. **Simulate before signing.** `publicClient.simulateContract` catches most
   reverts before you pay gas, and it is what the deploy scripts already do.
5. **Watch the dispute window.** A market nobody is watching is a market that can
   be resolved incorrectly for the price of a bond.
6. **Rotate on suspicion.** If a key may have been exposed, move funds first and
   investigate second.

## Known limitations

- `LMSRMarket` uses fixed-point `ln`/`exp`; extreme `b` values lose precision.
  The tests cover the range the product uses, not all of `uint256`.
- `UMAResolverAdapter` relies on ancillary data being accurate; a malformed
  question can be resolved in a way users did not intend. Validate questions
  before `registerMarket`.
- The proof pipeline tolerates anchor failures to keep Walrus proofs durable. A
  monitoring job should alert on `anchor IS NULL` rows in `market_proofs`.
- Testnet Walrus blobs expire. Re-anchor before your audit window closes.
