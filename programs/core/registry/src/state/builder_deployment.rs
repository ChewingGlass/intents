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

    let program = program.try_borrow()?;
    let address = program_data_address(&program).ok_or(RegistryError::BuilderDeployment)?;
    let data_account =
        program_data.iter().find(|view| view.address().as_ref() == address).ok_or(RegistryError::BuilderDeployment)?;
    // allow-account-check: no account type proves that an account does not run
    require!(!data_account.executable(), RegistryError::BuilderDeployment);

    let data = data::<ProgramData>(data_account).ok_or(RegistryError::BuilderDeployment)?;
    let deployed = program_data_slot(&data).ok_or(RegistryError::BuilderDeployment)?;
    // Loader v3 makes the deployment effective in the next slot.
    require!(deployed == pin.deployment_slot && Clock::get()?.slot > deployed, RegistryError::BuilderDeployment);

    Ok(())
}
