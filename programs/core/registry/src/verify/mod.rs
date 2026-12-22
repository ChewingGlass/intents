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

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{EngineError, Payers, PresentSigner, Recipe, Resolution};
use intents_spec::{Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;
use crate::state::spec_address;
use chain::PassedAccounts;

pub use check_direct::check_direct;
pub use check_render::check_render;
pub use execute::execute;

/// The fee payer's and the rent payer's addresses, which the engine's [`Payers`] borrows.
struct PayerAddresses {
    fee: SpecAddress,
    rent: SpecAddress,
}

impl PayerAddresses {
    fn of(fee: &Address, rent: &Address) -> Self {
        Self { fee: spec_address(fee), rent: spec_address(rent) }
    }

    fn borrow(&self) -> Payers<'_> {
        Payers { fee: &self.fee, rent: &self.rent }
    }
}

/// Each signer input that the intent holds.
fn present_signers(recipe: &Recipe<'_>) -> Result<Vec<PresentSigner>> {
    recipe.present_signers().map_err(refused)?.map(|signer| signer.map_err(refused)).collect()
}

fn signer_addresses(signers: &[PresentSigner]) -> Vec<SpecAddress> {
    signers.iter().map(|signer| signer.address).collect()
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

/// One `resolve` completes, because every account is in the instruction. Each resolved address
/// must be the account at its place in the implementation's table.
fn resolve(recipe: &mut Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<()> {
    if let Resolution::Missing(_) = recipe.resolve(chain).map_err(refused)? {
        return Err(RegistryError::WrongRecipeAccount.into());
    }

    let table_len = recipe.implementation().accounts().map_err(|error| refused(error.into()))?.len();
    let program_recipe = recipe_kind(recipe)? == RecipeKind::Program;
    let passed = chain.views.len();

    require!(passed == table_len || (program_recipe && passed > table_len), RegistryError::WrongRecipeAccount);

    let matches = (0u8..)
        .map(intents_spec::Index::new)
        .zip(chain.views.iter().take(table_len))
        .all(|(account, view)| recipe.address(account).is_some_and(|address| view.address().as_ref() == address.0));

    require!(matches, RegistryError::WrongRecipeAccount);

    Ok(())
}

/// The engine's reason goes to the log, and the instruction fails with `RecipeRefused`.
pub(crate) fn refused(error: EngineError) -> anchor_lang::Error {
    msg!("intent: {:?}", error);

    RegistryError::RecipeRefused.into()
}
