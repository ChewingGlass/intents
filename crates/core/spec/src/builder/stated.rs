//! The build of a stated intent, which a recipe's builder takes as `{builder.intent}` (`DESIGN.md`,
//! 4.7). A builder under CPI returns only a hash, so the planner builds the stated intent at the top
//! level and passes the result. The recipe's builder checks it against the stated intent's own
//! builder, and the registry renders the stated intent's message from its outputs.
//!
//! allow-verbose: the planner writes these bytes, and a builder and the registry read them.
//!
//! A build is four lists, each behind a `u32` count of items: the instruction section in compact form
//! (`compact.rs`), the builder's bumps, the accounts of its last `MoreAccounts` round in 32 bytes
//! each, and the outputs in borsh. A static recipe's build has only outputs.

use crate::SpecError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatedBuild<'a> {
    pub section: &'a [u8],
    pub bumps: &'a [u8],
    pub extra_accounts: &'a [[u8; 32]],
    pub outputs: &'a [u8],
}

impl<'a> StatedBuild<'a> {
    /// The build of a stated intent. Nothing may follow it.
    pub fn read(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut reader = Lists(bytes);
        let build = reader.build()?;

        match reader.0.is_empty() {
            true => Ok(build),
            false => Err(SpecError::LengthMismatch),
        }
    }
}

struct Lists<'a>(&'a [u8]);

impl<'a> Lists<'a> {
    /// `item_len` bytes for each item that the `u32` count names.
    fn list(&mut self, item_len: usize) -> Result<&'a [u8], SpecError> {
        let (count, rest) = self.0.split_first_chunk::<4>().ok_or(SpecError::Truncated)?;
        let len = usize::try_from(u32::from_le_bytes(*count))
            .ok()
            .and_then(|count| count.checked_mul(item_len))
            .ok_or(SpecError::OutOfBounds)?;
        let (items, rest) = rest.split_at_checked(len).ok_or(SpecError::Truncated)?;
        self.0 = rest;

        Ok(items)
    }

    fn build(&mut self) -> Result<StatedBuild<'a>, SpecError> {
        let section = self.list(1)?;
        let bumps = self.list(1)?;
        let (extra_accounts, []) = self.list(32)?.as_chunks::<32>() else { return Err(SpecError::Truncated) };
        let outputs = self.list(1)?;

        Ok(StatedBuild { section, bumps, extra_accounts, outputs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(bytes: &[u8], item_len: usize) -> Vec<u8> {
        [&u32::try_from(bytes.len().checked_div(item_len).unwrap()).unwrap().to_le_bytes()[..], bytes].concat()
    }

    fn build(outputs: &[u8]) -> Vec<u8> {
        [listed(&[7], 1), listed(&[255], 1), listed(&[9; 32], 32), listed(outputs, 1)].concat()
    }

    #[test]
    fn reads_a_build_and_refuses_trailing_bytes() {
        let bytes = build(&[1, 2]);
        let read = StatedBuild::read(&bytes).unwrap();

        assert_eq!(read, StatedBuild { section: &[7], bumps: &[255], extra_accounts: &[[9; 32]], outputs: &[1, 2] });
        assert_eq!(StatedBuild::read(&[bytes.as_slice(), &[0]].concat()), Err(SpecError::LengthMismatch));
        assert_eq!(StatedBuild::read(&bytes[..bytes.len() - 1]), Err(SpecError::Truncated));
    }
}
