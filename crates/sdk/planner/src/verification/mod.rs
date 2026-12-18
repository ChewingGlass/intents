//! Verifies a transaction offchain, as a signer does before it signs. It renders the plan message
//! from what the transaction proves, finds each intent's segment, and lists every instruction that no
//! segment holds. A signer compares the message with the one it signs, and shows each listed
//! instruction as it is.
//!
//! It reads each intent from its step of `execute`: the intent, the outputs, the payers and the
//! rent cap. `execute` refuses values that differ from what it derives, so a transaction that lands
//! holds what the verifier read. It reads the documents from the registry's
//! version accounts, never from the service. Like the planner, it does no IO: each call returns the
//! accounts that it needs next, or the result.

use core::ops::Range;

use intents_spec::invocation::verify_args::NestedView;
use intents_spec::Address;

use crate::shielded::ShieldedSpend;
use intents_render::MessagePart;

mod decode;
mod error;
mod landed_call;
mod message;
mod movement;
mod transaction;

pub use error::VerifyError;
pub use landed_call::{
    render_landed_call, render_legacy_landed_call, render_review_call, CallAuthorization, LandedCall, LandedCallStep,
    RenderedCall, LEGACY_REGISTRY_CALLS,
};
pub use message::{passed_steps, PassedOutputIntent, PassedStep};
pub use movement::{MovementDirection, ReviewedMovement};
pub use transaction::{verify_transaction, verify_transaction_labeled, verify_transaction_labeled_with_fee};
/// A step's accounts as the verifier reads them: the fee payer, the rent payer, the two indexes,
/// the two versions, then the recipe's accounts, with the nested intents' accounts last.
const FEE_PAYER: usize = 0;
const RENT_PAYER: usize = 1;
const INTERFACE_VERSION: usize = 4;
const IMPLEMENTATION_VERSION: usize = 5;
const RECIPE_ACCOUNTS: usize = 6;

/// What the verifier needs next.
#[derive(Debug)]
pub enum VerifyStep {
    /// Fetch these accounts, then call [`verify_transaction`] again.
    Fetch(Vec<Address>),
    Done(Box<VerifiedTransaction>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTransaction {
    /// The plan message as the transaction proves it: the payers, the priority fee, and each step
    /// of `execute`. An intent with no step is not in it, so a plan with one has a message that
    /// differs.
    pub message: String,
    pub intents: Vec<VerifiedIntent>,
    /// The positions of the instructions that no segment holds, other than ComputeBudget
    /// instructions.
    pub unverified: Vec<usize>,
}

/// Where one intent's step is in the transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedIntent {
    pub verify: usize,
    /// The `execute` that builds and runs the intent's instructions.
    pub built: Range<usize>,
    /// The `execute`, which every step of the transaction shares.
    pub segment: Range<usize>,
    /// For a shielded recipe, the spend that the intent requires. `execute` limits the built
    /// instructions to the pool, and the notes inside them are hidden, so only a signer that knows
    /// their plaintext can check them against this.
    pub spend: Option<ShieldedSpend>,
}

/// One step of an `execute`, read in place from its instruction.
struct DecodedVerify<'t> {
    /// The position of the `execute`.
    position: usize,
    accounts: Vec<crate::AccountMeta>,
    intent: &'t [u8],
    outputs: &'t [u8],
    /// The bumps that `execute` derives the implementation's program addresses with.
    bumps: &'t [u8],
    rent_cap: u64,
    expires_at: u64,
    /// The output intents of the intent outputs, whose accounts end the step's accounts.
    nested: NestedView<'t>,
    /// The instructions of a remote or a shielded recipe, as `IndexedInstructions` over the recipe's
    /// accounts.
    supplied: &'t [u8],
    segment: Range<usize>,
    recipe_accounts: RecipeAccounts,
}

/// Where the addresses of the implementation's accounts come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecipeAccounts {
    /// From the chain as it is now, which a signer checks a plan against.
    Derived,
    /// From the instruction of a landed call, whose accounts the registry checked when it ran.
    Landed,
}

/// The accounts that a segment's message still needs, or the message.
enum Part {
    Missing(Vec<Address>),
    Rendered(Box<Rendered>),
}

/// An intent's part of the message, the cluster that its implementation is for, and the spend that
/// a shielded recipe requires.
struct Rendered {
    part: MessagePart,
    cluster: Address,
    shielded: Option<ShieldedPart>,
}

/// The spend that a shielded recipe requires, and the pool that its built instructions call.
struct ShieldedPart {
    spend: ShieldedSpend,
    pool: Address,
}
