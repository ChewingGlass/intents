use core::fmt;

use intents_engine::EngineError;
use intents_render::{base58, RenderError};
use intents_spec::SpecError;

/// A runtime limit that a transaction can break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Accounts,
    Instructions,
    Bytes,
    Signatures,
    /// The accounts that one instruction names.
    InstructionAccounts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    Engine(EngineError),
    Spec(SpecError),
    /// The implementation does not take the intent on this chain state, with its own reason.
    DoesNotApply {
        implementation: String,
        reason: String,
    },
    /// The builder refused the intent, with its code and message.
    Refused {
        code: String,
        message: String,
    },
    /// The builder refused the intent until the person runs `action`.
    RunFirst {
        code: String,
        message: String,
        action: Box<crate::RunFirstAction>,
    },
    /// The simulation failed, with the runtime error and the program logs.
    Simulation {
        error: String,
        logs: Vec<String>,
    },
    /// The builder set no return data, or another program set it.
    NoBuilderResult,
    /// The Clock sysvar holds no Unix time, or the validity window passes the last one.
    BadClock,
    /// The result holds no scratch account, so the staged result cannot be read.
    NoScratch,
    /// The builder asked for accounts in more than 4 rounds.
    TooManyRounds,
    /// The built result is longer than the return data, and the implementation names no result
    /// account, so the build would fail when the step runs.
    ResultTooLarge {
        len: usize,
    },
    /// A remote recipe that returns a whole transaction, which prepare cannot plan yet.
    RemoteRecipe,
    /// The endpoint names this output with another address than the implementation binds, or leaves out
    /// an output that the implementation does not bind.
    RemoteOutput(u8),
    /// A shielded recipe's note is not one owner, a 32-byte asset, and an 8-byte amount.
    ShieldedNote,
    /// The caller's shielded spend calls another program than the recipe's pool, or holds no
    /// instruction.
    ShieldedSpend,
    /// The circuit that a shielded recipe names is not a circuit version of its protocol in the
    /// registry.
    ShieldedCircuit,
    /// A plan holds a shielded intent and another remote or shielded intent.
    ShieldedNotAlone,
    /// A plan holds a `runs: direct` intent and another intent. The direct intent runs outside
    /// `execute`, so it plans alone.
    DirectNotAlone,
    /// A step states an intent, and holds no stored `execute` for it.
    NoNestedCall,
    /// The nested call is not the one that the stated intent or the intent output names.
    NestedCallDiffers,
    /// A stated intent's recipe is not a static or a program recipe that `execute` runs, or the
    /// outer recipe names no account that pays for it.
    StatedRecipe,
    /// The stored `execute` states or holds an intent of its own, such as a vote in another multisig.
    NestedIntent,
    /// The stated intent calls this program, which also runs the stored `execute`. The runtime
    /// refuses that second call.
    StoredExecuteReenters(intents_spec::Address),
    /// The account at a stated intent's version address is not the registry's.
    NotAVersion(intents_spec::Address),
    /// The provider's transaction breaks a rule of `DESIGN.md`, 4.16, which the text names.
    RemoteTransaction(&'static str),
    /// The endpoint answered instructions for a recipe that takes a transaction, or the reverse.
    RemoteAnswerKind,
    /// A replan of a provider's transaction did not consume that transaction, or consumed other
    /// bytes. Its message then proves nothing about the transaction.
    FrozenUnused,
    /// A provider signed for an account that the implementation does not list and the transaction does not
    /// create.
    ProviderSigner(intents_spec::Address),
    /// `next` ran while a simulation has no answer, or `simulated` ran with no simulation asked.
    OutOfOrder,
    /// A postcondition or a payer rule does not hold in the simulation of the final transaction.
    CheckFailed(String),
    /// The implementations of a plan are for different clusters.
    ClustersDiffer,
    /// The signer's book is not a labels list of the registry.
    NotABook(intents_spec::Address),
    /// The book is not the list of the empty name of an account that signs, so its labels could be
    /// another party's.
    NotTheSignersBook(intents_spec::Address),
    /// A signer is no payer and no signer input.
    UnknownSigner(intents_spec::Address),
    /// The input with this name is declared a new account, and it pays or its account exists.
    NotNewAccount(String),
    /// A build names the fee payer as a signer, and the fee payer does not sign the intent.
    PayerSigner(intents_spec::Address),
    /// The result of the final simulation does not hold one account for each that it observes.
    NoAccounts,
    /// The final simulation reports no compute units, so the plan cannot set its budget.
    NoUnits,
    /// A template does not parse. The compiler writes only templates that parse.
    BadTemplate,
    /// Text in the message is not printable ASCII, so a character could look like another.
    UnsafeText,
    /// A text input reads as an own label, such as `my vault`, which a message prints only for the
    /// signer's own accounts.
    OwnLabelText,
    /// The message has no place for an input that reads an output of an earlier step.
    ChainedInputOmitted,
    /// This input reads an output that no earlier intent of the plan increases.
    ChainedSource(u8),
    /// An earlier intent measures this measured output as no increase of a balance and no field.
    NoMeasuredIncrease(u8),
    /// Only `execute` gives an input what an earlier intent adds, and this plan runs without it.
    ChainNotExecuted,
    /// The simulation adds less than the later step accepts.
    ChainedBelowMinimum {
        input: String,
        estimate: u128,
        minimum: u64,
    },
    /// A value names an account that is not resolved, or whose data is not fetched.
    Unresolved,
    /// The account that an `amount` display names is not a mint.
    NotAMint(intents_spec::Address),
    /// The state after a spend that runs with the intents cannot be derived from its legs.
    CannotProject(&'static str),
    /// The plan holds no intent.
    NoIntents,
    /// The recipe built no instructions, so `execute` has nothing to run.
    NoInstructions,
    /// The transaction breaks a runtime limit.
    DoesNotFit {
        limit: Limit,
        used: usize,
        max: usize,
    },
    /// No bump puts a registry address off the curve.
    NoRegistryAddress,
    /// The registry cannot guard the postconditions.
    Guard(intents_guards::GuardError),
    /// A read interface plans no transaction. `Reader` reads it.
    ReadInterface,
    /// `Reader` reads only a read interface.
    NotARead,
    /// A read's builder returned an instruction or a signer.
    ReadBuilt,
    /// The read's output at this index is missing, or is not one value of its type.
    ReadOutput(u8),
    /// The read's outputs hold bytes after the last output.
    ReadTrailing,
    /// A program read runs its builder in a simulation, and no funder pays for it.
    NoFunder,
    /// The version is younger than the declared principal's minimum version age by `seconds_left`.
    VersionTooNew {
        kind: intents_spec::wire::DocumentKind,
        version: intents_spec::wire::SemverV1,
        seconds_left: u64,
    },
    /// The interface range of the implementation resolves to another version than the intent names.
    /// A zero `resolved` is no version.
    InterfaceVersion {
        named: intents_spec::wire::SemverV1,
        resolved: intents_spec::wire::SemverV1,
    },
    /// The builder's last deploy is younger than the minimum builder age by `slots_left`.
    BuilderTooNew {
        program_data: intents_spec::Address,
        slots_left: u64,
    },
    /// The builder's program data account is not an upgradeable loader's program data.
    BuilderDeployment(intents_spec::Address),
    /// This principal's scope has a longer minimum version age than the declared principal's, so
    /// it must be the declared principal.
    MinimumNotDeclared(intents_spec::Address),
}

impl Limit {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Accounts | Self::InstructionAccounts => "accounts",
            Self::Instructions => "instructions",
            Self::Bytes => "bytes",
            Self::Signatures => "signatures",
        }
    }

    /// The sentences that refuse a transaction of `used` past `max`. Each one ends with what a
    /// person can change. The wallet finds "Plan fewer intents." in the text.
    fn refusal(self, used: usize, max: usize) -> String {
        let (holds, advice) = match self {
            Self::Accounts => (
                format!("the transaction names {used} accounts, and a transaction can name at most {max}"),
                "Plan fewer intents. One intent that names more accounts needs another implementation.",
            ),
            Self::Instructions => (
                format!("the transaction holds {used} instructions, and a transaction can hold at most {max}"),
                "Plan fewer intents.",
            ),
            Self::Bytes => (
                format!("the transaction is {used} bytes, and a transaction can be at most {max} bytes"),
                "Plan fewer intents. Shorter inputs also make the transaction smaller.",
            ),
            Self::Signatures => (
                format!("the transaction needs {used} signatures, and a transaction can hold at most {max}"),
                "Plan fewer intents. Each account at a new key adds a signature.",
            ),
            Self::InstructionAccounts => (
                format!("one instruction names {used} accounts, and an instruction can name at most {max}"),
                "Plan fewer intents.",
            ),
        };

        format!("{holds}. {advice}")
    }
}

impl From<EngineError> for PlanError {
    fn from(error: EngineError) -> Self {
        Self::Engine(error)
    }
}

impl From<RenderError> for PlanError {
    fn from(error: RenderError) -> Self {
        match error {
            RenderError::Spec(error) => Self::Spec(error),
            RenderError::BadTemplate => Self::BadTemplate,
            RenderError::UnsafeText => Self::UnsafeText,
            RenderError::OwnLabelText => Self::OwnLabelText,
            RenderError::ChainedInputOmitted => Self::ChainedInputOmitted,
            RenderError::Unresolved => Self::Unresolved,
            RenderError::NotAMint(address) => Self::NotAMint(address),
            RenderError::NestedIntent => Self::NestedIntent,
            RenderError::NoNestedIntent => Self::NoNestedCall,
            RenderError::Engine(error) => Self::Engine(error),
        }
    }
}

impl PlanError {
    /// `used` bytes or items are more than a borsh `u32` length holds.
    pub(crate) fn too_long(used: usize) -> Self {
        Self::DoesNotFit { limit: Limit::Bytes, used, max: usize::try_from(u32::MAX).unwrap_or(usize::MAX) }
    }

    /// `used` accounts are more than one byte indexes.
    pub(crate) fn too_many_accounts(used: usize) -> Self {
        Self::DoesNotFit { limit: Limit::Accounts, used, max: usize::from(u8::MAX) }
    }
}

impl From<SpecError> for PlanError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Engine(error) => write!(f, "{error}"),
            Self::Spec(error) => write!(f, "the builder result does not parse: {error}"),
            Self::DoesNotApply { implementation, reason } => write!(f, "{implementation} refused the request: {reason}."),
            Self::Refused { code, message } => write!(f, "the builder refused: {code}: {message}"),
            Self::RunFirst { message, action, .. } => write!(f, "{message} {action}"),
            Self::Simulation { error, .. } => write!(f, "the simulation failed: {error}"),
            Self::BadClock => f.write_str("the Clock sysvar holds no Unix time, or the validity window passes the last one"),
            Self::NoBuilderResult => f.write_str("the builder returned no result"),
            Self::NoScratch => f.write_str("the simulation returned no scratch account"),
            Self::TooManyRounds => f.write_str("the builder asked for accounts in more than 4 rounds"),
            Self::ResultTooLarge { len } => write!(
                f,
                "this change is too large for one step: its built result is {len} bytes, and a step returns at most {} bytes. Split it into smaller changes",
                intents_spec::builder::MAX_RETURN_DATA
            ),
            Self::RemoteRecipe => f.write_str("remote recipes that return a transaction are not supported yet"),
            Self::RemoteOutput(output) => write!(f, "the endpoint's output {output} differs from the implementation, or is missing"),
            Self::RemoteTransaction(rule) => write!(f, "the provider's transaction is refused: {rule}"),
            Self::RemoteAnswerKind => f.write_str("the endpoint's answer is not the kind that the recipe takes"),
            Self::FrozenUnused => {
                f.write_str("the request does not plan the provider's transaction, so its message proves nothing about it")
            }
            Self::ProviderSigner(address) => write!(
                f,
                "the provider signed for {}, which the implementation does not list and the transaction does not create",
                base58(address)
            ),
            Self::ShieldedNote => f.write_str("a shielded note is not one owner, a 32-byte asset, and an 8-byte amount"),
            Self::ShieldedSpend => f.write_str("the shielded spend calls another program than the pool, or is empty"),
            Self::ShieldedNotAlone => {
                f.write_str("a plan with a shielded intent holds no other remote or shielded intent. Plan them apart.")
            }
            Self::DirectNotAlone => f.write_str("a plan with a direct intent holds no other intent. Plan them apart."),
            Self::ShieldedCircuit => {
                f.write_str("the recipe's circuit is not a published circuit of its protocol in the registry")
            }
            Self::NoNestedCall => f.write_str("the step states an intent and holds no stored execute for it"),
            Self::NestedCallDiffers => {
                f.write_str("the stored execute is not the one that the stated intent or the intent output names")
            }
            Self::StatedRecipe => f.write_str("a stated intent needs a static or program recipe that execute runs"),
            Self::NestedIntent => f.write_str(
                "the vault cannot act in another multisig through a stored execute: the stored execute holds an intent \
                 of its own",
            ),
            Self::StoredExecuteReenters(program) => write!(
                f,
                "the vault cannot act in another multisig through a stored execute: {} runs the stored execute, and \
                 the runtime refuses a second call of it",
                base58(program)
            ),
            Self::NotAVersion(address) => {
                write!(f, "{} is not a version account of the registry", base58(address))
            }
            Self::OutOfOrder => f.write_str("the planner steps ran out of order"),
            Self::CheckFailed(check) => write!(f, "the simulation breaks a guarantee: {check}"),
            Self::UnknownSigner(address) => write!(f, "{} signs, and no role names it", base58(address)),
            Self::NotNewAccount(name) => {
                write!(f, "the input `{name}` takes a new account, and it names an account with data or a payer")
            }
            Self::PayerSigner(address) => {
                write!(f, "a build names the fee payer {} as a signer, and it does not sign the intent", base58(address))
            }
            Self::ClustersDiffer => f.write_str("the implementations of the plan are for different clusters"),
            Self::NotABook(address) => {
                write!(f, "{} is not a labels list of the registry", base58(address))
            }
            Self::NotTheSignersBook(address) => {
                write!(f, "{} is not the book of an account that signs, so its labels could be another party's", base58(address))
            }
            Self::NoAccounts => f.write_str("the simulation returned another number of accounts than it observes"),
            Self::NoUnits => f.write_str("the simulation reports no compute units"),
            Self::BadTemplate => f.write_str("a template does not parse"),
            Self::UnsafeText => f.write_str("the message holds text that is not printable ASCII"),
            Self::OwnLabelText => f.write_str(
                "a text input reads as \"my vault\", \"my scope\" or \"Vault <n>\", which a message prints only for the \
                 signer's own accounts. Choose another text",
            ),
            Self::ChainedInputOmitted => {
                f.write_str("the message does not print an input that reads an output of an earlier step")
            }
            Self::ChainedSource(input) => {
                write!(f, "input {input} reads an output that no earlier intent increases")
            }
            Self::NoMeasuredIncrease(output) => {
                write!(f, "measured output {output} is no increase of a balance and no field, so no later intent can read it")
            }
            Self::ChainNotExecuted => {
                f.write_str("an input reads an output of an earlier intent, which only `execute` gives to it")
            }
            Self::ChainedBelowMinimum { input, estimate, minimum } => {
                write!(f, "the earlier intent adds about {estimate} for `{input}`, below its minimum of {minimum}")
            }
            Self::Unresolved => f.write_str("a value names an account that is not loaded"),
            Self::NotAMint(address) => write!(f, "{} is not a mint", base58(address)),
            Self::CannotProject(reason) => write!(f, "the state after the spend cannot be projected: {reason}"),
            Self::NoIntents => f.write_str("the plan holds no intent"),
            Self::NoInstructions => f.write_str("the recipe built no instructions"),
            Self::DoesNotFit { limit, used, max } => f.write_str(&limit.refusal(*used, *max)),
            Self::NoRegistryAddress => f.write_str("no bump puts a registry address off the curve"),
            Self::Guard(error) => write!(f, "the assertions cannot guard the intent: {error}"),
            Self::ReadInterface => f.write_str("a read interface plans no transaction. Read it with POST /v1/read"),
            Self::NotARead => f.write_str("the interface is not a read interface"),
            Self::ReadBuilt => f.write_str("the read's builder returned an instruction or a signer"),
            Self::ReadOutput(output) => write!(f, "output {output} of the read is missing, or is not a value of its type"),
            Self::ReadTrailing => f.write_str("the read's outputs hold bytes after the last output"),
            Self::NoFunder => f.write_str("a program read needs a funded `funder` to simulate its builder over RPC"),
            Self::VersionTooNew { kind, version, seconds_left } => write!(
                f,
                "{} version {version} is too new for the wallet's minimum version age. It is old enough in {seconds_left} seconds",
                document_text(*kind)
            ),
            Self::InterfaceVersion { named, resolved } => write!(
                f,
                "the implementation's interface range resolves to version {resolved}, and the intent names {named}"
            ),
            Self::BuilderTooNew { program_data, slots_left } => write!(
                f,
                "the builder with the program data {} was deployed too recently for the wallet's minimum builder age. It is old enough in {slots_left} slots",
                base58(program_data)
            ),
            Self::BuilderDeployment(address) => write!(f, "{} is not the program data of a builder", base58(address)),
            Self::MinimumNotDeclared(address) => write!(
                f,
                "the scope of {} has a longer minimum version age than the declared principal's, so {} must be the declared principal",
                base58(address),
                base58(address)
            ),
        }
    }
}

fn document_text(kind: intents_spec::wire::DocumentKind) -> &'static str {
    match kind {
        intents_spec::wire::DocumentKind::Interface => "the interface",
        intents_spec::wire::DocumentKind::Implementation
        | intents_spec::wire::DocumentKind::Intent
        | intents_spec::wire::DocumentKind::GuardConfig
        | intents_spec::wire::DocumentKind::GuardCounter => "the implementation",
        intents_spec::wire::DocumentKind::Circuit => "the circuit",
    }
}

impl std::error::Error for PlanError {}
