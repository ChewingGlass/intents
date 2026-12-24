//! How a builder's handler ends: with what it built, or with the refusal that stopped it. A
//! handler builds in a function that returns `Result<(), Stop<R>>`, and passes the result to
//! [`finish`]. A builder declares its refusals with [`refusals!`](crate::refusals). The refusals
//! that several builders return are in [`common`].

pub mod common;

use pinocchio::error::ProgramError;

use crate::{Build, BuildError};

/// A precondition that does not hold, as a builder names it in a `Refused` result.
pub trait Refuses: Copy {
    fn text(self) -> RefusalText;
}

/// Declares a builder's refusal enum, each variant with its code and its message. The enum also
/// holds every [`Common`](common::Common) refusal, and the macro declares the `Stop` alias of the
/// enum. A test of the expansion checks the texts with [`check_texts`].
///
/// ```
/// intents_builder::refusals! {
///     /// A precondition of the swap that does not hold.
///     pub enum Refusal {
///         NoPool => ("noPool", "the swap needs the pool to trade in"),
///     }
/// }
///
/// let zero: Stop = intents_builder::refusal::common::Common::ZeroAmount.into();
/// ```
#[macro_export]
macro_rules! refusals {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident => ($code:expr, $message:expr $(,)?) ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        $vis enum $name {
            Common($crate::refusal::common::Common),
            $( $(#[$variant_meta])* $variant, )*
        }

        impl $crate::refusal::Refuses for $name {
            fn text(self) -> $crate::refusal::RefusalText {
                match self {
                    Self::Common(common) => $crate::refusal::Refuses::text(common),
                    $( Self::$variant => $crate::refusal::refused($code, $message), )*
                }
            }
        }

        impl $name {
            /// Every refusal of the enum except the common ones.
            pub const OWN: &'static [Self] = &[$( Self::$variant ),*];
        }

        impl From<$crate::refusal::common::Common> for $name {
            fn from(common: $crate::refusal::common::Common) -> Self {
                Self::Common(common)
            }
        }

        $vis type Stop = $crate::refusal::Stop<$name>;

        #[cfg(test)]
        #[test]
        fn the_refusal_texts_are_well_formed() {
            $crate::refusal::check_texts($name::OWN);
        }
    };
}

/// Panics unless each code is lowerCamelCase and is not a [`Common`](common::Common) code, each
/// message is not empty, and no two refusals have the same code and message. A builder composes a
/// common refusal instead of a copy of it.
#[cfg(not(target_os = "solana"))]
#[allow(clippy::panic, reason = "a test of the refusal texts calls it")]
pub fn check_texts<R: Refuses>(own: &[R]) {
    let texts = || own.iter().map(|refusal| refusal.text());
    let common_codes = || common::Common::ALL.iter().map(|refusal| refusal.text().code);

    for (position, text) in texts().enumerate() {
        let camel = text.code.chars().next().is_some_and(|first| first.is_ascii_lowercase())
            && text.code.chars().all(|letter| letter.is_ascii_alphanumeric());

        if !camel || text.message.is_empty() || common_codes().any(|code| code == text.code) {
            panic!("the refusal text {text:?} is not well formed");
        }

        if texts().skip(position.saturating_add(1)).any(|other| other == text) {
            panic!("two refusals have the text {text:?}");
        }
    }
}

/// A client reads a refusal by its code. The message is for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefusalText {
    pub code: &'static str,
    pub message: &'static str,
}

/// The text of a refusal, short enough for one arm of [`Refuses::text`].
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
pub fn finish<R: Refuses>(built: Result<(), Stop<R>>, build: Build<'_>) -> Result<(), ProgramError> {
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

/// A refusal of the builder, or one that it composes, such as a common refusal.
impl<R, S> From<S> for Stop<R>
where
    S: Refuses,
    R: From<S>,
{
    fn from(refusal: S) -> Self {
        Self::Refused(refusal.into())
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
