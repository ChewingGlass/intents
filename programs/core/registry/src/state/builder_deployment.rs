use anchor_lang::prelude::*;
use intents_builder::account::{data, Loaded};
use intents_builder::loader::{program_data_address, program_data_slot, ProgramData, UpgradeableProgram};
use intents_spec::builder::pin::BuilderPin;

use crate::error::RegistryError;
use crate::state::spec_address;

/// Verifies the loader state of the exact program that the approval names.
pub fn check_deployment(
    pin: BuilderPin,
    program: &Loaded<UpgradeableProgram>,
    program_data: &[AccountView],
) -> Result<()> {
    require!(spec_address(program.address()) == pin.program, RegistryError::BuilderDeployment);

    let deployed = deployed_slot(program, program_data)?;
    // Loader v3 makes the deployment effective in the next slot.
    require!(deployed == pin.deployment_slot && Clock::get()?.slot > deployed, RegistryError::BuilderDeployment);

    Ok(())
}

/// The slot of the last deploy of `program`, from the program data among `program_data` that the
/// program account names.
pub fn deployed_slot(program: &Loaded<UpgradeableProgram>, program_data: &[AccountView]) -> Result<u64> {
    #[allow(clippy::disallowed_methods, reason = "`UpgradeableProgram` proves the account and has no typed data")]
    let program = program.try_borrow()?;
    let address = program_data_address(&program).ok_or(RegistryError::BuilderDeployment)?;
    let data_account =
        program_data.iter().find(|view| view.address().as_ref() == address).ok_or(RegistryError::BuilderDeployment)?;

    #[allow(clippy::disallowed_methods, reason = "no account type proves that an account does not run")]
    let runs = data_account.executable();
    require!(!runs, RegistryError::BuilderDeployment);

    let data = data::<ProgramData>(data_account).ok_or(RegistryError::BuilderDeployment)?;

    Ok(program_data_slot(&data).ok_or(RegistryError::BuilderDeployment)?)
}
