//! How a builder's handler ends: with what it built, or with the refusal that stopped it. A
//! handler builds in a function that returns `Result<(), Stop<R>>`, and passes the result to
//! [`finish`]. The refusals that several builders return are in [`common`].

pub mod common;

use pinocchio::error::ProgramError;

use crate::{Build, BuildError};

/// A precondition that does not hold, as a builder names it in a `Refused` result.
pub trait Refusal: Copy {
    fn text(self) -> RefusalText;
}

/// A client reads a refusal by its code. The message is for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefusalText {
    pub code: &'static str,
    pub message: &'static str,
}

/// The text of a refusal, short enough for one arm of [`Refusal::text`].
pub const fn refused(code: &'static str, message: &'static str) -> RefusalText {
    RefusalText { code, message }
}

/// Why a build stops before it returns instructions.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop<R> {
    /// The build asked for accounts that the caller did not pass. `finish` asks for them with
    /// `MoreAccounts`.
    Pending(Requested),
    Refused(R),
    Failed(ProgramError),
}

/// The proof that [`Build::require_accounts`] recorded a request. Only that call makes one:
///
/// ```compile_fail
/// use intents_builder::refusal::{common::Common, Requested, Stop};
///
/// let pending: Stop<Common> = Stop::Pending(Requested(()));
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Requested(pub(crate) ());

/// Ends `build` with what it built, or with the refusal that stopped it.
pub fn finish<R: Refusal>(built: Result<(), Stop<R>>, build: Build<'_>) -> Result<(), ProgramError> {
    match built {
        Ok(()) | Err(Stop::Pending(_)) => Ok(build.finish()?),
        Err(Stop::Refused(refusal)) => {
            let RefusalText { code, message } = refusal.text();

            Ok(build.refuse(code, message)?)
        }
        Err(Stop::Failed(error)) => Err(error),
    }
}

impl<R> Stop<R> {
    /// The same stop, with the refusal of a library module as the refusal of the builder.
    pub fn widen<S: From<R>>(self) -> Stop<S> {
        match self {
            Self::Pending(requested) => Stop::Pending(requested),
            Self::Refused(refusal) => Stop::Refused(refusal.into()),
            Self::Failed(error) => Stop::Failed(error),
        }
    }
}

impl<R: Refusal> From<R> for Stop<R> {
    fn from(refusal: R) -> Self {
        Self::Refused(refusal)
    }
}

impl<R> From<ProgramError> for Stop<R> {
    fn from(error: ProgramError) -> Self {
        Self::Failed(error)
    }
}

impl<R> From<BuildError> for Stop<R> {
    fn from(error: BuildError) -> Self {
        Self::Failed(error.into())
    }
}
