//! A stated intent: an intent that a builder takes as input and builds into instructions that run
//! later, such as the instructions of a Squads proposal. The builder reads the intent's interface and
//! implementation from the registry's version accounts, resolves its accounts over `MoreAccounts`
//! rounds, and builds its instructions with the engine. A static recipe builds here. A program
//! recipe's build comes from the planner (`sdp_intents_spec::builder::StatedBuild`), and the
//! registry checks it.
//!
//! Each intent becomes a `CheckedSegment`: its instructions, and what the registry's stored check
//! needs before them. Everything except [`expand_section`] needs the `stated-intent` feature.

#[cfg(feature = "stated-intent")]
mod chain;
#[cfg(feature = "stated-intent")]
mod flow;
#[cfg(feature = "stated-intent")]
mod intent;
#[cfg(feature = "stated-intent")]
mod program;
#[cfg(feature = "stated-intent")]
mod refusal;
mod section;
#[cfg(feature = "stated-intent")]
mod segment;

#[cfg(feature = "stated-intent")]
pub use chain::ViewChain;
#[cfg(feature = "stated-intent")]
pub use intent::{build_one, build_stated, Built, Resolved, Stating, Versions};
#[cfg(feature = "stated-intent")]
pub use refusal::{Refusal, Stop};
pub use section::expand_section;
#[cfg(feature = "stated-intent")]
pub use segment::{BuiltInstruction, CheckedSegment};
