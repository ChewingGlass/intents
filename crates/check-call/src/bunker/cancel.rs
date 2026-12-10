use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::{
    meta, owner_key_account, verify_units, BunkerAddresses, BunkerCall, CancelScope, OwnerKind, BUNKER_PROGRAM,
};

/// The owner's cancel: every text that has not run, or one lane's. The text names the vault of
/// `addresses`, and the lanes are the bunker's. A cancel has no expiry, so the call's `expires_at` is
/// zero.
pub fn cancel_call(
    owner: &Address,
    owner_kind: OwnerKind,
    addresses: &BunkerAddresses,
    cluster: &str,
    scope: &CancelScope,
) -> Result<BunkerCall, String> {
    let text = sdp_intents_bunker_text::bunker_cancel_text(cluster, &addresses.vault, scope);
    let lane = match scope {
        CancelScope::All(_) => vec![0],
        CancelScope::Lane(nonce) => vec![1, nonce.lane.get()],
    };
    let instruction = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(addresses.bunker, AccountRole::Writable),
            meta(addresses.vault, AccountRole::Readonly),
            owner_key_account(owner_kind, owner)?,
        ],
        data: [&instruction_discriminator("cancel")[..], &[addresses.vault_index], &lane].concat(),
    };

    Ok(BunkerCall {
        text,
        instructions: vec![instruction],
        expires_at: 0,
        compute_unit_limit: verify_units(owner_kind).saturating_add(100_000),
        loaded_accounts_data_size_limit: 1_000_000,
        new_signers: Vec::new(),
    })
}
