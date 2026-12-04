use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::{addresses, meta, BunkerCall, CancelScope, BUNKER_PROGRAM};

/// The owner's cancel: every text that has not run, or one lane's. A cancel has no expiry, so the
/// call's `expires_at` is zero.
pub fn cancel_call(owner: &Address, cluster: &str, scope: &CancelScope) -> Result<BunkerCall, String> {
    let addresses = addresses(owner)?;
    let text = sdp_intents_bunker_text::bunker_cancel_text(&addresses.vault, cluster, scope);
    let lane = match scope {
        CancelScope::All(_) => vec![0],
        CancelScope::Lane(nonce) => vec![1, nonce.lane.get()],
    };
    let instruction = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![meta(addresses.bunker, AccountRole::Writable), meta(addresses.vault, AccountRole::Readonly)],
        data: [&instruction_discriminator("cancel")[..], &lane].concat(),
    };

    Ok(BunkerCall {
        text,
        instructions: vec![instruction],
        expires_at: 0,
        compute_unit_limit: 100_000,
        loaded_accounts_data_size_limit: 1_000_000,
        new_signers: Vec::new(),
    })
}
