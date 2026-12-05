//! Why a stated intent does not build.

/// A stated intent that the builder cannot build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotAVersion,
    BadIntent,
    NotBuildable,
    BadBuild,
    ReentersBuilder,
    UnstableBuild,
}

impl crate::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NotAVersion => "notAVersion",
            Self::BadIntent => "badIntent",
            Self::NotBuildable => "notBuildable",
            Self::BadBuild => "badBuild",
            Self::ReentersBuilder => "reentersBuilder",
            Self::UnstableBuild => "unstableBuild",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotAVersion => "the interface or the implementation is not a version account of the registry",
            Self::BadIntent => "the stated intent does not bind to its documents, or does not build",
            Self::NotBuildable => "the stated intent's recipe is not static or program, so the builder cannot build it",
            Self::BadBuild => "the planner's build of the stated intent does not parse",
            Self::ReentersBuilder => {
                "the stated intent's builder is the builder that states it, which its check cannot call"
            }
            Self::UnstableBuild => "the stated intent's build reads state that can change before the transaction runs",
        }
    }
}

pub type Stop = crate::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use crate::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (
                Refusal::NotAVersion,
                "notAVersion",
                "the interface or the implementation is not a version account of the registry",
            ),
            (Refusal::BadIntent, "badIntent", "the stated intent does not bind to its documents, or does not build"),
            (
                Refusal::NotBuildable,
                "notBuildable",
                "the stated intent's recipe is not static or program, so the builder cannot build it",
            ),
            (Refusal::BadBuild, "badBuild", "the planner's build of the stated intent does not parse"),
            (
                Refusal::ReentersBuilder,
                "reentersBuilder",
                "the stated intent's builder is the builder that states it, which its check cannot call",
            ),
            (
                Refusal::UnstableBuild,
                "unstableBuild",
                "the stated intent's build reads state that can change before the transaction runs",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
