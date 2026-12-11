//! Where a relayed instruction may name the transaction's fee payer. A relayer's key signs the
//! whole transaction, so it signs or pays only where the relay program takes a payer. The Kora
//! gateway, a relayer's wallet and the verifier module all read a relay with this module
//! (`sdp_intents_client::relay::Relay`). [`PAYER_SLOTS`] states each program's payer slots, and
//! `programs/private-earn/tests/payer_slots.rs` fails when a program's `Accounts` struct disagrees.
//! Onchain, `sdp-intents-inner-intent` keeps an outer signer out of each intent's span.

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

/// Where an instruction takes the transaction's payer, as its program declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayerSlot {
    /// The declared account at this position: a `mut` `Signer` of the instruction's `Accounts`.
    Declared(usize),
    /// The ring's payer, the first of the pool's accounts, which follow `declared` accounts.
    PoolPayer { declared: usize },
    /// The fee payer of `begin_inner_intent`, after `declared` accounts and the pool's accounts.
    /// The args hold the count of the pool's accounts right after the discriminator.
    CheckPayer { declared: usize },
}

/// The payer slots of one relay instruction, by its program and its Anchor name.
pub struct PayerSlots {
    pub program: Address,
    pub instruction: &'static str,
    pub slots: &'static [PayerSlot],
}

/// Every relay instruction that takes the payer, except the bunker's `execute`, whose slots move
/// with its relay fee ([`execute_slots`]). An instruction of [`RELAY_SHAPES`] that this table does
/// not name takes the payer nowhere.
pub const PAYER_SLOTS: [PayerSlots; 9] = [
    PayerSlots { program: BUNKER_PROGRAM, instruction: "open", slots: &[PayerSlot::Declared(0)] },
    PayerSlots { program: BUNKER_PROGRAM, instruction: "register_key", slots: &[PayerSlot::Declared(0)] },
    PayerSlots { program: BUNKER_PROGRAM, instruction: "write_signature_buffer", slots: &[PayerSlot::Declared(0)] },
    PayerSlots { program: BUNKER_PROGRAM, instruction: "close_signature_buffer", slots: &[PayerSlot::Declared(0)] },
    PayerSlots { program: PRIVATE_EARN, instruction: "register", slots: &[PayerSlot::Declared(0)] },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "shield_private",
        slots: &[PayerSlot::PoolPayer { declared: SHIELD_PRIVATE_DECLARED }],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "transfer_private",
        slots: &[PayerSlot::PoolPayer { declared: TRANSFER_PRIVATE_DECLARED }],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "execute",
        slots: &[
            PayerSlot::PoolPayer { declared: EXECUTE_DECLARED },
            PayerSlot::CheckPayer { declared: EXECUTE_DECLARED },
        ],
    },
    PayerSlots {
        program: PRIVATE_EARN,
        instruction: "execute_private",
        slots: &[
            PayerSlot::PoolPayer { declared: EXECUTE_PRIVATE_DECLARED },
            PayerSlot::CheckPayer { declared: EXECUTE_PRIVATE_DECLARED },
        ],
    },
];

impl PayerSlot {
    /// The account's position in `instruction`, or `None` for args without the pool's count.
    fn position(self, instruction: &Instruction) -> Option<usize> {
        match self {
            Self::Declared(at) => Some(at),
            Self::PoolPayer { declared } => Some(declared),
            Self::CheckPayer { declared } => {
                let pool_accounts = instruction.data.get(8).copied().map(usize::from)?;

                declared.checked_add(pool_accounts)
            }
        }
    }
}

/// The accounts where a relay program takes the transaction's payer.
fn payer_slots(instruction: &Instruction) -> Vec<usize> {
    let discriminator = |name: &str| instruction.data.starts_with(&instruction_discriminator(name));
    if instruction.program == BUNKER_PROGRAM && discriminator("execute") {
        return execute_slots(instruction);
    }

    PAYER_SLOTS
        .iter()
        .find(|entry| entry.program == instruction.program && discriminator(entry.instruction))
        .map_or_else(Vec::new, |entry| entry.slots.iter().filter_map(|slot| slot.position(instruction)).collect())
}

/// The bunker's `execute` takes the payer as the check's fee payer after its declared accounts and
/// its payment accounts, and as the payee of a paid execute.
fn execute_slots(instruction: &Instruction) -> Vec<usize> {
    let system_fee =
        instruction.accounts.get(bunker_execute::PAYMENT_MINT).is_some_and(|meta| meta.address == SYSTEM_PROGRAM);

    match paid_execute(instruction) {
        true => vec![
            bunker_execute::PAYMENT_RECIPIENT,
            if system_fee { bunker_execute::SOL_FEE_CHECK } else { bunker_execute::TOKEN_FEE_CHECK },
        ],
        false => vec![bunker_execute::UNPAID_CHECK],
    }
}

/// The depositor of a ring `shield_private`, or `None` for another instruction.
pub fn shield_depositor(instruction: &Instruction) -> Option<Address> {
    let shield = instruction.program == PRIVATE_EARN
        && instruction.data.starts_with(&instruction_discriminator("shield_private"));
    let at = instruction.accounts.len().checked_sub(SHIELD_DEPOSITOR_FROM_END)?;

    shield.then(|| instruction.accounts.get(at)).flatten().filter(|meta| meta.role.signer()).map(|meta| meta.address)
}

/// Whether a bunker's execute pays a relay fee, as its args state after the vault's index.
fn paid_execute(instruction: &Instruction) -> bool {
    let accounts: Vec<Address> = instruction.accounts.iter().map(|meta| meta.address).collect();

    crate::bunker::compact_payload(&instruction.data, &accounts)
        .is_ok_and(|payload| payload.is_some_and(|payload| payload.relay_fee.is_some()))
}

/// A transaction shape that a relayer's gateway admits: one relay instruction for each step, in
/// order, and each step names the instructions that it accepts. ComputeBudget instructions may
/// stand anywhere. The gateway (`sdp_intents_client::relay::Relay`) and the registry's test of
/// each shape's lamports both read [`RELAY_SHAPES`].
pub struct RelayShape {
    pub program: Address,
    pub steps: &'static [&'static [&'static str]],
}

pub const RELAY_SHAPES: [RelayShape; 5] = [
    RelayShape { program: BUNKER_PROGRAM, steps: &[&["open"]] },
    RelayShape { program: BUNKER_PROGRAM, steps: &[&["open"], &["execute"]] },
    RelayShape {
        program: BUNKER_PROGRAM,
        steps: &[&["cancel", "execute", "write_signature_buffer", "close_signature_buffer"]],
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

/// The declared accounts of the ring program's instructions that take the pool's accounts after
/// them.
pub const EXECUTE_DECLARED: usize = 3;
pub const EXECUTE_PRIVATE_DECLARED: usize = 6;
pub const SHIELD_PRIVATE_DECLARED: usize = 4;
/// `shield_private`'s depositor, which co-signs it, is this many accounts before the end: the
/// authority of the deposit leg, as the ring program reads it (`ShieldDepositor::from_leg`).
pub const SHIELD_DEPOSITOR_FROM_END: usize = 3;
pub const TRANSFER_PRIVATE_DECLARED: usize = 5;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
pub const PRIVATE_EARN: Address = sdp_intents_bunker_text::PRIVATE_EARN_PROGRAM;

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
        let fixed =
            [Address([1; 32]), Address([2; 32]), Address([3; 32]), BUNKER_PROGRAM, BUNKER_PROGRAM, Address([4; 32])];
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

    /// A ring instruction of `accounts` accounts, with the payer as a writable signer at `payer_at`
    /// and a pool of `pool_accounts` accounts in its args.
    fn ring_instruction(name: &str, pool_accounts: u8, accounts: usize, payer_at: usize) -> Instruction {
        let payer = Address([9; 32]);
        let account = |at: usize| match at == payer_at {
            true => AccountMeta { address: payer, role: AccountRole::WritableSigner },
            false => AccountMeta { address: Address([1; 32]), role: AccountRole::Writable },
        };

        Instruction {
            program: PRIVATE_EARN,
            accounts: (0..accounts).map(account).collect(),
            data: [&instruction_discriminator(name)[..], &[pool_accounts], &[0; 8]].concat(),
        }
    }

    /// Each ring instruction takes the payer at its slots and refuses it at every other account.
    #[test]
    fn each_ring_instruction_takes_the_payer_only_at_its_slots() {
        let pool = 3;
        let cases: [(&str, usize, &[usize]); 5] = [
            ("register", 4, &[0]),
            ("shield_private", SHIELD_PRIVATE_DECLARED + 5, &[SHIELD_PRIVATE_DECLARED]),
            ("transfer_private", TRANSFER_PRIVATE_DECLARED + 5, &[TRANSFER_PRIVATE_DECLARED]),
            ("execute", EXECUTE_DECLARED + 6, &[EXECUTE_DECLARED, EXECUTE_DECLARED + 3]),
            (
                "execute_private",
                EXECUTE_PRIVATE_DECLARED + 6,
                &[EXECUTE_PRIVATE_DECLARED, EXECUTE_PRIVATE_DECLARED + 3],
            ),
        ];

        for (name, accounts, slots) in cases {
            for at in 0..accounts {
                let misplaced = misplaced_fee_payer(&ring_instruction(name, pool, accounts, at), &Address([9; 32]));
                let expected = (!slots.contains(&at)).then_some(at);

                assert_eq!(misplaced, expected, "{name} with the payer at {at}");
            }
        }
    }

    /// A ring instruction that the table does not name, such as `init_users`, takes the payer nowhere.
    #[test]
    fn an_unlisted_ring_instruction_takes_no_payer() {
        let instruction = ring_instruction("init_users", 0, 3, 0);

        assert_eq!(misplaced_fee_payer(&instruction, &Address([9; 32])), Some(0));
    }

    /// A shield's depositor is its third account from the end, and only when it signs.
    #[test]
    fn a_shield_names_its_depositor_third_from_the_end() {
        let depositor = Address([9; 32]);
        let shield = ring_instruction("shield_private", 0, SHIELD_PRIVATE_DECLARED + 5, SHIELD_PRIVATE_DECLARED + 2);
        assert_eq!(shield_depositor(&shield), Some(depositor));

        let unsigned = ring_instruction("shield_private", 0, SHIELD_PRIVATE_DECLARED + 5, 0);
        assert_eq!(shield_depositor(&unsigned), None);
        let transfer =
            ring_instruction("transfer_private", 0, TRANSFER_PRIVATE_DECLARED + 5, TRANSFER_PRIVATE_DECLARED + 2);
        assert_eq!(shield_depositor(&transfer), None);
    }
}
