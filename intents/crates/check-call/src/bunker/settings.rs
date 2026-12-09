use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::verify_units;
use super::{
    addresses, meta, owner_key_account, wallet_lookup_address, BunkerCall, EpochNonce, MessageAge, MessageWindow,
    OwnerKind, BUNKER_PROGRAM,
};

pub struct Settings<'a> {
    pub owner: &'a Address,
    pub owner_kind: OwnerKind,
    pub nonce: EpochNonce,
    pub cluster: &'a str,
    pub window: MessageWindow,
    pub maximum: MessageAge,
}

pub fn settings_call(settings: &Settings<'_>) -> Result<BunkerCall, String> {
    let addresses = addresses(settings.owner)?;
    let text = sdp_intents_bunker_text::bunker_settings_text(
        settings.cluster,
        &addresses.vault,
        &settings.nonce,
        settings.maximum,
        settings.window,
    );
    let instruction = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(addresses.bunker, AccountRole::Writable),
            meta(addresses.vault, AccountRole::Readonly),
            meta(wallet_lookup_address(&addresses.vault)?, AccountRole::Writable),
            owner_key_account(settings.owner_kind, settings.owner)?,
        ],
        data: [
            &instruction_discriminator("configure")[..],
            &settings.maximum.seconds().to_le_bytes(),
            &settings.window.issued_at().to_le_bytes(),
            &settings.window.expires_at().to_le_bytes(),
        ]
        .concat(),
    };

    Ok(BunkerCall {
        text,
        instructions: vec![instruction],
        expires_at: settings.window.expires_at(),
        compute_unit_limit: verify_units(settings.owner_kind).saturating_add(150_000),
        loaded_accounts_data_size_limit: 1_000_000,
        new_signers: Vec::new(),
    })
}
