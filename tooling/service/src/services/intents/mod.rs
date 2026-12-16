//! Intent execution, chain outcomes, and client-held progress.
mod entry;
mod execution;
mod landed;
mod outcomes;
mod planning;
pub(crate) mod progress;
pub(super) mod receipt;
mod response;
#[cfg(test)]
mod tests;
mod versions;

use crate::requests::plan::PlanRequest;
use intents_chain::Confirmed;
use intents_planner::RemoteAnswer;
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) use entry::{resume, start};
use execution::advance;
use outcomes::{in_flight, record_signatures};
use planning::{plan_intent, plan_target};
#[cfg(test)]
use response::iso_time;
use response::{answer, build, check_after, done, landing_wait, sign, sign_step};
use versions::{deprecation_warnings, pins};

/// The name of the one step of a request.
pub const ONLY_STEP: &str = "1";

/// What one call adds to the request.
struct Advance {
    signatures: Vec<String>,
    built: Option<Built>,
    tamper: bool,
}

/// A shielded spend that the caller's wallet built: its pool instructions, which the planner checks
/// as a remote recipe's.
struct Built {
    answer: RemoteAnswer,
}

/// The names of the request's steps, the position of the first step that is not done, and the last
/// step that its transaction packs.
struct StepList<'n> {
    names: &'n [String],
    current: usize,
    through: usize,
}

struct Outcomes(BTreeMap<String, MatchedTransaction>);

struct MatchedTransaction {
    status: Confirmed,
    answer: Value,
}

enum Flight {
    /// Nothing is planned.
    Idle,
    /// Planned and unexpired, with no signature known: the caller gets the same step again.
    Pending(Value),
    /// Signed and unexpired: the caller waits until it lands or expires.
    Landing(Value),
    /// An expired attempt has no conclusive history.
    Unknown(Value),
    /// A matching transaction failed.
    Gone,
}

/// What one plan of a request is: its plan request, and the steps that the plan packs.
struct PlanTarget<'n> {
    request: PlanRequest,
    names: &'n [String],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IndexKind {
    Interface,
    Implementation,
}

/// An exact version, such as `chewing.glass/privacyRings.private.shield@1.0.0`, and the index's
/// deprecation.
struct Pin {
    id: String,
    deprecation: Option<intents_registry_client::Deprecation>,
}
