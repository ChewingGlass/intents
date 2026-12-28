//! The one reader of an account field, for a computed node and for a measured output. It copies
//! nothing. A wrong owner and data that ends before the field are errors, and no byte is filled in.

use intents_spec::wire::Accounts;
use intents_spec::{Address, Index};

use crate::EngineError;

/// The bytes at `offset` of implementation account `account`, which program `owner` must own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountField<'a> {
    pub account: Index<Accounts>,
    pub owner: &'a Address,
    pub offset: usize,
    pub len: usize,
}

impl AccountField<'_> {
    /// The field in `data`, the data of an account that `owner` owns.
    #[inline]
    pub fn read<'d>(&self, data: &'d [u8], owner: &Address) -> Result<&'d [u8], EngineError> {
        if owner != self.owner {
            return Err(EngineError::WrongOwner { account: self.account });
        }

        let short = EngineError::ShortData { account: self.account };
        let end = self.offset.checked_add(self.len).ok_or(short)?;

        data.get(self.offset..end).ok_or(short)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const OWNER: Address = Address([7; 32]);

    fn field(offset: usize, len: usize) -> AccountField<'static> {
        AccountField { account: Index::new(2), owner: &OWNER, offset, len }
    }

    #[test]
    fn another_owner_is_refused() {
        let read = field(0, 1).read(&[1], &Address([8; 32]));

        assert_eq!(read, Err(EngineError::WrongOwner { account: Index::new(2) }));
    }

    proptest! {
        #[test]
        fn arbitrary_input_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..64),
            offset in any::<usize>(),
            len in any::<usize>(),
            same_owner in any::<bool>(),
        ) {
            let owner = if same_owner { OWNER } else { Address([0; 32]) };
            let read = field(offset, len).read(&data, &owner);

            prop_assert!(read.is_err() || read.is_ok_and(|bytes| bytes.len() == len));
        }

        #[test]
        fn a_written_value_reads_back(
            before in proptest::collection::vec(any::<u8>(), 0..40),
            value in any::<u128>(),
            len in 1usize..=16,
            after in proptest::collection::vec(any::<u8>(), 0..8),
        ) {
            let written = value.to_le_bytes();
            let written = written.get(..len).unwrap_or_default();
            let data = [&before[..], written, &after[..]].concat();

            prop_assert_eq!(field(before.len(), len).read(&data, &OWNER), Ok(written));
        }

        #[test]
        fn one_byte_short_is_an_error(offset in 0usize..40, len in 1usize..=16) {
            let data = vec![0; offset.saturating_add(len).saturating_sub(1)];
            let short = EngineError::ShortData { account: Index::new(2) };

            prop_assert_eq!(field(offset, len).read(&data, &OWNER), Err(short));
        }
    }
}
