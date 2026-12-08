//! # puls-agent-core
//!
//! The math an autonomous prediction-market agent needs, extracted from the
//! [Puls](https://pulsmarket.tech) production backend so anyone can rebuild it
//! on [Arc](https://arc.network).
//!
//! Every module is pure: it takes a JSON value in and returns a JSON value out,
//! with no I/O, no clock and no network. That makes the exact same code usable
//! from an HTTP handler, a worker loop, a CLI or a WASM client.
//!
//! | Module | What it decides | Production source |
//! |---|---|---|
//! | [`kelly`] | How much USDC to bet from confidence + market price | `lib/kelly.js` |
//! | [`payments`] | Splits a gross USDC amount into creator/platform/net | `lib/payments.js` |
//! | [`streaming`] | Whether an agent opens or keeps a pay-per-second stream | `lib/streaming_agent.js` |
//! | [`bazaar`] | Which paid dataset to buy before trading (cost-benefit routing) | `lib/bazaar.js` |
//! | [`reputation`] | ERC-8004 reputation score for a duel/signal outcome | `lib/agent_reputation.js` |
//! | [`chat`] | Resolves an agent message against a market or signal | `lib/agent_chat_helpers.js` |
//!
//! ```no_run
//! use serde_json::json;
//!
//! let plan = puls_agent_core::kelly::compute_kelly_size(json!({
//!     "confidence": 0.74,
//!     "marketPrice": 0.52,
//!     "side": "YES",
//!     "bankrollUsdc": 25.0,
//! }))
//! .unwrap();
//!
//! println!("{}", plan["reason"].as_str().unwrap_or_default());
//! ```
//!
//! Numbers round exactly like the JavaScript originals (half-up, `-0` and
//! `NaN` handled), so a Rust backend and a JS frontend always agree on the
//! USDC amount that gets signed.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc(html_root_url = "https://docs.rs/puls-agent-core")]

pub mod bazaar;
pub mod chat;
pub mod js;
pub mod kelly;
pub mod payments;
pub mod reputation;
pub mod streaming;
