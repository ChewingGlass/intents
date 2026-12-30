//! The intents service: the planner and the verifier over a cached view of the chain, behind a
//! JSON API. Every document comes from the registry on the chain.
//!
//! | Route | Body | Returns |
//! | :-- | :-- | :-- |
//! | `GET /health` | | `ok` once the service has listed the registry, and `503 registryLoading` before |
//! | `GET /metrics` | | Request, RPC, and cache counters, in the Prometheus text format |
//! | `GET /v1/registry` | | The config, the scope defaults, and every organization, interface, and implementation, without documents |
//! | `GET /v1/organizations` | | Every organization |
//! | `GET /v1/organizations/{name}` | | What one organization publishes, whether the scope defaults allow it, and its profile |
//! | `GET /v1/interfaces`, `GET /v1/implementations`, `GET /v1/circuits` | | Every index of that kind |
//! | `GET /v1/{kind}/{organization}/{name}` | | One index: its head, versions, and authorities |
//! | `GET /v1/{kind}/{organization}/{name}/versions/{version}` | | One version, with its document as definition JSON |
//! | `GET /v1/interfaces/{organization}/{name}/implementations` | | The implementations of the interface |
//! | `POST /v1/interfaces/{organization}/{name}/versions/{version}/matches` | `{ inputs, payers, all }` | `implementationsFor` |
//! | `POST /v1/intents` | A plan request | `{ progress, steps, next, transactions, pendingUntil }`, and the RPC calls |
//! | `POST /v1/intents/continue` | `{ progress, signatures? }` | The same, for the next step (`DESIGN.md`, 4.19) |
//! | `POST /v1/prepare` | A plan request | The plan of a request of one step, and the RPC calls that it made |
//! | `POST /v1/verify` | `{ message, expected, reviewer? }` or `{ transaction, expected, reviewer? }`, of any version | What the message proves to its signer. `reviewer` names the signer's accounts, whose own labels the text prints |
//! | `POST /v1/read` | `{ interface, implementation, inputs }` | The outputs of a read interface, and the RPC calls that it made |
//! | `POST /v1/reads` | `{ reads: [{ interface, implementation?, inputs }] }` | Each read's answer or error, in order, and the RPC calls of the batch |
//! | `POST /v1/landed` | `{ signature, plan }` | The measured outputs of each intent of the plan, or `notFoundYet` (`DESIGN.md`, 4.1) |
//! | `/v1/intents/prover/*` | The Privacy Rings prover's API | The answer of the service's prover (`--prover`) |
//! | `GET /v1/labels/{organization}/{name}` | | An organization's labels list, which suggests input values |
//! | `GET /v1/labels/book/{owner}` | | A user's book, whose labels the user's messages print (`DESIGN.md`, 4.5) |
//! | `POST /v1/vector-wallets/create`, `/setup`, `/discover`, `/prepare`, `/cancel`, `/submit`, `/relay` | See `vectors` | Vector accounts: the create transaction, the text to sign, the signed transaction, and a relay that new keys co-sign |
//! | `GET /v1/wallets/{vault}/history?before=&limit=` | | The vault's landed transactions, newest first, each intent with the text that its owner signed |
//! | `POST /v1/endpoints/orca/whirlpools/route` | A remote read's request with `inputs: { sell, buy, amount }` | The Whirlpool that pays the most for the amount, as `orca.whirlpools.swap.route` reads it |
//! | `POST /v1/endpoints/orca/whirlpools/quote` | A remote read's request with `inputs: { sell, buy, amount, pool, slippageBps }` | The minimum that the pool pays for the amount, as `orca.whirlpools.swap.quote` reads it |
//!
//! The service holds no signing key. A relayed Vector transaction asks the configured Kora relay to sign it.
//! A shielded step answers `build`, and the caller's wallet builds the spend. With `--allow-tamper`, `start`, `continue`, and
//! `prepare` take `x-intents-tamper: 1`, for the playground.
//!
//! Every request has bounds that no caller can raise (`DESIGN.md`, 4.4):
//!
//! - Each API route runs within an RPC budget that its route declares. Shared middleware enforces the budget.
//! - The router answers `503` past [`MAX_CONCURRENT_REQUESTS`], and `504` past [`REQUEST_TIMEOUT`].
//! - A request cannot add to the state that outlives it: only the start-up read holds the
//!   cache's [`intents_chain::Follower`], and the cache's own sets have fixed capacities.

mod controllers;
mod error;
mod error_text;
mod failed_program;
mod http;
mod metrics;
mod program_errors;
mod refusal_text;
mod registry_errors;
pub mod requests;
mod services;
mod stake_errors;
mod state;
#[cfg(test)]
mod tests;
mod token_errors;
#[cfg(test)]
mod typescript;

pub use error::{ErrorCode, ServiceError};
pub use history::LandedHistory;
pub use http::{router, MAX_CONCURRENT_REQUESTS, REQUEST_TIMEOUT};
pub use listing::RegistryListing;
pub use metrics::Metrics;
pub use orca_route::OrcaPools;
pub use state::Service;

use std::sync::Arc;
type Shared = axum::extract::State<Arc<Service>>;

#[cfg(test)]
use http::with_limits;

use services::{
    amounts, describe, destinations, implementations, intents, labels, landed, nested, orca_route, organizations,
    planning, read, read_batch, registry, resources, shielded, stated_intents, stored_executes, unmet,
};
pub use services::{builder_program, history, kora, listing, profiles, prover, vectors, verified_builds, warm};
