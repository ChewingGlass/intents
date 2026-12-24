//! The intent checks. A reader starts at the handler of each instruction:
//!
//! - `execute`: [`execute`], with the guards' hooks in [`guard_hooks`].
//! - `check_render_v1` and `check_direct_v1`: [`check_render`] and [`check_direct`], which render
//!   the signed text in [`text`].
//!
//! [`chained`] gives an input the amount that an earlier step added.
//!
//! Each check loads a step's documents in [`registry`] through [`step`], checks the built
//! instructions in [`span`], and checks a stored `execute` in [`nested`].

mod build;
mod chain;
mod chained;
mod check_direct;
mod check_render;
mod execute;
mod guard_hooks;
mod guards;
mod nested;
mod program_recipe;
#[cfg(kani)]
mod proofs;
mod registry;
pub(crate) mod scope;
mod span;
mod static_recipe;
mod step;
mod text;

use anchor_lang::prelude::*;
use intents_engine::{EngineError, Payers, Recipe};
use intents_spec::{Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;

pub use check_direct::check_direct;
pub use check_render::check_render;
pub use execute::execute;

/// The fee payer's and the rent payer's addresses, which the engine's [`Payers`] borrows.
struct PayerAddresses {
    fee: SpecAddress,
    rent: SpecAddress,
}

impl PayerAddresses {
    fn borrow(&self) -> Payers<'_> {
        Payers { fee: &self.fee, rent: &self.rent }
    }
}

fn recipe_kind(recipe: &Recipe<'_>) -> Result<RecipeKind> {
    recipe.implementation().recipe().map_err(|error| refused(error.into()))
}

/// Refuses after `expires_at`, in Unix seconds.
fn check_unexpired(expires_at: u64) -> Result<()> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    require!(now <= expires_at, RegistryError::IntentExpired);

    Ok(())
}

/// The engine's reason goes to the log, and the instruction fails with `RecipeRefused`.
pub(crate) fn refused(error: EngineError) -> anchor_lang::Error {
    msg!("intent: {:?}", error);

    RegistryError::RecipeRefused.into()
}
