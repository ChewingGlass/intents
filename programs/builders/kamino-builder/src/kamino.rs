//! The Kamino programs, and the conversions to the `solana-pubkey` 2 keys and the
//! `solana-instruction` 2 instructions of the interface crates. Both convert through 32-byte arrays.

use alloc::vec::Vec;

use intents_builder::outputs;
use intents_builder::{AccountRole, Build, BuildError, Meta};
use pinocchio::address::Address;
use solana_instruction_2::{AccountMeta, Instruction};
use solana_pubkey::Pubkey;

pub(crate) const KVAULT: Address = Address::new_from_array(kvault_interface::KVAULT_PROGRAM_ID.to_bytes());
pub(crate) const KLEND: Address = Address::new_from_array(kvault_interface::KLEND_PROGRAM_ID.to_bytes());

pub(crate) fn pubkey(address: &Address) -> Pubkey {
    Pubkey::new_from_array(address.to_bytes())
}

outputs! {
    /// The outputs of a deposit and of a withdrawal.
    pub(crate) struct ShareMintOutputs {
        pub(crate) share_mint: Address,
    }
}

pub(crate) fn address(pubkey: &Pubkey) -> Address {
    Address::new_from_array(pubkey.to_bytes())
}

/// Adds an instruction of an interface crate to the build.
pub(crate) fn push(build: &mut Build<'_>, instruction: &Instruction) -> Result<(), BuildError> {
    let accounts: Vec<Meta> = instruction.accounts.iter().map(meta).collect();

    build.instruction(&address(&instruction.program_id), &accounts, &instruction.data)
}

fn meta(account: &AccountMeta) -> Meta {
    Meta::with_role(&address(&account.pubkey), AccountRole::new(account.is_writable, account.is_signer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_constants_are_their_addresses() {
        assert_eq!(KVAULT, Address::from_str_const("KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd"));
        assert_eq!(KLEND, Address::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"));
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(ShareMintOutputs::FIELDS, "chewing.glass/vault.deposit");
        assert_outputs(ShareMintOutputs::FIELDS, "chewing.glass/vault.withdraw");
    }
}
