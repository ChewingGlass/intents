//! Where a relayed instruction may name the transaction's fee payer. A relayer's key signs the
//! whole transaction, so it signs or pays only where the relay program takes a payer. The Kora
//! gateway and a relayer's wallet read a relay with it (`sdp_intents_client::relay::Relay`), and
//! the programs refuse the same shapes onchain (`sdp-intents-inner-intent`).

use sdp_intents_planner::Instruction;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use crate::bunker::execute_accounts as bunker_execute;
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

/// The accounts where a relay program takes the transaction's payer: the payer of a bunker's
/// `open`, `register_wallet` and `register_key`, the writer of a signature buffer, the payee of a
/// paid execute, and the fee payer of each `begin_inner_intent`, which funds the intent scratch
/// account. A private execute also takes the ring's payer, the first of the pool's accounts.
fn payer_slots(instruction: &Instruction) -> Vec<usize> {
    let discriminator = |name: &str| instruction.data.starts_with(&instruction_discriminator(name));
    let pool_accounts = || instruction.data.get(8).copied().map(usize::from);
    let system_fee =
        instruction.accounts.get(bunker_execute::PAYMENT_MINT).is_some_and(|meta| meta.address == SYSTEM_PROGRAM);

    match instruction.program {
        BUNKER_PROGRAM
            if discriminator("open")
                || discriminator("register_wallet")
                || discriminator("register_key")
                || discriminator("write_signature_buffer")
                || discriminator("close_signature_buffer") =>
        {
            vec![0]
        }
        BUNKER_PROGRAM if discriminator("execute") => match paid_execute(instruction) {
            true => {
                vec![
                    bunker_execute::PAYMENT_RECIPIENT,
                    if system_fee { bunker_execute::SOL_FEE_CHECK } else { bunker_execute::TOKEN_FEE_CHECK },
                ]
            }
            false => vec![bunker_execute::UNPAID_CHECK],
        },
        PRIVATE_EARN if discriminator("execute") => private_slots(EXECUTE_DECLARED, pool_accounts()),
        PRIVATE_EARN if discriminator("execute_private") => private_slots(EXECUTE_PRIVATE_DECLARED, pool_accounts()),
        _ => Vec::new(),
    }
}

/// Whether a bunker's execute pays a relay fee, as its args state after the vault's index.
fn paid_execute(instruction: &Instruction) -> bool {
    let accounts: Vec<Address> = instruction.accounts.iter().map(|meta| meta.address).collect();

    crate::bunker::compact_payload(&instruction.data, &accounts)
        .is_ok_and(|payload| payload.is_some_and(|payload| payload.relay_fee.is_some()))
}

/// The ring's payer, first among the pool's accounts, and the check's fee payer after them.
fn private_slots(declared: usize, pool_accounts: Option<usize>) -> Vec<usize> {
    pool_accounts.map_or_else(Vec::new, |pool| vec![declared, declared.saturating_add(pool)])
}

/// A transaction shape that a relayer's gateway admits: one relay instruction for each step, in
/// order, and each step names the instructions that it accepts. ComputeBudget instructions may
/// stand anywhere. The gateway (`sdp_intents_client::relay::Relay`) and the registry's test of
/// each shape's lamports both read [`RELAY_SHAPES`].
pub struct RelayShape {
    pub program: Address,
    pub steps: &'static [&'static [&'static str]],
}

pub const RELAY_SHAPES: [RelayShape; 4] = [
    RelayShape { program: BUNKER_PROGRAM, steps: &[&["open"], &["register_wallet", "execute"]] },
    RelayShape {
        program: BUNKER_PROGRAM,
        steps: &[&[
            "register_wallet",
            "configure",
            "cancel",
            "scope",
            "execute",
            "write_signature_buffer",
            "close_signature_buffer",
        ]],
    },
    RelayShape { program: BUNKER_PROGRAM, steps: &[&["register_key"], &["register_key"], &["register_key"]] },
    RelayShape {
        program: PRIVATE_EARN,
        steps: &[&["register", "shield_private", "transfer_private", "execute", "execute_private"]],
    },
];

impl RelayShape {
    /// Whether `instructions`, without their ComputeBudget instructions, are this shape.
    pub fn admits(&self, instructions: &[&Instruction]) -> bool {
        instructions.len() == self.steps.len()
            && instructions.iter().zip(self.steps).all(|(instruction, names)| {
                instruction.program == self.program
                    && names.iter().any(|name| instruction.data.starts_with(&instruction_discriminator(name)))
            })
    }
}

/// The declared accounts of the ring program's `execute` and `execute_private`.
const EXECUTE_DECLARED: usize = 3;
const EXECUTE_PRIVATE_DECLARED: usize = 6;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
const PRIVATE_EARN: Address = sdp_intents_bunker_text::PRIVATE_EARN_PROGRAM;

#[cfg(test)]
mod tests {
    use sdp_intents_planner::AccountMeta;
    use sdp_intents_spec::AccountRole;

    use super::*;

    /// A paid execute of vault 0 takes the relayer as its payee and as the check's fee payer, and an
    /// unpaid execute of vault 1 only as the check's fee payer. The fee's tag follows the index.
    #[test]
    fn a_paid_execute_takes_the_payer_as_its_payee() {
        let payer = Address([9; 32]);
        let account = |address| AccountMeta { address, role: AccountRole::Writable };
        let fixed = [Address([1; 32]), Address([2; 32]), Address([3; 32]), BUNKER_PROGRAM, BUNKER_PROGRAM];
        let paid_accounts = fixed.into_iter().chain([payer, SYSTEM_PROGRAM, payer]).map(account).collect();
        let discriminator = instruction_discriminator("execute");
        let paid = Instruction {
            program: BUNKER_PROGRAM,
            accounts: paid_accounts,
            data: [&discriminator[..], &[0, 1], &5_000u64.to_le_bytes(), &[0; 4]].concat(),
        };
        let unpaid_accounts = fixed.into_iter().chain([payer]).map(account).collect();
        let unpaid = Instruction {
            program: BUNKER_PROGRAM,
            accounts: unpaid_accounts,
            data: [&discriminator[..], &[1, 0], &[0; 4]].concat(),
        };

        assert_eq!(misplaced_fee_payer(&paid, &payer), None);
        assert_eq!(misplaced_fee_payer(&unpaid, &payer), None);
        assert_eq!(payer_slots(&unpaid), [bunker_execute::UNPAID_CHECK]);
    }
}
