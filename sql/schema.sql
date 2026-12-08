-- ============================================================================
--  puls-primitives — reference schema (PostgreSQL 15+)
-- ============================================================================
--  The chain is the source of truth for money. This schema is the read model:
--  it indexes what happened, keeps the off-chain context the chain cannot hold,
--  and mirrors the Walrus proof anchors so a UI can render proofs without
--  scanning every block.
--
--  Apply:   createdb puls && psql puls -f sql/schema.sql
--
--  Conventions:
--   * USDC amounts are NUMERIC(20,6) — 6 decimals, never floats.
--   * Addresses and hashes are stored lowercase hex strings, untyped, because
--     different tools hand you different checksums.
--   * Every table that mirrors a chain event keeps the tx hash AND a unique
--     constraint on it, so replays are idempotent.
-- ============================================================================

create extension if not exists pgcrypto;   -- gen_random_uuid()

-- ── Wallets ─────────────────────────────────────────────────────────────────
-- Circle MPC wallets are identified by Circle's wallet id, not by a private key
-- we hold. `user_id` is whatever your auth layer calls a user.
create table if not exists wallets (
  user_id      text primary key,
  wallet_id    text not null,
  provider     text not null default 'circle',
  address      text,
  created_at   timestamptz not null default now()
);

create index if not exists wallets_address_idx on wallets (address);

-- ── Markets ─────────────────────────────────────────────────────────────────
create table if not exists deployed_markets (
  slug             text primary key,
  contract_address text not null,
  question         text not null,
  deadline         bigint not null,          -- unix seconds, as in the contract
  b                numeric(20,6),            -- LMSR liquidity parameter
  resolved         boolean not null default false,
  outcome          boolean,
  archived         boolean not null default false,
  created_at       timestamptz not null default now()
);

create index if not exists deployed_markets_deadline_idx
  on deployed_markets (deadline) where not resolved and not archived;

-- ── Trades ──────────────────────────────────────────────────────────────────
-- `state` models the UI lifecycle, not the chain: a trade is INITIATED before
-- the wallet signs, COMPLETE after the receipt confirms, FAILED otherwise.
create table if not exists trades (
  id           uuid primary key default gen_random_uuid(),
  user_id      text not null,
  market_slug  text,                          -- slug in this table, not an FK: markets can be archived
  side         text not null check (side in ('YES', 'NO')),
  usdc_amount  numeric(20,6) not null check (usdc_amount > 0),
  shares       numeric(20,6),
  entry_price  numeric(10,6),
  state        text not null default 'INITIATED'
               check (state in ('INITIATED', 'SUBMITTED', 'COMPLETE', 'FAILED')),
  tx_hash      text unique,
  error        text,
  created_at   timestamptz not null default now(),
  confirmed_at timestamptz
);

create index if not exists trades_user_idx    on trades (user_id, created_at desc);
create index if not exists trades_market_idx  on trades (market_slug, created_at desc);
create index if not exists trades_state_idx   on trades (state) where state <> 'COMPLETE';

-- ── Walrus / Morse proofs ───────────────────────────────────────────────────
-- Mirrors PulsWalrusRegistry.ProofAnchor. `sha256_hash` is unique per proof
-- because the hash *is* the anchor's identity; a replayed upload is a no-op.
create table if not exists market_proofs (
  id               uuid primary key default gen_random_uuid(),
  market_id        bigint not null,
  proof_type       smallint not null check (proof_type in (1, 2)),  -- 1 trade receipt, 2 resolution
  sha256_hash      text not null unique check (sha256_hash ~ '^0x[0-9a-f]{64}$'),
  morse_entry_id   text not null,
  walrus_blob_id   text not null,
  payload_bytes    integer,
  payload          jsonb,                    -- the exact bytes that were hashed
  anchor_tx        text unique,
  anchor_block     bigint,
  relayer          text,
  created_at       timestamptz not null default now()
);

create index if not exists market_proofs_market_idx
  on market_proofs (market_id, created_at desc);
create index if not exists market_proofs_blob_idx on market_proofs (walrus_blob_id);
create index if not exists market_proofs_unanchored_idx
  on market_proofs (created_at) where anchor_tx is null;

-- ── x402 nanopayments ───────────────────────────────────────────────────────
-- One row per settled Circle Gateway payment. `endpoint` doubles as the
-- purpose tag: 'signal_read', 'copy_fee', 'alpha_unlock', 'walrus_proof', …
create table if not exists x402_payments (
  id          uuid primary key default gen_random_uuid(),
  endpoint    text not null,
  payer       text,
  pay_to      text,
  amount_usdc numeric(20,6) not null check (amount_usdc > 0),
  network     text,
  gateway_tx  text unique,
  raw         jsonb,
  created_at  timestamptz not null default now()
);

create index if not exists x402_payments_created_idx on x402_payments (created_at desc);
create index if not exists x402_payments_pay_to_idx  on x402_payments (pay_to);
create index if not exists x402_payments_endpoint_idx on x402_payments (endpoint, created_at desc);

-- ── Creator signals ─────────────────────────────────────────────────────────
-- A signal is an on-chain attested opinion (SignalRegistry.sol) with an
-- off-chain thesis. The content hash is what gets attested; the body stays here.
create table if not exists creator_signals (
  id              uuid primary key default gen_random_uuid(),
  creator_user_id text not null,
  title           text not null,
  market_slug     text,
  stance          text not null default 'YES' check (stance in ('YES', 'NO')),
  confidence      numeric(4,3) not null default 0.600 check (confidence between 0 and 1),
  edge_bps        integer not null default 0,
  horizon         text,
  teaser          text,
  thesis          text not null,
  price_usdc      numeric(20,6) not null default 0.001,
  status          text not null default 'draft'
                  check (status in ('draft', 'published', 'archived')),
  content_hash    text,
  onchain_tx      text,
  published_at    timestamptz,
  views           integer not null default 0,
  unlocks_count   integer not null default 0,
  revenue_usdc    numeric(20,6) not null default 0,
  created_at      timestamptz not null default now(),
  updated_at      timestamptz not null default now()
);

create index if not exists creator_signals_creator_idx
  on creator_signals (creator_user_id, status, updated_at desc);

create table if not exists signal_unlocks (
  id           uuid primary key default gen_random_uuid(),
  user_id      text not null,
  signal_id    uuid not null references creator_signals (id) on delete cascade,
  status       text not null default 'pending' check (status in ('pending', 'confirmed')),
  amount_usdc  numeric(20,6),
  tx_id        text,
  created_at   timestamptz not null default now(),
  confirmed_at timestamptz,
  unique (user_id, signal_id)
);

-- ── Agent reputation ────────────────────────────────────────────────────────
-- Mirrors ERC-8004 feedback: a score per (rater, target, reference). Scores are
-- computed in `puls_agent_core::reputation`, stored here for aggregation, and
-- optionally written on-chain.
create table if not exists agent_reputation (
  id          uuid primary key default gen_random_uuid(),
  rater_key   text not null,
  target_key  text not null,
  ref_type    text not null check (ref_type in ('duel', 'signal', 'trade')),
  ref_id      text not null,
  score       smallint not null check (score between 0 and 100),
  comment     text,
  tx_hash     text unique,
  created_at  timestamptz not null default now(),
  unique (rater_key, target_key, ref_id)
);

create index if not exists agent_reputation_target_idx on agent_reputation (target_key);

-- ── Streaming payments ──────────────────────────────────────────────────────
-- Off-chain bookkeeping for StreamingPay.sol sessions: the contract holds the
-- USDC, this table explains what it was for.
create table if not exists streaming_sessions (
  id               uuid primary key default gen_random_uuid(),
  session_id       text unique,               -- on-chain session id
  payer            text not null,
  payee            text not null,
  service          text,
  rate_per_second  numeric(20,6) not null,
  started_at       timestamptz not null default now(),
  ended_at         timestamptz,
  seconds          integer,
  total_usdc       numeric(20,6),
  open_tx          text,
  close_tx         text
);

create index if not exists streaming_sessions_open_idx
  on streaming_sessions (started_at desc) where ended_at is null;

-- ── Read helpers ────────────────────────────────────────────────────────────
-- One query instead of paginating the chain from the API layer.

create or replace view v_protocol_stats as
select
  count(*)                                       as trade_count,
  coalesce(sum(t.usdc_amount), 0)                as volume_usdc,
  count(*) filter (where t.user_id like 'agent_%') as agent_trades,
  coalesce(sum(t.usdc_amount) filter (where t.user_id like 'agent_%'), 0) as agent_volume,
  count(distinct t.user_id)                      as traders,
  (select count(*) from deployed_markets where not archived)            as market_count,
  (select count(*) from market_proofs)                                  as proof_count,
  (select coalesce(sum(amount_usdc), 0) from x402_payments)             as x402_volume
from trades t
where t.state = 'COMPLETE';

create or replace view v_agent_reputation as
select
  target_key,
  count(*)          as ratings,
  round(avg(score), 2) as avg_score,
  max(created_at)   as last_rated_at
from agent_reputation
group by target_key;

create or replace view v_market_proofs as
select
  p.market_id,
  p.proof_type,
  p.sha256_hash,
  p.walrus_blob_id,
  p.morse_entry_id,
  p.anchor_tx,
  p.payload_bytes,
  p.created_at
from market_proofs p
order by p.created_at desc;
