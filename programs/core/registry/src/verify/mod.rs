//! The intent checks. A reader starts at the handler of each instruction:
//!
//! - `begin_intent`: [`top_level`].
//! - `begin_inner_intent`: [`inner`], which renders its text in [`inner_text`].
//! - `end_intent`: [`guards`].
//!
//! Each begin call loads its intent's documents in [`registry`], checks the built instructions in
//! [`span`], and checks each nested intent in [`nested`] and [`stated`].

mod chain;
mod guards;
mod inner;
mod inner_text;
mod nested;
mod position;
mod program_recipe;
#[cfg(kani)]
mod proofs;
mod registry;
mod remote_recipe;
mod roles;
pub(crate) mod scope;
mod scope_guard;
mod span;
mod stated;
mod stated_build;
mod static_recipe;
mod top_level;

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_spec::{Address as SpecAddress, Intent, IntentOptions, RecipeKind};

use crate::error::RegistryError;
use crate::intent_args::AccountCount;
use crate::state::spec_address;
use chain::PassedAccounts;

pub use guards::end_intent;
pub use inner::begin_inner_intent;
pub use nested::UncheckedOutputs;
pub use top_level::begin_intent;

/// The rent cap, the counts of the accounts and the instructions of the segment, whether its guards
/// wait in the scratch account, and the expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SegmentLayout {
    /// The most that the rent payer spends on new accounts in the segment.
    pub rent_cap: u64,
    /// The guarded accounts, which end the accounts of the instruction.
    pub guarded_accounts: AccountCount,
    /// The instructions after the begin call that it checks.
    pub built: u8,
    /// Whether the begin call writes guards that `end_intent` evaluates. It must be the intent's
    /// `assertions` option.
    pub asserted: bool,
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

/// Refuses after `expires_at`, in Unix seconds.
fn check_unexpired(expires_at: u64) -> Result<()> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    require!(now <= expires_at, RegistryError::IntentExpired);

    Ok(())
}

fn check_options(intent: &[u8]) -> Result<IntentOptions> {
    let options = Intent::parse(intent).and_then(|intent| intent.options()).map_err(|error| refused(error.into()))?;
    require!(options.verify_intent, RegistryError::VerificationOff);

    Ok(options)
}

/// One `resolve` completes, because every account is in the instruction. Each resolved address
/// must be the account at its place in the implementation's table.
fn resolve(recipe: &mut Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<()> {
    if let Resolution::Missing(_) = recipe.resolve(chain).map_err(refused)? {
        return Err(RegistryError::WrongRecipeAccount.into());
    }

    let table_len = recipe.implementation().accounts().map_err(|error| refused(error.into()))?.len();
    let program_recipe =
        recipe.implementation().recipe().map_err(|error| refused(error.into()))? == RecipeKind::Program;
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
    msg!("begin_intent: {:?}", error);

    RegistryError::RecipeRefused.into()
}
