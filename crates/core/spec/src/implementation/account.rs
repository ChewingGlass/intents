use bytemuck::{CheckedBitPattern, NoUninit};

use super::entries::{AccountFlags, AccountV1};
use crate::wire::{Accounts, Checked, ImplementationAddresses, Index, PodU16, Range, Seeds, Zero2, Zero4, Zero5};
use crate::{AccountRole, SpecError, Text, ValueRef};

/// Where an account's address comes from, as an account stores it. A new source is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum AddressSource {
    Value {
        value: ValueRef,
        zero: Zero4,
    } = 1,
    Static {
        address: Index<ImplementationAddresses>,
        zero: Zero5,
    } = 2,
    Pda {
        program: ValueRef,
        seeds: Range<Seeds>,
        zero: Zero2,
    } = 3,
    Ata {
        owner: ValueRef,
        mint: ValueRef,
        token_program: ValueRef,
    } = 4,
    /// The 32 bytes at `offset` in an earlier account, which `owner` must own.
    AccountBytes {
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: PodU16,
        zero: Zero2,
    } = 5,
}

const _: () = assert!(core::mem::size_of::<AddressSource>() == 7);

impl AddressSource {
    pub fn value(value: ValueRef) -> Self {
        Self::Value { value, zero: Zero4::default() }
    }

    pub fn static_address(address: Index<ImplementationAddresses>) -> Self {
        Self::Static { address, zero: Zero5::default() }
    }

    pub fn pda(program: ValueRef, seeds: Range<Seeds>) -> Self {
        Self::Pda { program, seeds, zero: Zero2::default() }
    }

    pub fn account_bytes(account: Index<Accounts>, owner: Index<ImplementationAddresses>, offset: u16) -> Self {
        Self::AccountBytes { account, owner, offset: PodU16::new(offset), zero: Zero2::default() }
    }
}

impl AccountV1 {
    pub fn new(name: Text, role: AccountRole, address: AddressSource) -> Self {
        let flags = AccountFlags::empty()
            .with(AccountFlags::WRITABLE, role.writable())
            .with(AccountFlags::SIGNER, role.signer());

        Self { name, flags, address: Checked::new(address) }
    }

    pub fn writable(&self) -> bool {
        self.flags.contains(AccountFlags::WRITABLE)
    }

    pub fn signer(&self) -> bool {
        self.flags.contains(AccountFlags::SIGNER)
    }

    pub fn stated_payer(&self) -> bool {
        self.flags.contains(AccountFlags::STATED_PAYER)
    }

    pub fn with_stated_payer(self) -> Self {
        Self { flags: self.flags | AccountFlags::STATED_PAYER, ..self }
    }

    pub fn result(&self) -> bool {
        self.flags.contains(AccountFlags::RESULT)
    }

    pub fn with_result(self) -> Self {
        Self { flags: self.flags | AccountFlags::RESULT, ..self }
    }

    #[inline]
    pub fn address(&self) -> Result<AddressSource, SpecError> {
        self.address.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(index: u8) -> ValueRef {
        ValueRef::Input(Index::new(index))
    }

    #[test]
    fn refuses_unknown_sources_and_stray_padding_bytes() {
        let unknown = Checked::<AddressSource, 7>::from_bytes([9, 0, 0, 0, 0, 0, 0]);
        let stray = Checked::<AddressSource, 7>::from_bytes([2, 2, 0, 0, 0, 0, 7]);

        assert_eq!(unknown.get(), Err(SpecError::BadCode));
        assert_eq!(stray.get(), Err(SpecError::BadCode));
    }

    #[test]
    fn encoding_then_decoding_gives_the_same_source() {
        let sources = [
            AddressSource::value(input(4)),
            AddressSource::static_address(Index::new(7)),
            AddressSource::pda(input(1), Range::new(2, 3)),
            AddressSource::Ata { owner: input(0), mint: input(2), token_program: input(5) },
            AddressSource::account_bytes(Index::new(1), Index::new(0), 300),
        ];

        sources.into_iter().for_each(|source| {
            let account = AccountV1::new(Text::default(), AccountRole::Writable, source);

            assert_eq!(account.address(), Ok(source));
            assert!(account.writable() && !account.signer());
        });
    }
}
