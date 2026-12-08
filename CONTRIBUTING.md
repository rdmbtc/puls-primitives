# Contributing

This repo exists so other people can build a prediction market and an agent
economy on Arc without re-deriving the hard parts. Contributions that make that
easier are welcome.

## What is most useful

- **Bugs in the contracts.** A wrong payout, a broken refund path, a resolution
  edge case. Include a failing test that reproduces it.
- **Missing tests.** Especially around `resolve`, `claim`, `emergencyRedeem`,
  slippage guards and the bond/duel accounting.
- **Docs that are wrong.** If a command in `docs/` does not work on a clean
  machine, that is a bug. Say which step, and what you saw instead.
- **Cross-client parity.** The Rust helpers in `rust/puls-agent-core` are ports
  of JavaScript originals. If a number disagrees between the two, the port is
  the bug.
- **Integration notes.** If you wired these into a different agent framework,
  wallet stack, or chain, a short note in `docs/` is genuinely valuable.

## What is out of scope

- A frontend, an AI model, an indexer with auth — build your own, this repo
  stays a primitives library.
- Tokenomics. USDC is the unit of account by design.
- Changing deployed contract interfaces. Add new functions; do not break
  existing ABIs.

## Workflow

```bash
git submodule update --init --recursive
npm install
forge test                 # Solidity
cd rust && cargo test      # Rust
```

Both suites must pass before you open a PR. No network, no faucet, no keys are
required for either — keep it that way.

### Solidity

- Format with `forge fmt`.
- New behaviour needs a test in `test/`. Mirror the style of the existing files:
  `test_` prefix, explicit assertions, no console noise.
- Prefer custom errors over requires in new code, but do not rewrite existing
  contracts for style alone — a diff that touches every line cannot be reviewed.
- USDC has 6 decimals. Write amounts with a named constant, not a bare number.

### Rust

- `cargo fmt` and `cargo clippy --all-targets -- -D warnings`.
- Keep `puls-agent-core` free of I/O. If a function needs the network or the
  clock, it belongs in `morse-walrus` or in your application.
- Public items need doc comments; the crate is `#![warn(missing_docs)]`.
- Tests must not hit the network. Mock the `MorseRunner` and `ProofAnchorer`
  traits, as `service.rs` does.

## Secrets

Never commit `.env`, a private key, a seed phrase, or a provider URL containing
an API key. `.env.example` holds placeholders only; add new variables there when
you add configuration. If you find a leaked secret in history, report it
privately (see `SECURITY.md`) rather than opening a public issue.

## Commits and PRs

- One logical change per commit; imperative subject line
  (`fix: correct sell accounting when both sides outstanding`).
- In the PR description, say what failed before and how to verify the fix.
- Addresses of testnet deployments are welcome in `deployments/`; keep the file
  names the deploy scripts already use.

## Licence

By contributing you agree your work is licensed under the MIT licence in
`LICENSE`.
