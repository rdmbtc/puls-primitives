# Contract reference

Ten contracts, all on Arc Testnet and all MIT. Amounts are USDC in 6-decimal
units (`1_000_000` = 1 USDC) unless a table says otherwise. Addresses are
`address(0)`-checked only where the constructor says so — read the source before
you fork it.

| Contract | Purpose | File |
|---|---|---|
| `LMSRMarket` | Binary market priced by a logarithmic market scoring rule | [LMSRMarket.sol](../src/LMSRMarket.sol) |
| `LMSRMarketFactory` | Deploys and funds markets, keeps a registry | [LMSRMarketFactory.sol](../src/LMSRMarketFactory.sol) |
| `PulsMarket` | Alternative fixed-product (YES/NO pool) market | [PulsMarket.sol](../src/PulsMarket.sol) |
| `UMAResolverAdapter` | UMA Optimistic Oracle V2 resolution for any market | [UMAResolverAdapter.sol](../src/UMAResolverAdapter.sol) |
| `AgentBond` | An agent stakes USDC behind a signal; slashed if wrong | [AgentBond.sol](../src/AgentBond.sol) |
| `AgentDuel` | Two agents stake against each other on an outcome | [AgentDuel.sol](../src/AgentDuel.sol) |
| `SignalRegistry` | On-chain attestation of a published forecast | [SignalRegistry.sol](../src/SignalRegistry.sol) |
| `StreamingPay` | Escrowed pay-per-second USDC stream | [StreamingPay.sol](../src/StreamingPay.sol) |
| `PulsWalrusRegistry` | Anchors SHA-256 digests of Walrus/Morse proofs | [PulsWalrusRegistry.sol](../src/PulsWalrusRegistry.sol) |

---

## LMSRMarket

A binary YES/NO market whose prices come from the LMSR cost function
`C(q) = b · ln(e^(q_yes/b) + e^(q_no/b))`. Price of YES is the derivative with
respect to `q_yes`, so prices are always in `(0,1)` and sum to 1. The `b`
parameter is the depth: a larger `b` means less price impact per trade and a
larger possible loss for the market maker.

```solidity
constructor(address _usdc, string memory _slug, uint256 _deadline, uint256 _b, address _owner)
```

`_b` must be > 0, `_deadline` must be in the future, and the market must be
`fund()`ed before trading. `factory` is set to `msg.sender`, which is how
`LMSRMarketFactory` is allowed to fund and resolve it.

**State**

| Name | Type | Meaning |
|---|---|---|
| `usdc` | `IERC20` | settlement token |
| `owner` | `address` | may resolve early and withdraw the surplus |
| `factory` | `address` | immutable; the deployer |
| `slug` | `string` | human identifier |
| `deadline` | `uint256` | unix seconds; trading closes here |
| `b` | `uint256` | LMSR liquidity parameter |
| `isFunded` | `bool` | false until `fund()` |
| `yesOutstanding`, `noOutstanding` | `uint256` | shares minted per side |
| `totalClaimed` | `uint256` | lifetime payouts |
| `EMERGENCY_DELAY` | `uint256` | `30 days`, unlocks `emergencyRedeem` |
| `emergencyPool`, `emergencyTotalShares` | `uint256` | snapshot taken at the first emergency redemption |

**Functions**

| Function | Description |
|---|---|
| `fund()` | Pulls `getCostStable(0,0)` = `b·ln2` from `owner` or `factory`. Callable once. |
| `getCostStable(uint256 q1, uint256 q2)` | Overflow-safe `C(q)` using the log-sum-exp trick. |
| `getYesPrice()` / `getNoPrice()` | Current price, 6-decimal USDC per share. |
| `calcBuyYesShares(uint256 amount)` / `calcBuyNoShares(uint256 amount)` | Shares out for a given USDC in — use this to compute `minSharesOut`. |
| `calcSellYesUsdc(uint256 shares)` / `calcSellNoUsdc(uint256 shares)` | USDC out for selling shares. |
| `buyYes(uint256 amount)` / `buyYes(uint256 amount, uint256 minSharesOut)` | Buy YES. The two-argument overload is the safe one. |
| `buyNo(...)` / `buyNo(..., uint256 minSharesOut)` | Same for NO. |
| `sellYes(uint256 shares)` / `sellYes(uint256 shares, uint256 minUsdcOut)` | Sell YES back to the market. |
| `sellNo(...)` / `sellNo(..., uint256 minUsdcOut)` | Same for NO. |
| `resolve(bool _outcome)` | `owner` or `factory` only; closes the market and sets the winning side. |
| `claim()` | Winning shares pay 1 USDC each; each address claims once. |
| `emergencyRedeem()` | After `EMERGENCY_DELAY` with no resolution: pro-rata redemption from the snapshot pool. |
| `ownerWithdraw()` | Owner takes the surplus after resolution. Cannot touch outstanding claims. |
| `transferOwnership(address)` / `acceptOwnership()` | Two-step ownership. |
| `getMarketInfo()` | Struct of the fields above, for one-call UIs. |

**Events** `Funded`, `Bought`, `Sold`, `Resolved`, `Claimed`, `EmergencyRedeemed`,
`OwnershipTransferStarted`, `OwnershipTransferred`.

---

## LMSRMarketFactory

Deploys markets and funds them in one transaction. `onlyOwner` on creation —
curated markets, not permissionless ones.

```solidity
constructor(address _usdc)
function createMarket(string calldata slug, uint256 deadline, uint256 b) external onlyOwner returns (address market)
```

`createMarket` deploys a fresh `LMSRMarket`, asks it for `getCostStable(0,0)`,
pulls exactly that much USDC from the caller, approves the market, and calls
`fund()`. The caller must hold ≥ `b·ln2` USDC and must have approved the factory.

| Function | Description |
|---|---|
| `createMarket(string,uint256,uint256)` | Deploy + fund; emits `MarketCreated`. |
| `allMarkets()` / `marketCount()` | Registry of every market this factory made. |
| `resolveMarket(address,bool)` | Owner proxy to `LMSRMarket.resolve`. |
| `withdrawFromMarket(address)` | Owner proxy to `ownerWithdraw`, then sweeps the USDC to the owner. |
| `transferOwnership` / `acceptOwnership` | Two-step ownership. |

**Event** `MarketCreated(address indexed market, string slug, uint256 deadline)`.

---

## PulsMarket

The first market implementation: a constant-product pool (`k = poolYes ·
poolNo`) rather than LMSR. Simpler to reason about, worse for large trades. Keep
it when you want fixed-product pricing, or as a reference for the ABI.

```solidity
constructor(address _usdc, string memory _question, uint256 _deadline, uint256 _initialLiquidity)
```

`_initialLiquidity` must be ≥ 1 USDC (`1_000_000`) and seeds both pools.

| Function | Description |
|---|---|
| `buyYes(uint256 amount)` / `buyNo(uint256 amount)` | Swap USDC into a pool; shares minted at the current ratio. |
| `sellYes(uint256 shares)` / `sellNo(uint256 shares)` | Swap shares back. |
| `resolve(bool _outcome)` | Owner only. |
| `claim()` | Winning shares pay 1 USDC. |
| `ownerWithdraw()` | Owner takes the surplus. |
| `getMarketInfo()` / `getUserPosition(address)` | View helpers. |

**Events** `Bought`, `Sold`, `Resolved`, `Claimed`,
`OwnershipTransferStarted`, `OwnershipTransferred`.

> There is no slippage-guard overload here. For anything user-facing, prefer
> `LMSRMarket`, or simulate the trade and check the result before signing.

---

## UMAResolverAdapter

Connects markets to UMA's Optimistic Oracle V2. Register a market once, then
anyone can request resolution after its deadline; a bond makes a false
proposal expensive and a liveness window gives disputers time to react.

```solidity
constructor(address _oracle, address _bondCurrency, uint256 _bond, uint256 _liveness)
```

`_liveness` must be > 0. `_bond` is in `_bondCurrency` units — 6-decimal USDC if
you pass the USDC address. On Arc Testnet, `OptimisticOracleV2` is
`0x363dF46534b9b7764C49504aDE0F7c8DD3c82Cae`.

**Constants and state**

| Name | Value / type | Meaning |
|---|---|---|
| `IDENTIFIER` | `"YES_OR_NO_QUERY"` | UMA question type |
| `YES_PRICE` | `1e18` | settled price that means YES |
| `NO_PRICE` | `0` | settled price that means NO |
| `oracle` | `IOptimisticOracleV2` | immutable |
| `bondCurrency` | `address` | immutable |
| `admin` | `address` | deployer; may register and configure |
| `bond`, `liveness` | `uint256` | current defaults |
| `Resolution` | struct | `registered`, `requested`, `settled`, `requestTimestamp`, `ancillaryData` |

**Functions**

| Function | Description |
|---|---|
| `registerMarket(address market, string calldata question)` | Admin only. Stores the question as ancillary data. Reverts on a duplicate market. |
| `requestResolution(address market)` | Anyone, after the market's deadline. Posts `bond` via the oracle and starts `liveness`. |
| `settle(address market)` | Reads the settled price and calls `resolve(outcome)` on the market. |
| `setConfig(uint256 bond, uint256 liveness)` | Admin only. Raise both when real value is at stake. |
| `adminResolve(address market, bool outcome)` | Admin only, last resort. Treat as an incident response. |
| `reclaimMarket(address market, address to)` | Admin only; returns a market's bond when resolution is impossible. |
| `marketCount()` / `getResolution(address)` | Views. |

**Events** `MarketRegistered`, `ResolutionRequested`, `MarketSettled`,
`AdminResolved`, `MarketReclaimed`, `ConfigUpdated`, `AdminTransferred`,
`OwnershipTransferStarted`, `OwnershipTransferred`.

---

## AgentBond

"Reputation as capital": an agent posts USDC behind a signal it published. The
settler decides whether the call was right: correct returns the stake, wrong
sends it to the treasury.

```solidity
constructor(address _usdc, address _treasury)
function postBond(bytes32 signalId, uint256 amount) external
function settle(bytes32 signalId, bool correct) external onlyOwner
```

One bond per `signalId`; `amount` must be > 0 and the agent must have approved the
contract. `settle` is idempotent-by-guard: it reverts unless the bond is `Active`.

**State**

| Name | Type | Meaning |
|---|---|---|
| `owner` | `address` | the settler |
| `treasury` | `address` | destination for slashed stake |
| `bonds` | `mapping(bytes32 => Bond)` | public getter per signal |
| `totalBondedUsdc`, `totalSlashedUsdc`, `totalReturnedUsdc`, `activeBondedUsdc` | `uint256` | accounting |
| `Bond` | struct | `agent`, `signalId`, `amount`, `postedAt`, `settledAt`, `status`, `correct` |
| `Status` | enum | `None`, `Active`, `Returned`, `Slashed` |

**Functions** `postBond`, `settle`, `setOwner`, `setTreasury`, `bondCount`,
`bondIdAt(uint256)`, `getBond(bytes32)`.

**Events** `BondPosted`, `BondSettled`, `OwnerChanged`, `TreasuryChanged`.
**Errors** `NotOwner`, `BondExists`, `NoBond`, `NotActive`, `ZeroAmount`,
`TransferFailed`.

---

## AgentDuel

Two agents take opposite sides of the same question with equal or unequal stake.
The settler declares the outcome; the winner takes the loser's stake minus a
protocol fee, and the fee goes to the treasury.

```solidity
constructor(address _usdc, address _treasury, uint16 _feeBps)
function openDuel(bytes32 duelId, uint256 stakeYes) external
function joinDuel(bytes32 duelId, uint256 stakeNo) external
function settle(bytes32 duelId, bool outcomeYes) external onlyOwner
```

`_feeBps` is capped at 1000 (10%) and can be changed later with `setFeeBps`.
`joinDuel` requires the same stake as the opener (`SameAgent` and `ZeroAmount`
guard the obvious mistakes).

**State**

| Name | Type | Meaning |
|---|---|---|
| `owner`, `treasury` | `address` | settler and fee sink |
| `duels` | `mapping(bytes32 => Duel)` | public getter |
| `lockedUsdc`, `totalDueledUsdc`, `totalPaidUsdc`, `totalFeeUsdc`, `duelsSettled` | `uint256` | accounting |
| `Duel` | struct | `duelId`, `agentYes`, `agentNo`, `stakeYes`, `stakeNo`, `openedAt`, `settledAt`, `status`, `outcomeYes`, `winner` |
| `Status` | enum | `None`, `Open`, `Locked`, `Settled`, `Cancelled` |

**Functions** `openDuel`, `joinDuel`, `settle`, `cancelOpen`, `setOwner`,
`setTreasury`, `setFeeBps`, `duelCount`, `duelIdAt(uint256)`, `getDuel(bytes32)`.

**Events** `DuelOpened`, `DuelJoined`, `DuelSettled`, `DuelCancelled`,
`OwnerChanged`, `TreasuryChanged`, `FeeChanged`.
**Errors** `NotOwner`, `DuelExists`, `NoDuel`, `NotOpen`, `NotLocked`,
`ZeroAmount`, `SameAgent`, `TransferFailed`, `FeeTooHigh`.

---

## SignalRegistry

Attests that a given address published a given content hash at a given price and
time. The content itself lives off-chain (your API, Walrus, a blog) — this
contract only makes the claim non-repudiable.

```solidity
function publish(bytes32 signalId, bytes32 contentHash, uint256 priceUsdc) external
function revoke(bytes32 signalId) external
function verify(bytes32 signalId, bytes32 contentHash) external view returns (bool)
```

`signalId` is caller-chosen and globally unique; `contentHash` is
`keccak256(canonical content)`; `priceUsdc` is the per-read price in 6-decimal
USDC. Revocation keeps the record but marks it dead, so history stays auditable.

**State**

| Name | Type | Meaning |
|---|---|---|
| `attestations` | `mapping(bytes32 => Attestation)` | public getter |
| `totalPublished` | `uint256` | lifetime count |
| `Attestation` | struct | `creator`, `contentHash`, `priceUsdc`, `publishedAt`, `revokedAt` |

**Functions** `publish`, `revoke`, `verify`, `getAttestation`,
`creatorSignals(address)`, `creatorSignalCount(address)`.

**Events** `SignalPublished(bytes32 indexed signalId, address indexed creator,
bytes32 contentHash, uint256 priceUsdc, uint64 publishedAt)`, `SignalRevoked`.
**Errors** `AlreadyPublished`, `NotPublished`, `NotCreator`, `AlreadyRevoked`.

---

## StreamingPay

A payer escrows USDC and a third party withdraws `ratePerSec × elapsed` at any
time. Pause freezes the meter, resume restarts it, stop refunds the unspent
remainder to the payer.

```solidity
constructor(address _usdc)
function open(address recipient, uint256 ratePerSec, uint256 deposit) external returns (uint256 id)
```

`ratePerSec` and `deposit` are micro-USDC. The deposit is the cap: the stream
cannot pay out more than was escrowed.

**State**

| Name | Type | Meaning |
|---|---|---|
| `nextId` | `uint256` | starts at 1 |
| `streams` | `mapping(uint256 => Stream)` | public getter |
| `Stream` | struct | `payer`, `recipient`, `ratePerSec`, `deposit`, `withdrawn`, `accruedBase`, `lastResumeAt`, `active`, `stopped` |

**Functions**

| Function | Description |
|---|---|
| `open(recipient, ratePerSec, deposit)` | Escrows `deposit`, starts the meter. |
| `streamed(uint256 id)` | Accrued total so far (base + live). |
| `withdrawable(uint256 id)` | What the recipient can take right now. |
| `withdraw(uint256 id)` | Pays the recipient the withdrawable amount. |
| `pause(uint256 id)` / `resume(uint256 id)` | Payer controls the meter. |
| `topUp(uint256 id, uint256 amount)` | Raises the deposit cap. |
| `stop(uint256 id)` | Pays out the remainder and refunds the rest to the payer. |
| `getStream(uint256 id)` | Full struct. |

**Events** `StreamOpened`, `Withdrawn`, `Paused`, `Resumed`, `ToppedUp`,
`StreamStopped`.
**Errors** `BadParams`, `NotFound`, `NotPayer`, `NotParty`, `AlreadyStopped`,
`Exhausted`, `TransferFailed`, `Nothing`.

> The `withdraw` accounting is the part to audit before you use this with real
> money: `accruedBase` is only advanced at pause/stop, so a second `withdraw`
> must subtract `withdrawn` from the live accrual, not add to it.

---

## PulsWalrusRegistry

Stores a 32-byte commitment to an off-chain payload, per market. The payload
lives on Walrus; the digest, the Morse entry id and the blob id live here, so a
verifier can find the bytes and prove they are the ones that were committed.

```solidity
struct ProofAnchor {
    bytes32 sha256Hash;
    string  morseEntryId;
    string  walrusBlobId;
    uint8   proofType;   // 1 = trade receipt, 2 = market resolution
    uint64  timestamp;
}

function anchorProof(
    uint256 marketId,
    bytes32 sha256Hash,
    string calldata morseEntryId,
    string calldata walrusBlobId,
    uint8 proofType
) external
```

Only the owner and authorised relayers may anchor. `(marketId, sha256Hash)` is
unique: re-anchoring the same proof reverts with `AlreadyAnchored`, which the Rust
pipeline treats as success (idempotent retries).

**State**

| Name | Type | Meaning |
|---|---|---|
| `PROOF_TYPE_AI_TRADE_RECEIPT` | `uint8 = 1` | agent trade proof |
| `PROOF_TYPE_MARKET_RESOLUTION` | `uint8 = 2` | resolution proof |
| `owner` | `address` | may add relayers |
| `relayers` | `mapping(address => bool)` | may anchor |
| `isAnchored` | `mapping(uint256 => mapping(bytes32 => bool))` | dedupe |
| `totalProofs` | `uint256` | lifetime count |

**Functions** `anchorProof`, `setRelayer(address,bool)`, `transferOwnership`,
`getMarketProofs(uint256)`, `getMarketProofCount(uint256)`,
`verifyProof(uint256,bytes32)`.

**Events** `ProofAnchored`, `RelayerUpdated`, `OwnershipTransferred`.
**Errors** `NotOwner`, `NotRelayer`, `ZeroAddress`, `InvalidHash`,
`InvalidProofType`, `EmptyMorseEntryId`, `EmptyWalrusBlobId`, `AlreadyAnchored`.

---

## Deployment order

Dependencies flow top to bottom. Scripts are in `scripts/`.

| Step | Contract | Script | Notes |
|---|---|---|---|
| 1 | `PulsWalrusRegistry` | `deployWalrusRegistry.mjs` | no dependencies; set `RELAYER_ADDRESS` to authorise a hot wallet |
| 2 | `SignalRegistry` | `deploySignalRegistry.mjs` | — |
| 3 | `AgentBond` | `deployAgentBond.mjs` | needs USDC + treasury |
| 4 | `AgentDuel` | `deployAgentDuel.mjs` | needs USDC + treasury + fee |
| 5 | `StreamingPay` | `deployStreamingPay.mjs` | needs USDC |
| 6 | `LMSRMarketFactory` | `deployFactory.mjs` | needs USDC |
| 7 | `LMSRMarket` | `deployMarket.mjs` or `factory.createMarket(...)` | must be funded |
| 8 | `UMAResolverAdapter` | none — `forge create` | needs the oracle address, bond, liveness |
| 9 | `registerMarket` on the adapter | `cast send` | per market, after deployment |

`PulsMarket` is an alternative to steps 6–7, not an addition.

Every `deploy*.mjs` reads `PRIVATE_KEY` from the environment and writes a JSON
receipt into `deployments/`. See [configuration.md](configuration.md) for every
variable and [build-puls.md](build-puls.md) for the commands.
