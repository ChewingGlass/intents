use intents_spec::Address;
use squads_builder_layout::program::{ProgramConfig, Settings, MULTISIG_DISCRIMINATOR, PROGRAM_CONFIG_DISCRIMINATOR};

/// The multisig's last transaction index. The next vault transaction takes the index after it.
pub fn transaction_index(multisig_data: &[u8]) -> Result<u64, String> {
    let settings = multisig_data.strip_prefix(&MULTISIG_DISCRIMINATOR).and_then(|fields| Settings::read(fields).ok());

    settings.map(|settings| settings.transaction_index).ok_or_else(|| "the account is not a Squads multisig".into())
}

pub fn treasury(program_config_data: &[u8]) -> Result<Address, String> {
    let config = program_config_data
        .strip_prefix(&PROGRAM_CONFIG_DISCRIMINATOR)
        .and_then(|fields| ProgramConfig::read(fields).ok());

    config.map(|config| Address(*config.treasury)).ok_or_else(|| "the account is not the Squads program config".into())
}
