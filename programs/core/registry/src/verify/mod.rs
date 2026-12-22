//! The intent checks. A reader starts at the handler of each instruction:
//!
//! - `execute`: [`execute`], with the guards' hooks in [`guard_hooks`].
//! - `check_render_v1` and `check_direct_v1`: [`check_render`] and [`check_direct`], which render
//!   the signed text in [`text`].
//! - `begin_inner_intent`: [`inner`]. `end_intent`: [`guards`].
//!
//! Each check loads a step's documents in [`registry`] through [`step`], checks the built
//! instructions in [`span`], and checks each nested intent in [`nested`] and [`stated`].

mod chain;
mod check_direct;
mod check_render;
mod execute;
mod guard_hooks;
mod guards;
mod inner;
mod nested;
mod position;
mod program_recipe;
#[cfg(kani)]
mod proofs;
mod registry;
mod remote_recipe;
pub(crate) mod scope;
mod span;
mod stated;
mod stated_build;
mod static_recipe;
mod step;
mod text;

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_spec::{Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;
use crate::intent_args::AccountCount;
use crate::state::spec_address;
use chain::PassedAccounts;

pub use check_direct::check_direct;
pub use check_render::check_render;
pub use execute::execute;
pub use guards::end_intent;
pub use inner::begin_inner_intent;
pub use nested::UncheckedOutputs;

/// The rent cap, the counts of the accounts and the instructions of the segment, and the expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SegmentLayout {
    /// The most that the rent payer spends on new accounts in the segment.
    pub rent_cap: u64,
    /// The guarded accounts, which end the accounts of the instruction.
    pub guarded_accounts: AccountCount,
    /// The instructions after the begin call that it checks.
    pub built: u8,
    /// The Unix time after which a begin call refuses to run. The message shows it, so a signer
    /// knows how long the signed transaction can land.
    pub expires_at: u64,
}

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

/// The address of each signer input that the intent holds.
fn signer_inputs(recipe: &Recipe<'_>) -> Result<Vec<SpecAddress>> {
    recipe.present_signer_inputs().map_err(refused)?.map(|owner| owner.map_err(refused)).collect()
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
