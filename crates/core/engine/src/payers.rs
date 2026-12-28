//! The payers of a plan and where an instruction may name them. A payer funds the accounts that
//! the transaction creates, so an instruction names it only in a funder slot: the account that a
//! System or an associated token account create takes as the funder, or a slot that the approved
//! implementation declares. A payer in any other slot could lose lamports to the program that the
//! instruction calls. The planner and the registry's `execute` read the slots here.

#[cfg(not(target_os = "solana"))]
use intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use intents_spec::{AccountPosition, Address};

use crate::ASSOCIATED_TOKEN_PROGRAM;

pub const SYSTEM_PROGRAM: Address = Address([0; 32]);
const CREATE_ACCOUNT: [u8; 4] = [0, 0, 0, 0];
pub const TRANSFER: [u8; 4] = [2, 0, 0, 0];
const CREATE_ACCOUNT_WITH_SEED: [u8; 4] = [3, 0, 0, 0];
const ALLOCATE: [u8; 4] = [8, 0, 0, 0];
const ALLOCATE_WITH_SEED: [u8; 4] = [9, 0, 0, 0];
/// `CreateAccount`, `Transfer` and `CreateAccountWithSeed` take the funder first. A transfer funds
/// an account that the next instruction allocates, with a seed or without, which works when someone
/// sent lamports to the address first. [`system_funding`] bounds what a payer spends in each.
const SYSTEM_FUNDED: [[u8; 4]; 3] = [CREATE_ACCOUNT, TRANSFER, CREATE_ACCOUNT_WITH_SEED];

/// A System instruction's data and the addresses of its accounts.
#[derive(Clone, Copy)]
pub struct SystemCall<'c> {
    pub data: &'c [u8],
    pub accounts: &'c [Address],
}

/// What the funder of a System funder slot spends, and the space of the account that it funds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemFunding {
    pub lamports: u64,
    pub space: u64,
}

/// The funding of a System create, or of a transfer whose recipient `next` allocates.
/// `None` for any other call. A payer in a System funder slot of a planned span spends at most the
/// rent-exempt minimum of the space, so it funds rent and nothing more (F33).
pub fn system_funding(call: SystemCall<'_>, next: Option<SystemCall<'_>>) -> Option<SystemFunding> {
    let (tag, rest) = call.data.split_first_chunk::<4>()?;

    match *tag {
        CREATE_ACCOUNT => {
            let (lamports, rest) = read_u64(rest)?;
            let (space, _) = read_u64(rest)?;

            Some(SystemFunding { lamports, space })
        }
        CREATE_ACCOUNT_WITH_SEED => {
            let (lamports, rest) = read_u64(skip_seed(rest.get(32..)?)?)?;
            let (space, _) = read_u64(rest)?;

            Some(SystemFunding { lamports, space })
        }
        TRANSFER => {
            let (lamports, _) = read_u64(rest)?;
            let next = next?;
            let (next_tag, next_rest) = next.data.split_first_chunk::<4>()?;
            let space = match *next_tag {
                ALLOCATE => read_u64(next_rest)?.0,
                ALLOCATE_WITH_SEED => read_u64(skip_seed(next_rest.get(32..)?)?)?.0,
                _ => return None,
            };

            (next.accounts.first() == call.accounts.get(1)).then_some(SystemFunding { lamports, space })
        }
        _ => None,
    }
}

fn read_u64(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (value, rest) = bytes.split_first_chunk::<8>()?;

    Some((u64::from_le_bytes(*value), rest))
}

/// The bytes after a seed: its `u64` length, then the seed.
fn skip_seed(bytes: &[u8]) -> Option<&[u8]> {
    let (len, rest) = read_u64(bytes)?;

    rest.get(usize::try_from(len).ok()?..)
}

/// A funder slot that an implementation declares, with its program resolved: a payer
/// may stand at account `account` of an instruction of `program` whose data starts with
/// `data_prefix`. The accounts that the instruction creates may hold at most `prefund_lamports`
/// together above their rent-exempt minimums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunderSlot<'d> {
    pub program: Address,
    pub data_prefix: &'d [u8],
    pub account: AccountPosition,
    pub prefund_lamports: u64,
}

impl FunderSlot<'_> {
    fn holds(&self, program: &Address, data: &[u8], index: usize) -> bool {
        self.program == *program && usize::from(self.account) == index && data.starts_with(self.data_prefix)
    }
}

/// Whether account `index` of an instruction of `program` with `data` funds an account that the
/// instruction creates: the funder of a System or an associated token account create, or a slot
/// in `declared`.
pub fn is_funder_slot(declared: &[FunderSlot<'_>], program: &Address, data: &[u8], index: usize) -> bool {
    let system_create = *program == SYSTEM_PROGRAM && SYSTEM_FUNDED.iter().any(|tag| data.starts_with(tag));
    let ata_create = *program == ASSOCIATED_TOKEN_PROGRAM && matches!(data, [] | [0] | [1]);

    ((system_create || ata_create) && index == 0) || declared.iter().any(|slot| slot.holds(program, data, index))
}

/// The most lamports above the rent-exempt minimums that a payer at account `index` lets the
/// instruction put in the accounts that it creates. A slot that no declaration holds allows none.
#[cfg(not(target_os = "solana"))]
pub fn declared_prefund(declared: &[FunderSlot<'_>], program: &Address, data: &[u8], index: usize) -> u64 {
    declared.iter().filter(|slot| slot.holds(program, data, index)).map(|slot| slot.prefund_lamports).max().unwrap_or(0)
}

/// The fee payer and the rent payer of the plan that holds the intent. A builder names the rent payer with a placeholder,
/// and never names the fee payer. Under CPI it writes the rent payer's address in place of the placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Payers<'a> {
    pub fee: &'a Address,
    pub rent: &'a Address,
}

impl<'a> Payers<'a> {
    pub fn pays(&self, address: &Address) -> bool {
        address == self.fee || address == self.rent
    }

    /// Each payer that is no signer input, once. Rule 5 of `DESIGN.md` 4.5 gives it the guards of
    /// a signer input under `noOtherOutflows`.
    pub fn measured<'s>(&self, signer_inputs: &'s [Address]) -> impl Iterator<Item = &'a Address> + 's
    where
        'a: 's,
    {
        let rent = Some(self.rent).filter(|rent| rent != &self.fee);

        [Some(self.fee), rent].into_iter().flatten().filter(move |payer| !signer_inputs.contains(payer))
    }

    /// The rent payer for the placeholder, or the address itself for any other address.
    #[cfg(not(target_os = "solana"))]
    pub fn replace_placeholder<'b>(&self, address: &'b Address) -> &'b Address
    where
        'a: 'b,
    {
        if *address == PAYER_RENT_PLACEHOLDER {
            return self.rent;
        }

        address
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn a_funder_slot_needs_its_program_its_data_and_its_index() {
        let program = Address([6; 32]);
        let create = [0x30, 0xfa, 0x4e, 0xa8, 0xd0, 0xe2, 0xda, 0xd3, 7];
        let declared = [FunderSlot {
            program,
            data_prefix: &create[..8],
            account: AccountPosition::new(3),
            prefund_lamports: 500,
        }];

        assert!(is_funder_slot(&[], &SYSTEM_PROGRAM, &[0, 0, 0, 0, 9], 0));
        assert!(is_funder_slot(&[], &SYSTEM_PROGRAM, &[2, 0, 0, 0, 9], 0));
        assert!(!is_funder_slot(&[], &SYSTEM_PROGRAM, &[2, 0, 0, 0], 1));
        assert!(!is_funder_slot(&[], &SYSTEM_PROGRAM, &[8, 0, 0, 0], 0), "an allocate funds no account");
        assert!(!is_funder_slot(&[], &SYSTEM_PROGRAM, &[0, 0, 0, 0], 1));
        assert!(is_funder_slot(&[], &ASSOCIATED_TOKEN_PROGRAM, &[1], 0));
        assert!(!is_funder_slot(&[], &ASSOCIATED_TOKEN_PROGRAM, &[2], 0));
        assert!(is_funder_slot(&declared, &program, &create, 3));
        assert!(!is_funder_slot(&[], &program, &create, 3), "an undeclared slot holds no payer");
        assert!(!is_funder_slot(&declared, &program, &create, 2));
        assert!(!is_funder_slot(&declared, &program, &[0; 9], 3));
        assert!(!is_funder_slot(&declared, &SYSTEM_PROGRAM, &create, 3));
        assert_eq!(declared_prefund(&declared, &program, &create, 3), 500);
        assert_eq!(declared_prefund(&declared, &program, &create, 2), 0);
        assert_eq!(declared_prefund(&[], &SYSTEM_PROGRAM, &[0, 0, 0, 0, 9], 0), 0, "a System create prefunds nothing");
    }

    #[test]
    fn a_payer_transfer_funds_only_the_account_that_the_next_instruction_allocates() {
        let (account, other, base) = (Address([4; 32]), Address([5; 32]), Address([6; 32]));
        let transfer = [&TRANSFER[..], &2_282_880u64.to_le_bytes()].concat();
        let allocate =
            [&ALLOCATE_WITH_SEED[..], &base.0, &4u64.to_le_bytes(), b"seed", &200u64.to_le_bytes(), &[7; 32]].concat();
        let call = SystemCall { data: &transfer, accounts: &[Address([1; 32]), account] };
        let allocates = SystemCall { data: &allocate, accounts: &[account, base] };
        let allocates_another = SystemCall { data: &allocate, accounts: &[other, base] };

        assert_eq!(system_funding(call, Some(allocates)), Some(SystemFunding { lamports: 2_282_880, space: 200 }));
        assert_eq!(system_funding(call, Some(allocates_another)), None);
        assert_eq!(system_funding(call, None), None);

        let allocate = [&ALLOCATE[..], &82u64.to_le_bytes()].concat();
        let allocates = SystemCall { data: &allocate, accounts: &[account] };
        let allocates_another = SystemCall { data: &allocate, accounts: &[other] };
        assert_eq!(system_funding(call, Some(allocates)), Some(SystemFunding { lamports: 2_282_880, space: 82 }));
        assert_eq!(system_funding(call, Some(allocates_another)), None);
    }

    #[test]
    fn reads_the_lamports_and_space_of_a_create() {
        let owner = [7; 32];
        let create = [&CREATE_ACCOUNT[..], &890_880u64.to_le_bytes(), &0u64.to_le_bytes(), &owner].concat();
        let seeded = [
            &CREATE_ACCOUNT_WITH_SEED[..],
            &[6; 32],
            &3u64.to_le_bytes(),
            b"abc",
            &1_461_600u64.to_le_bytes(),
            &82u64.to_le_bytes(),
            &owner,
        ]
        .concat();
        let call = |data| SystemCall { data, accounts: &[] };

        assert_eq!(system_funding(call(&create), None), Some(SystemFunding { lamports: 890_880, space: 0 }));
        assert_eq!(system_funding(call(&seeded), None), Some(SystemFunding { lamports: 1_461_600, space: 82 }));
        assert_eq!(system_funding(call(&[8, 0, 0, 0]), None), None);
    }

    #[test]
    fn measures_each_payer_that_is_no_signer_input_once() {
        let (fee, rent, signer) = (Address([1; 32]), Address([2; 32]), Address([3; 32]));
        let measured = |payers: Payers<'_>, inputs: &[Address]| payers.measured(inputs).copied().collect::<Vec<_>>();

        assert_eq!(measured(Payers { fee: &fee, rent: &rent }, &[signer]), [fee, rent]);
        assert_eq!(measured(Payers { fee: &fee, rent: &fee }, &[]), [fee]);
        assert_eq!(measured(Payers { fee: &fee, rent: &rent }, &[rent]), [fee]);
        assert_eq!(measured(Payers { fee: &signer, rent: &signer }, &[signer]), []);
    }

    #[test]
    fn maps_the_placeholder_to_the_rent_payer() {
        let fee = Address([1; 32]);
        let rent = Address([2; 32]);
        let payers = Payers { fee: &fee, rent: &rent };

        assert_eq!(payers.replace_placeholder(&PAYER_RENT_PLACEHOLDER), &rent);
        assert_eq!(payers.replace_placeholder(&fee), &fee);
    }
}
