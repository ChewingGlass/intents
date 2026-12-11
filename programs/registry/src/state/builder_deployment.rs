use anchor_lang::prelude::*;
use sdp_intents_spec::builder_pin::BuilderPin;
use sdp_intents_spec::loader::{program_data_address, program_data_slot, LOADER};

use crate::error::RegistryError;
use crate::state::spec_address;

const LOADER_ADDRESS: Address = Address::new_from_array(LOADER.0);

/// Verifies the loader state of the exact program that the approval names.
pub fn check_deployment(pin: BuilderPin, program: &AccountView, program_data: &[AccountView]) -> Result<()> {
    require!(program.executable() && program.owned_by(&LOADER_ADDRESS), RegistryError::BuilderDeployment);
    require!(spec_address(program.address()) == pin.program, RegistryError::BuilderDeployment);

    let data = program.try_borrow()?;
    let address = program_data_address(&data).ok_or(RegistryError::BuilderDeployment)?;
    let data_account =
        program_data.iter().find(|view| view.address().as_ref() == address).ok_or(RegistryError::BuilderDeployment)?;
    require!(!data_account.executable() && data_account.owned_by(&LOADER_ADDRESS), RegistryError::BuilderDeployment);

    let deployed = program_data_slot(&data_account.try_borrow()?).ok_or(RegistryError::BuilderDeployment)?;
    // Loader v3 makes the deployment effective in the next slot.
    require!(deployed == pin.deployment_slot && Clock::get()?.slot > deployed, RegistryError::BuilderDeployment);

    Ok(())
}
