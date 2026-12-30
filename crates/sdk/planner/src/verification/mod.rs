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

use intents_spec::Address;

use crate::shielded::ShieldedSpend;
use intents_render::{MessagePart, OwnAccounts};

mod chained;
mod decode;
mod error;
mod landed_call;
mod message;
mod transaction;

pub use error::VerifyError;
pub use landed_call::{
    render_landed_call, render_review_call, DirectSigners, LandedCall, LandedCallStep, RenderedCall,
};
pub use message::{passed_steps, supplied_instructions, PassedStep};
pub use transaction::verify_transaction;
/// A step's accounts as the verifier reads them: the fee payer, the rent payer, the two indexes,
/// the two versions, then the recipe's accounts, with the nested intent's documents last.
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
    /// The label books that the message prints: the book that each `execute` names.
    pub books: Vec<Address>,
}

/// Where one intent's step is in the transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedIntent {
    /// The position of the `execute` that builds and runs the intent's instructions.
    pub verify: usize,
    /// For a shielded recipe, the spend that the intent requires. `execute` limits the built
    /// instructions to the pool, and the notes inside them are hidden, so only a signer that knows
    /// their plaintext can check them against this.
    pub spend: Option<ShieldedSpend>,
}

/// One step of an `execute`, read in place from its instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DecodedVerify<'t> {
    /// The position of the `execute`.
    position: usize,
    accounts: Vec<crate::AccountMeta>,
    intent: &'t [u8],
    outputs: &'t [u8],
    rent_cap: u64,
    expires_at: u64,
    /// Each stored `execute` that the step names, with its version accounts.
    nested: Vec<intents_spec::Versioned<'t>>,
    /// The instructions of a remote or a shielded recipe, as `IndexedInstructions` over the recipe's
    /// accounts.
    supplied: &'t [u8],
    chained: Vec<chained::ChainedSource<'t>>,
    recipe_accounts: RecipeAccounts,
    book: CallBook,
}

/// The label book that a call names, which every text of the call prints, and the principal whose
/// own book the registry accepts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CallBook {
    book: Option<Address>,
    principal: Option<Address>,
}

/// The accounts of the person who reads a text, such as a signer and the system wallet that it
/// signs for. A text prints the own labels of its call's principal only when the reader holds the
/// principal, so no review prints `my vault` for an account of another party.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reviewer<'r> {
    accounts: &'r [Address],
}

impl<'r> Reviewer<'r> {
    /// A reader for whom a text prints no own label.
    pub const NOBODY: Reviewer<'static> = Reviewer { accounts: &[] };

    pub fn of(accounts: &'r [Address]) -> Self {
        Self { accounts }
    }

    /// The own accounts of `principal`, when the reader holds it.
    fn own(&self, principal: Option<&Address>) -> Option<OwnAccounts> {
        principal.filter(|principal| self.accounts.contains(principal)).copied().and_then(OwnAccounts::of)
    }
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
