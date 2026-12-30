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
mod cpi;
mod execute;
pub(crate) mod guard_calls;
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

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{DeclaredKind, EngineError, Payers, Recipe};
use intents_spec::{Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;

pub use check_direct::check_direct;
pub use check_render::check_render;
pub use execute::execute;
pub(crate) use guard_hooks::guard_target;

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

/// Each account kind that the implementation declares.
fn account_kinds<'a>(recipe: &Recipe<'a>) -> Result<Vec<DeclaredKind<'a>>> {
    let count = recipe.implementation().account_kinds().map_err(refused)?.len();

    collect_with_capacity(count, recipe.account_kinds().map_err(refused)?.map(|kind| kind.map_err(refused)))
}

fn recipe_kind(recipe: &Recipe<'_>) -> Result<RecipeKind> {
    recipe.implementation().recipe().map_err(refused)
}

/// Refuses after `expires_at`, in Unix seconds.
fn check_unexpired(expires_at: u64) -> Result<()> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    require!(now <= expires_at, RegistryError::IntentExpired);

    Ok(())
}

/// `items` in a list with room for each one. A collect into a `Result` loses the length, so its list
/// grows. Each growth costs about 100 compute units.
fn collect_sized<T, E>(
    items: impl ExactSizeIterator<Item = core::result::Result<T, E>>,
) -> core::result::Result<Vec<T>, E> {
    collect_with_capacity(items.len(), items)
}

/// `items` in a list with room for `capacity` of them, for an iterator that knows its length
/// without saying so in its type.
fn collect_with_capacity<T, E>(
    capacity: usize,
    mut items: impl Iterator<Item = core::result::Result<T, E>>,
) -> core::result::Result<Vec<T>, E> {
    let mut collected = Vec::with_capacity(capacity);
    items.try_for_each(|item| item.map(|item| collected.push(item)))?;

    Ok(collected)
}

/// The engine's reason goes to the log, and the instruction fails with `RecipeRefused`.
pub(crate) fn refused(error: impl Into<EngineError>) -> anchor_lang::Error {
    msg!("intent: {:?}", error.into());

    RegistryError::RecipeRefused.into()
}
