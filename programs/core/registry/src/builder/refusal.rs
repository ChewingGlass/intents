pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

/// Why a builder cannot build a registry change: an id that does not parse, a document that the
/// change cannot name, or a change that would do nothing. The registry instruction checks every
/// authority and every other state itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BadId,
    NoVersion,
    ExtraVersion,
    NoOrganization,
    NoDocument,
    AmbiguousName,
    WrongKind,
    VersionNotLive,
    RemovedNeighbour,
    NotApproved,
    BadRole,
    NoNewAuthority,
    NotABuffer,
    BadDocument,
    NoInterfaceVersion,
    BadScopeRule,
    BadScopeLimit,
    NoLabelKind,
    BadScopeLock,
    NoScope,
    NoScopeEntry,
    AmbiguousScopeEntry,
    NoMint,
    BadEntryValue,
    AmountUnit,
    AllowsOnlyThese,
    DelayedAllowOnly,
    MissingEntryWord,
    TooManyScopeEntries,
    TooManyAddedScopeEntries,
}

impl intents_builder::refusal::Refuses for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::BadId => refused("badId", "an id is organization/name or organization/name@major.minor.patch, in letters, digits, '.', '-', and '_'"),
            Self::NoVersion => refused("noVersion", "the id names no version, and the change needs one"),
            Self::ExtraVersion => refused("extraVersion", "the id names a version, and the change applies to the whole document"),
            Self::NoOrganization => refused("noOrganization", "the registry holds no organization of that name"),
            Self::NoDocument => refused("noDocument", "the organization holds no document of that name"),
            Self::AmbiguousName => refused("ambiguousName", "the organization holds documents of more than one kind with that name"),
            Self::WrongKind => refused("wrongKind", "the document is of another kind than the change needs"),
            Self::VersionNotLive => refused("versionNotLive", "the version is not published, or it was removed"),
            Self::RemovedNeighbour => refused("removedNeighbour", "the version beside it in its major was removed"),
            Self::NotApproved => refused("notApproved", "the interface does not approve it"),
            Self::BadRole => refused("badRole", "the role is update, approve, or organization"),
            Self::NoNewAuthority => refused("noNewAuthority", "an organization needs a new authority"),
            Self::NotABuffer => refused("notABuffer", "the account is not a registry buffer"),
            Self::BadDocument => refused("badDocument", "the buffer does not hold a valid document"),
            Self::NoInterfaceVersion => refused("noInterfaceVersion", "the interface does not list the version that the implementation names"),
            Self::BadScopeRule => refused("badScopeRule", "a rule is org:<organization>, interface:<id>@^<major>, or impl:<id>@<version>"),
            Self::BadScopeLimit => refused("badScopeLimit", "a limit is '<input> <op> <value>' on an input of the rule's interface"),
            Self::NoLabelKind => refused("noLabelKind", "a label book limit names the kind of the label, such as 'to in label book as wallet'"),
            Self::BadScopeLock => refused("badScopeLock", "the lock is editable, narrowOnly, or frozen"),
            Self::NoScope => refused("noScope", "the account is not a registry scope"),
            Self::NoScopeEntry => refused("noScopeEntry", "the scope holds no entry of that rule"),
            Self::AmbiguousScopeEntry => refused("ambiguousScopeEntry", "the scope holds more than one entry of that rule"),
            Self::NoMint => refused("noMint", "an amount limit names an account that is not a mint"),
            Self::BadEntryValue => refused("badEntryValue", "a value of a scope entry is one word, an address, or an amount"),
            Self::AmountUnit => refused("amountUnit", "an amount of a scope entry is in the mint that the entry's amount limit is in"),
            Self::AllowsOnlyThese => refused("allowsOnlyThese", "the scope allows these rules and no other already"),
            Self::MissingEntryWord => refused("missingEntryWord", "an item of the list does not name the input that its restriction limits, such as an action with no recipient that a limit can name"),
            Self::TooManyScopeEntries => refused("tooManyScopeEntries", "this scope holds the most entries it can, so remove one first"),
            Self::TooManyAddedScopeEntries => refused("tooManyAddedScopeEntries", "add at most 19 entries in one change"),
            Self::DelayedAllowOnly => refused("delayedAllowOnly", "the loosening delay holds back a rule that the scope lacks, so allow it first, then run this again"),
        }
    }
}

pub type Stop = intents_builder::refusal::Stop<Refusal>;
