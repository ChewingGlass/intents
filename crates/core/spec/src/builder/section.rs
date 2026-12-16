//! The writer of the instruction section. A builder writes the section, the registry writes it from
//! the instructions that ran to compare them, and `message_form` writes it to hash a message.

use bytemuck::bytes_of;

use super::stored::{AccountMetaV1, InstructionHeaderV1};
use crate::wire::PodU16;
use crate::Address;

/// Writes one instruction to `write`: its header, each account, then its data. It fails with
/// `too_large` when the instruction names more than 255 accounts or holds more than 65,535 bytes.
pub fn write_instruction<E>(
    write: &mut impl FnMut(&[u8]),
    program: Address,
    accounts: impl ExactSizeIterator<Item = Result<AccountMetaV1, E>>,
    data: &[u8],
    too_large: impl FnOnce() -> E,
) -> Result<(), E> {
    let (Ok(num_accounts), Ok(data_len)) = (u8::try_from(accounts.len()), u16::try_from(data.len())) else {
        return Err(too_large());
    };

    write(bytes_of(&InstructionHeaderV1 { program, num_accounts, data_len: PodU16::new(data_len) }));

    for account in accounts {
        write(bytes_of(&account?));
    }

    write(data);

    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    #[test]
    fn writes_the_header_each_account_and_the_data() {
        let mut bytes = Vec::new();
        let meta = AccountMetaV1 { address: Address([2; 32]), role: crate::AccountRole::Writable.into() };
        let accounts = [Ok::<_, ()>(meta)].into_iter();

        write_instruction(&mut |piece| bytes.extend_from_slice(piece), Address([1; 32]), accounts, &[7, 8], || ())
            .unwrap();

        let header = InstructionHeaderV1 { program: Address([1; 32]), num_accounts: 1, data_len: PodU16::new(2) };
        assert_eq!(bytes, [bytes_of(&header), bytes_of(&meta), &[7, 8]].concat());
    }

    #[test]
    fn refuses_an_instruction_that_its_header_cannot_count() {
        let mut bytes = Vec::new();
        let meta = AccountMetaV1::default();
        let many = core::iter::repeat_n(Ok::<_, ()>(meta), 256);

        assert_eq!(
            write_instruction(&mut |piece| bytes.extend_from_slice(piece), Address::default(), many, &[], || ()),
            Err(())
        );
        assert!(bytes.is_empty());
    }
}
