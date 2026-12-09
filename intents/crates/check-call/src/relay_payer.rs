//! Where a relayed instruction may name the transaction's fee payer. A relayer's key signs the
//! whole transaction, so it signs or pays only where the relay program takes a payer. The Kora
//! gateway and a relayer's wallet read a relay with it (`sdp_intents_client::relay::Relay`), and
//! the programs refuse the same shapes onchain (`sdp-intents-inner-intent`).

use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use crate::bunker::BUNKER_PROGRAM;

/// The first account of a relay instruction that names `fee_payer` as a signer or writable where the
/// program takes no payer.
pub fn misplaced_fee_payer(instruction: &Instruction, fee_payer: &Address) -> Option<usize> {
    let slots = payer_slots(instruction);

    instruction.accounts.iter().enumerate().find_map(|(at, meta)| {
        let uses = meta.address == *fee_payer && (meta.role.signer() || meta.role.writable());

        (uses && !slots.contains(&at)).then_some(at)
    })
}

/// The accounts where a relay program takes the transaction's payer: a bunker's `open` and
/// `register_wallet` payer, the payee of a paid execute, and the fee payer of each
/// `begin_inner_intent`, which funds the intent scratch account. A private execute also takes the ring's payer, the first of the
/// pool's accounts.
fn payer_slots(instruction: &Instruction) -> Vec<usize> {
    let discriminator = |name: &str| instruction.data.starts_with(&instruction_discriminator(name));
    let pool_accounts = || instruction.data.get(8).copied().map(usize::from);
    let system_fee = instruction.accounts.get(BUNKER_FEE_MINT).is_some_and(|meta| meta.address == SYSTEM_PROGRAM);

    match instruction.program {
        BUNKER_PROGRAM if discriminator("open") || discriminator("register_wallet") => vec![0],
        BUNKER_PROGRAM if discriminator("execute") => match instruction.data.get(8) {
            Some(1) => {
                vec![BUNKER_FEE_RECIPIENT, if system_fee { BUNKER_SOL_FEE_CHECK } else { BUNKER_TOKEN_FEE_CHECK }]
            }
            _ => vec![BUNKER_EXECUTE_CHECK],
        },
        PRIVATE_EARN if discriminator("execute") => private_slots(EXECUTE_DECLARED, pool_accounts()),
        PRIVATE_EARN if discriminator("execute_private") => private_slots(EXECUTE_PRIVATE_DECLARED, pool_accounts()),
        _ => Vec::new(),
    }
}

/// The ring's payer, first among the pool's accounts, and the check's fee payer after them.
fn private_slots(declared: usize, pool_accounts: Option<usize>) -> Vec<usize> {
    pool_accounts.map_or_else(Vec::new, |pool| vec![declared, declared.saturating_add(pool)])
}

/// A bunker execute's fixed accounts: the bunker, the vault, the registry and the wallet lookup. A
/// paid execute adds the payee and the mint, and a token fee its source, destination and program.
const BUNKER_EXECUTE_CHECK: usize = 4;
const BUNKER_FEE_RECIPIENT: usize = 4;
const BUNKER_FEE_MINT: usize = 5;
const BUNKER_SOL_FEE_CHECK: usize = 6;
const BUNKER_TOKEN_FEE_CHECK: usize = 9;
/// The declared accounts of the ring program's `execute` and `execute_private`.
const EXECUTE_DECLARED: usize = 3;
const EXECUTE_PRIVATE_DECLARED: usize = 6;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
const PRIVATE_EARN: Address = sdp_intents_bunker_text::PRIVATE_EARN_PROGRAM;
