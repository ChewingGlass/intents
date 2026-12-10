//! The SDP intents service: the planner and the verifier over a cached view of the chain, behind a
//! JSON API. Every document comes from the registry on the chain.
//!
//! | Route | Body | Returns |
//! | :-- | :-- | :-- |
//! | `GET /health` | | `ok` once the service has listed the registry, and `503 registryLoading` before |
//! | `GET /metrics` | | Request, RPC, and cache counters, in the Prometheus text format |
//! | `GET /v1/registry` | | Every organization, interface, and implementation, without documents |
//! | `GET /v1/organizations` | | Every organization |
//! | `GET /v1/interfaces`, `GET /v1/implementations`, `GET /v1/circuits` | | Every index of that kind |
//! | `GET /v1/{kind}/{organization}/{name}` | | One index: its head, versions, and authorities |
//! | `GET /v1/{kind}/{organization}/{name}/versions/{version}` | | One version, with its document as definition JSON |
//! | `GET /v1/interfaces/{organization}/{name}/implementations` | | The implementations of the interface |
//! | `POST /v1/interfaces/{organization}/{name}/versions/{version}/matches` | `{ inputs, payers, all }` | `implementationsFor` |
//! | `POST /v1/intents` | A plan request with an optional `wallet: { address, type }` and `execution` | `{ progress, steps, next, transactions, pendingUntil }`, and the RPC calls |
//! | `POST /v1/intents/continue` | `{ progress, signatures? }` | The same, for the next step (`DESIGN.md`, 4.19) |
//! | `POST /v1/prepare` | A plan request | The plan of a request of one step, and the RPC calls that it made |
//! | `POST /v1/verify` | `{ message, expected }` or `{ transaction, expected }`, of any version | What the message proves to its signer |
//! | `POST /v1/read` | `{ interface, implementation, inputs }` | The outputs of a read interface, and the RPC calls that it made |
//! | `POST /v1/reads` | `{ reads: [{ interface, implementation?, inputs }] }` | Each read's answer or error, in order, and the RPC calls of the batch |
//! | `POST /v1/landed` | `{ signature, plan }` | The landed outputs of each intent of the plan, or `notFoundYet` (`DESIGN.md`, 4.1) |
//! | `/v1/intents/prover/*` | The Privacy Rings prover's API | The answer of the service's prover (`--prover`) |
//! | `GET /v1/labels/{organization}/{name}` | | An organization's labels list, which suggests input values |
//! | `GET /v1/labels/book/{owner}` | | A user's book, whose labels the user's messages print (`DESIGN.md`, 4.5) |
//! | `GET /v1/bunkers/{bunker}?vault=` | | The bunker's owner and create key, the vault of the index, its book, and its nonces |
//! | `GET /v1/owners/{owner}/bunkers?kind=` | | The bunkers that the owner's key account lists and that still name the owner |
//! | `GET /v1/wallets/{vault}/history?before=&limit=` | | The vault's landed transactions, newest first, each intent with the text that its owner signed |
//! | `POST /v1/wallets/{vault}/settings` | `kind: prepare` or `submit` | Owner-signed maximum message lifetime |
//! | `POST /v1/wallets/{vault}/cancel` | `kind: prepare` or `submit` | Owner-signed cancel of every unsent text, or of one lane's |
//! | `POST /v1/wallets` | `{ type: "bunker", createKey, owner, execution?, payers?, signature?, messageBytes?, createKeySignature? }` | The open text, the open's transaction, or the relay's signature of the open |
//! | `POST /v1/owner-keys` | `{ ownerKind: 1, owner, publicKey }` | `{ owner, keyAccount, signature }` of the key account that Kora registered or continued. `signature` is `null` when the account was complete, and a 409 `ownerKeyDiffers` refuses an account with another key |
//! | `POST /v1/endpoints/orca/whirlpools/route` | A remote read's request with `inputs: { sell, buy, amount }` | The Whirlpool that pays the most for the amount, as `orca.whirlpools.swap.route` reads it |
//! | `POST /v1/endpoints/orca/whirlpools/quote` | A remote read's request with `inputs: { sell, buy, amount, pool, slippageBps }` | The minimum that the pool pays for the amount, as `orca.whirlpools.swap.quote` reads it |
//! | `/v1/bunker/private/*` | A bunker owner's private spends, with the `private-bunker` feature | See `private_bunker` |
//!
//! The service holds no signing key. Relay execution asks the configured relay to sign and submits the transaction.
//! A shielded step answers `build`, and the caller's wallet builds the spend. With `--allow-tamper`, `start`, `continue`, and
//! `prepare` take `x-sdp-tamper: 1`, for the playground.
//!
//! Every request has bounds that no caller can raise (`DESIGN.md`, 4.4):
//!
//! - Each API route runs within an RPC budget that its route declares. Shared middleware enforces the budget.
//! - The router answers `503` past [`MAX_CONCURRENT_REQUESTS`], and `504` past [`REQUEST_TIMEOUT`].
//! - A request cannot add to the state that outlives it: only the start-up read holds the
//!   cache's [`sdp_intents_chain::Follower`], and the cache's own sets have fixed capacities.

mod controllers;
mod error;
mod http;
mod metrics;
mod registry_errors;
pub mod requests;
mod services;
mod state;
#[cfg(test)]
mod tests;
mod token_errors;

pub use error::ServiceError;
pub use history::LandedHistory;
pub use http::{router, MAX_CONCURRENT_REQUESTS, REQUEST_TIMEOUT};
pub use listing::RegistryListing;
pub use metrics::Metrics;
pub use orca_route::OrcaPools;
pub use state::Service;
pub use wallets::BunkerVaults;

use std::sync::Arc;
type Shared = axum::extract::State<Arc<Service>>;

#[cfg(test)]
use http::with_limits;

#[cfg(feature = "private-bunker")]
pub use services::private_bunker;
use services::{
    amounts, bunker, describe, implementations, intent_checks, intents, labels, landed, nested, orca_route,
    owner_signature, planning, read, read_batch, registry, resources, shielded, stated_intents, wallets, witnesses,
};
pub use services::{history, kora, listing, prover, warm};
