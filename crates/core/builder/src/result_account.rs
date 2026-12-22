//! The result account: the PDA `["result", rent payer]` of the builder program, which the registry
//! passes writable in `execute`. The first build allocates it, and each later build writes over it.
//! The registry funds it first, so the library only allocates and assigns it.

use intents_spec::builder::{RESULT_ACCOUNT_LEN, RESULT_SEED};
use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::cpi::{invoke_signed, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::programs::SYSTEM;
use crate::BuildError;

const ASSIGN: u32 = 1;
const ALLOCATE: u32 = 8;

/// The result account's position among the accounts that the library sees, and its bump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResultSlot {
    pub position: usize,
    pub bump: u8,
}

/// An account of the builder call, as the choice of the result account reads it.
#[derive(Clone, Copy)]
pub(crate) struct PassedRole<'v> {
    pub address: &'v Address,
    pub writable: bool,
}

/// The writable account at the PDA `["result", rent_payer]` of `program`. A caller that passes no
/// writable account, such as `begin_inner_intent`, costs no derivation.
pub(crate) fn find<'v>(
    accounts: impl Iterator<Item = PassedRole<'v>> + Clone,
    program: &Address,
    rent_payer: &Address,
) -> Option<ResultSlot> {
    if !accounts.clone().any(|account| account.writable) {
        return None;
    }

    let (address, bump) = Address::try_find_program_address(&[RESULT_SEED, rent_payer.as_ref()], program)?;
    let position = accounts.into_iter().position(|account| account.writable && *account.address == address)?;

    Some(ResultSlot { position, bump })
}

/// Allocates the account and assigns it to `program` when it is empty and owned by System. Returns
/// whether `program` owns it, so the build writes only into its own account.
pub(crate) fn claim(
    account: &AccountView,
    slot: ResultSlot,
    program: &Address,
    rent_payer: &Address,
) -> Result<bool, BuildError> {
    if crate::account::is_uninitialized(account) {
        let bump = [slot.bump];
        let seeds = [Seed::from(RESULT_SEED), Seed::from(rent_payer.as_ref()), Seed::from(&bump)];
        let metas = [InstructionAccount::writable_signer(account.address())];

        let space = u64::try_from(RESULT_ACCOUNT_LEN).map_err(|_| BuildError::TooLarge)?;
        let allocate = [&ALLOCATE.to_le_bytes()[..], &space.to_le_bytes()].concat();
        let assign = [&ASSIGN.to_le_bytes()[..], program.as_ref()].concat();

        for data in [allocate, assign] {
            let instruction = InstructionView { program_id: &SYSTEM, data: &data, accounts: &metas };
            invoke_signed(&instruction, &[account], &[Signer::from(&seeds)])
                .map_err(|_| BuildError::ScratchBorrowed)?;
        }
    }

    // allow-account-check: the builder allocates the account in this instruction
    Ok(account.owned_by(program))
}

#[cfg(test)]
mod tests {
    use bytemuck::bytes_of;
    use intents_spec::builder::{ResultKind, ResultPointerV1};
    use intents_spec::wire::PodU32;

    use super::*;
    use crate::layout::pointer;

    const PROGRAM: Address = Address::new_from_array([1; 32]);
    const RENT_PAYER: Address = Address::new_from_array([2; 32]);
    const OTHER: Address = Address::new_from_array([3; 32]);

    fn result_address() -> Address {
        Address::find_program_address(&[RESULT_SEED, RENT_PAYER.as_ref()], &PROGRAM).0
    }

    fn choose(accounts: &[(Address, bool)]) -> Option<usize> {
        let roles = accounts.iter().map(|(address, writable)| PassedRole { address, writable: *writable });

        find(roles, &PROGRAM, &RENT_PAYER).map(|slot| slot.position)
    }

    /// Only the writable account at the result PDA of the rent payer is the result account. A
    /// readonly one, as `begin_inner_intent` passes it, leaves the result in return data.
    #[test]
    fn the_result_account_is_the_writable_result_pda() {
        let result = result_address();

        assert_eq!(choose(&[(OTHER, false), (result, true)]), Some(1));
        assert_eq!(choose(&[(OTHER, false), (result, false)]), None);
        assert_eq!(choose(&[(OTHER, true), (result, false)]), None);
        assert_eq!(choose(&[(RENT_PAYER, true)]), None);
    }

    /// The registry reads the result at offset 0 of the account at `account_index`, for `len` bytes.
    #[test]
    fn the_pointer_names_the_account_and_the_length() {
        let written = pointer(ResultKind::Built, 9, 1_300).unwrap();
        let expected = ResultPointerV1 {
            kind: ResultKind::Built.into(),
            account_index: 9,
            offset: PodU32::new(0),
            len: PodU32::new(1_300),
        };

        assert_eq!(written, expected);
        assert_eq!(bytes_of(&written), [1, 9, 0, 0, 0, 0, 0x14, 0x05, 0, 0]);
    }
}
