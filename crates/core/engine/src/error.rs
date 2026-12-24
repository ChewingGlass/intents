#[cfg(not(target_os = "solana"))]
use core::fmt;

use intents_spec::wire::{Accounts, AppliesChecks, ComputeNodes, Inputs, IntentInputs, Outputs};
use intents_spec::{Index, RecipeKind, SpecError};

/// Why the engine refuses an intent. An index names an entry of the implementation or the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    Spec(SpecError),
    /// The intent names another interface or implementation than the ones given.
    WrongDocument,
    /// The implementation implements another interface, or a later version of this one.
    WrongInterface,
    /// The intent does not hold a value of the input's type.
    BadInput {
        input: Index<IntentInputs>,
    },
    /// An input check of `applies` does not hold.
    AppliesFailed {
        applies: Index<AppliesChecks>,
    },
    /// An optional input is present, and the recipe does not read it.
    UnusedInput {
        input: Index<IntentInputs>,
    },
    /// The interface input is one that a later minor adds after the version that the
    /// implementation implements. The intent states it, or the recipe reads it.
    AddedInput {
        input: Index<IntentInputs>,
    },
    /// The call needs another recipe kind, such as `builder_call` on a static recipe. A remote
    /// recipe has no instructions that the engine can build.
    WrongRecipe {
        expected: RecipeKind,
    },
    /// A builder call holds more than 64 accounts.
    TooManyAccounts,
    /// A private input is not a value of a fixed size, so blanking it would leave its length.
    PrivateInput {
        input: Index<Inputs>,
    },
    /// A builder asked for a payer as an account. A builder names the rent payer only with the
    /// placeholder.
    PayerAccount,
    /// The account's owner is not the program that the implementation names.
    WrongOwner {
        account: Index<Accounts>,
    },
    /// The account's data ends before the bytes that the implementation reads.
    ShortData {
        account: Index<Accounts>,
    },
    /// The caller does not hold the data of an account that the implementation reads. `resolve` returns
    /// these accounts, so this error means that the caller did not supply them.
    MissingData {
        account: Index<Accounts>,
    },
    /// A PDA has more than 16 seeds or a seed over 32 bytes, or no bump gives an address.
    BadSeeds {
        account: Index<Accounts>,
    },
    /// A name's address does not derive: its seeds break a limit, or read an account.
    BadName,
    /// The implementation declares no stated signers, or the address at a position does not derive.
    BadStatedSigner,
    /// The caller stated more bytes to the builder than a builder call holds.
    LongBuilderStated,
    /// A landed call holds fewer accounts than the implementation's table.
    ShortLandedAccounts,
    /// `instructions` runs only after `resolve` returns `Complete`.
    NotResolved,
    /// The address of the account is not resolved yet.
    Unresolved {
        account: Index<Accounts>,
    },
    /// The output has no account that the implementation binds it to.
    UnboundOutput {
        output: Index<Outputs>,
    },
    /// A builder returned another address for an output that the implementation binds.
    WrongOutput {
        output: Index<Outputs>,
    },
    /// The value has no form in the encoding, such as an optional input outside `borsh`.
    BadEncoding,
    /// A postcondition names a value of another type, an absent input, or an output that the
    /// builder did not write.
    BadCondition,
    /// The recipe does not fit the interface. A read interface takes a static read, a builder, or
    /// an endpoint that returns outputs, and only a read interface takes the first or the last.
    ReadRecipe,
    /// A computed field reads an account that does not exist.
    AbsentAccount {
        account: Index<Accounts>,
    },
    /// A landed output's value does not fit its type.
    LandedOverflow,
    /// A computed output does not evaluate: a value of the wrong kind, an overflow, a division by
    /// zero, or an account that is not the Rent sysvar.
    Compute,
    /// An `ensure` node's condition, the computed node `condition`, is zero.
    EnsureFailed {
        condition: Index<ComputeNodes>,
    },
}

impl From<SpecError> for EngineError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spec(error) => write!(f, "{error}"),
            Self::WrongDocument => f.write_str("the intent names other documents"),
            Self::WrongInterface => f.write_str("the implementation does not implement this interface version"),
            Self::BadInput { input } => write!(f, "input {input} does not hold a value of its type"),
            Self::PrivateInput { input } => {
                write!(
                    f,
                    "input {input} stays off the chain and has no fixed size, so blanking it would leave its length"
                )
            }
            Self::AppliesFailed { applies } => write!(f, "applies check {applies} does not hold"),
            Self::UnusedInput { input } => write!(f, "input {input} is present, and the recipe does not read it"),
            Self::AddedInput { input } => {
                write!(f, "input {input} comes after the inputs of the interface version that the recipe implements")
            }
            Self::WrongRecipe { expected } => write!(f, "the call needs a {} recipe", expected.name()),
            Self::TooManyAccounts => f.write_str("the builder call holds more than 64 accounts"),
            Self::PayerAccount => f.write_str("a builder asked for a payer as an account"),
            Self::WrongOwner { account } => write!(f, "account {account} has another owner"),
            Self::ShortData { account } => write!(f, "the data of account {account} is too short"),
            Self::MissingData { account } => write!(f, "the data of account {account} is not loaded"),
            Self::BadSeeds { account } => write!(f, "the seeds of account {account} give no address"),
            Self::LongBuilderStated => f.write_str("the bytes stated to the builder are over 32"),
            Self::ShortLandedAccounts => f.write_str("the landed call holds fewer accounts than the implementation"),
            Self::NotResolved => f.write_str("the recipe is not resolved"),
            Self::BadName => f.write_str("a name's address does not derive"),
            Self::BadStatedSigner => f.write_str("the stated intent's signer has no declared address"),
            Self::Unresolved { account } => write!(f, "account {account} is not resolved"),
            Self::UnboundOutput { output } => write!(f, "output {output} has no account"),
            Self::WrongOutput { output } => {
                write!(f, "output {output} is not the account that the implementation binds")
            }
            Self::BadEncoding => f.write_str("the value has no form in this encoding"),
            Self::BadCondition => f.write_str("a postcondition names a value that it cannot read"),
            Self::ReadRecipe => {
                f.write_str("the recipe does not fit the interface: only a read interface takes a read")
            }
            Self::AbsentAccount { account } => write!(f, "account {account} does not exist"),
            Self::LandedOverflow => f.write_str("a landed output's value does not fit its type"),
            Self::Compute => f.write_str("a computed output does not evaluate"),
            Self::EnsureFailed { condition } => {
                write!(f, "the condition of an ensure, computed node {condition}, does not hold")
            }
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl core::error::Error for EngineError {}
