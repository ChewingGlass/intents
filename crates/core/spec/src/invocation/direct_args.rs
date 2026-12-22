//! The borsh `DirectArgs` of the registry's `check_direct_v1`, which a direct op's `Verify` holds
//! after its text. The registry decodes them with Anchor. The step's positions index the tail of
//! `Verify`, its rent cap is zero, and it supplies no instruction and chains no input.

use alloc::vec::Vec;

use super::cursor::ByteCursor;
use super::execute_args::{write_option, LabelHintsView, StepView};
use crate::registry::CHECK_DIRECT_V1;
use crate::{Address, SpecError};

/// `DirectArgs`, with its bytes borrowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectArgsView<'a> {
    pub step: StepView<'a>,
    pub expires_at: u64,
    pub issued_at: u64,
    pub relay_fee: Option<u64>,
    pub labels: Option<LabelHintsView<'a>>,
}

impl<'a> DirectArgsView<'a> {
    /// The whole of `data` must be the arguments.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let args = Self {
            step: StepView::read(&mut cursor)?,
            expires_at: cursor.u64()?,
            issued_at: cursor.u64()?,
            relay_fee: cursor.option_tag()?.then(|| cursor.u64()).transpose()?,
            labels: LabelHintsView::read_option(&mut cursor)?,
        };

        match cursor.rest().is_empty() {
            true => Ok(args),
            false => Err(SpecError::LengthMismatch),
        }
    }

    pub fn bytes(&self) -> Result<Vec<u8>, SpecError> {
        let mut data = Vec::new();
        self.step.write(&mut data)?;
        data.extend_from_slice(&self.expires_at.to_le_bytes());
        data.extend_from_slice(&self.issued_at.to_le_bytes());
        write_option(&mut data, self.relay_fee.map(u64::to_le_bytes));
        LabelHintsView::write_option(self.labels, &mut data)?;

        Ok(data)
    }
}

/// A landed `check_direct_v1`: the authority that the step runs as, and the `DirectArgs` that end
/// the data.
pub struct CheckDirectView<'a> {
    pub authority: Address,
    pub args: DirectArgsView<'a>,
}

impl<'a> CheckDirectView<'a> {
    /// `None` for the data of another instruction.
    pub fn parse(data: &'a [u8]) -> Option<Result<Self, SpecError>> {
        data.strip_prefix(&CHECK_DIRECT_V1[..]).map(Self::fields)
    }

    fn fields(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let _principal = cursor.array::<32>()?;
        let authority = Address(*cursor.array::<32>()?);
        let _calls = cursor.u32_vec()?;
        let _text = cursor.u32_vec()?;

        Ok(Self { authority, args: DirectArgsView::parse(cursor.rest())? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invocation::execute_args::AccountCount;
    use crate::wire::PodU16;

    #[test]
    fn written_direct_args_read_back() {
        let step = StepView {
            intent: b"intent",
            outputs: b"o",
            bumps: &[254],
            builder_bumps: &[],
            rent_cap: 9,
            accounts: &[0, 1, 2],
            chain_len: AccountCount::new(1),
            supplied: b"supplied",
            nested_calls: b"nested",
            builder_program_data: AccountCount::new(1),
            chained: None,
        };
        let entries = [2, 7].map(PodU16::new);
        let labels = LabelHintsView { book: Address([4; 32]), entries: &entries };
        let args = DirectArgsView { step, expires_at: 30, issued_at: 10, relay_fee: Some(5_000), labels: Some(labels) };
        let bytes = args.bytes().unwrap();

        assert_eq!(DirectArgsView::parse(&bytes), Ok(args));
        assert_eq!(DirectArgsView::parse(&[bytes.as_slice(), &[0]].concat()), Err(SpecError::LengthMismatch));

        let (principal, authority) = (Address([1; 32]), Address([2; 32]));
        let check = crate::registry::checks::check_direct_data(&principal, &authority, &[3], b"text", &bytes);
        let landed = check.as_deref().ok().and_then(CheckDirectView::parse).and_then(Result::ok);

        assert_eq!(landed.map(|landed| (landed.authority, landed.args)), Some((authority, args)));
        assert!(CheckDirectView::parse(&bytes).is_none());
    }
}
