pub use sdp_intents_builder::refusal::finish;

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
    AlreadyApproved,
    NotApproved,
    BadRole,
    NoNewAuthority,
    NotABuffer,
    BadDocument,
    NoInterfaceVersion,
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
            Self::VersionNotLive => "versionNotLive",
            Self::AlreadyApproved => "alreadyApproved",
            Self::NotApproved => "notApproved",
            Self::BadRole => "badRole",
            Self::NoNewAuthority => "noNewAuthority",
            Self::NotABuffer => "notABuffer",
            Self::BadDocument => "badDocument",
            Self::NoInterfaceVersion => "noInterfaceVersion",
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
            Self::VersionNotLive => "the version is not published, or it was removed",
            Self::AlreadyApproved => "the interface approves that version already",
            Self::NotApproved => "the interface does not approve it",
            Self::BadRole => "the role is update, approve, or organization",
            Self::NoNewAuthority => "an organization needs a new authority",
            Self::NotABuffer => "the account is not a registry buffer",
            Self::BadDocument => "the buffer does not hold a valid document",
            Self::NoInterfaceVersion => "the interface does not list the version that the implementation names",
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;
