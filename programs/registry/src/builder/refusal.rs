pub use sdp_intents_builder::refusal::finish;

/// A precondition of a registry change that does not hold. The registry would refuse the change
/// too, but a refusal names the reason before anyone signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BadId,
    NoVersion,
    ExtraVersion,
    NoOrganization,
    NoDocument,
    AmbiguousName,
    WrongKind,
    NotImplemented,
    VersionNotLive,
    NotTheAuthority,
    AlreadyApproved,
    NotApproved,
    RemovesHead,
    WrongReplacement,
    BadRole,
    NoNewAuthority,
    NotABuffer,
    BadDocument,
    AlreadyPublished,
    NoInterfaceVersion,
    IncompatibleVersion,
    NoConfig,
    OrganizationExists,
    OrganizationsGated,
    UnevenLabels,
    LabelTaken,
    BadLabel,
    NotAList,
    NoDefinitionPause,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::BadId => "badId",
            Self::NoVersion => "noVersion",
            Self::ExtraVersion => "extraVersion",
            Self::NoOrganization => "noOrganization",
            Self::NoDocument => "noDocument",
            Self::AmbiguousName => "ambiguousName",
            Self::WrongKind => "wrongKind",
            Self::NotImplemented => "notImplemented",
            Self::VersionNotLive => "versionNotLive",
            Self::NotTheAuthority => "notTheAuthority",
            Self::AlreadyApproved => "alreadyApproved",
            Self::NotApproved => "notApproved",
            Self::RemovesHead => "removesHead",
            Self::WrongReplacement => "wrongReplacement",
            Self::BadRole => "badRole",
            Self::NoNewAuthority => "noNewAuthority",
            Self::NotABuffer => "notABuffer",
            Self::BadDocument => "badDocument",
            Self::AlreadyPublished => "alreadyPublished",
            Self::NoInterfaceVersion => "noInterfaceVersion",
            Self::IncompatibleVersion => "incompatibleVersion",
            Self::NoConfig => "noConfig",
            Self::OrganizationExists => "organizationExists",
            Self::OrganizationsGated => "organizationsGated",
            Self::UnevenLabels => "unevenLabels",
            Self::LabelTaken => "labelTaken",
            Self::BadLabel => "badLabel",
            Self::NotAList => "notAList",
            Self::NoDefinitionPause => "noDefinitionPause",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::BadId => {
                "an id is organization/name or organization/name@major.minor.patch, in letters, digits, '.', '-', and '_'"
            }
            Self::NoVersion => "the id names no version, and the change needs one",
            Self::ExtraVersion => "the id names a version, and the change applies to the whole document",
            Self::NoOrganization => "the registry holds no organization of that name",
            Self::NoDocument => "the organization holds no document of that name",
            Self::AmbiguousName => "the organization holds documents of more than one kind with that name",
            Self::WrongKind => "the document is of another kind than the change needs",
            Self::NotImplemented => "the implementation does not implement the interface",
            Self::VersionNotLive => "the version is not published, or it was removed",
            Self::NotTheAuthority => "the signer is not the authority that the change needs",
            Self::AlreadyApproved => "the interface approves that version already",
            Self::NotApproved => "the interface does not approve it",
            Self::RemovesHead => "the version is the head; move the head first",
            Self::WrongReplacement => "the replacement is not another document of the same kind and interface",
            Self::BadRole => "the role is update, approve, or organization",
            Self::NoNewAuthority => "an organization needs a new authority",
            Self::NotABuffer => "the account is not a registry buffer",
            Self::BadDocument => "the buffer does not hold a valid document",
            Self::AlreadyPublished => "the version is published already, or it was removed",
            Self::NoInterfaceVersion => "the interface does not list the version that the implementation names",
            Self::IncompatibleVersion => {
                "the version moves or changes an input, an output, or a postcondition of a version beside it in its major"
            }
            Self::NoConfig => "the registry has no config",
            Self::OrganizationExists => "an organization of that name exists",
            Self::OrganizationsGated => "the registry gates organizations, and only its admin creates one",
            Self::UnevenLabels => "the addresses, the labels, and the kinds are lists of one length",
            Self::LabelTaken => "the list holds this label, in any case, for another address",
            Self::BadLabel => "a label is 1 to 30 printable characters, and a reserved label names only its own address",
            Self::NotAList => "the account at the list's address is not a labels list",
            Self::NoDefinitionPause => "the registry admin has not named a definition pause authority",
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;
