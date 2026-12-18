//! The borsh `DirectArgs` of the registry's `check_direct_v1`, which a direct op's `Verify` holds
//! after its text. The registry decodes them with Anchor. The step's positions index the tail of
//! `Verify`, its rent cap is zero and it supplies no instruction.

use intents_planner::PlannedLabels;
use intents_registry_client::borsh_bytes;
use intents_spec::invocation::cursor::ByteCursor;
use intents_spec::invocation::execute_args::{skip_nested, AccountCount, LabelHintsView, StepView};
use intents_spec::registry::CHECK_DIRECT_V1;
use intents_spec::{Address, SpecError};

use super::CallError;

/// `DirectArgs`, borrowed from the data of `Verify`.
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
        let intent = cursor.u32_vec()?;
        let outputs = cursor.u32_vec()?;
        let bumps = cursor.u32_vec()?;
        let builder_bumps = cursor.u32_vec()?;
        let rent_cap = cursor.u64()?;
        let accounts = cursor.u32_vec()?;
        let chain_len = AccountCount::new(cursor.byte()?);
        let supplied = cursor.u32_vec()?;
        let before_nested = cursor;
        skip_nested(&mut cursor)?;
        let nested_len = before_nested.rest().len().checked_sub(cursor.rest().len()).ok_or(SpecError::Truncated)?;
        let nested = before_nested.rest().get(..nested_len).ok_or(SpecError::Truncated)?;
        let step = StepView { intent, outputs, bumps, builder_bumps, rent_cap, accounts, chain_len, supplied, nested };
        let expires_at = cursor.u64()?;
        let issued_at = cursor.u64()?;
        let relay_fee = cursor.option_tag()?.then(|| cursor.u64()).transpose()?;
        let labels = cursor.option_tag()?.then(|| LabelHintsView::read(&mut cursor)).transpose()?;

        match cursor.rest().is_empty() {
            true => Ok(Self { step, expires_at, issued_at, relay_fee, labels }),
            false => Err(SpecError::LengthMismatch),
        }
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

/// What a direct op's `Verify` states of its step.
pub(crate) struct DirectArgs<'d> {
    pub(crate) step: StepView<'d>,
    pub(crate) expires_at: u64,
    pub(crate) issued_at: u64,
    pub(crate) relay_fee: Option<u64>,
    pub(crate) labels: Option<&'d PlannedLabels>,
}

impl DirectArgs<'_> {
    /// The step with no rent cap and no supplied instruction, then the window, the fee and the labels.
    pub(crate) fn bytes(&self) -> Result<Vec<u8>, CallError> {
        let step = self.step;
        let vec = |bytes: &[u8]| borsh_bytes(bytes).ok_or("a direct argument is too long");
        let relay_fee = match self.relay_fee {
            None => vec![0],
            Some(fee) => [&[1][..], &fee.to_le_bytes()].concat(),
        };

        Ok([
            vec(step.intent)?,
            vec(step.outputs)?,
            vec(step.bumps)?,
            vec(step.builder_bumps)?,
            0u64.to_le_bytes().to_vec(),
            vec(step.accounts)?,
            vec![step.chain_len.get()],
            vec(&[])?,
            step.nested.to_vec(),
            self.expires_at.to_le_bytes().to_vec(),
            self.issued_at.to_le_bytes().to_vec(),
            relay_fee,
            PlannedLabels::check_argument(self.labels).map_err(crate::text)?,
        ]
        .concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No nested intent, then a zero `builder_program_data`.
    const NO_NESTED: [u8; 5] = [0, 0, 0, 0, 0];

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
            supplied: b"ignored",
            nested: &NO_NESTED,
        };
        let labels = PlannedLabels { book: Address([4; 32]), hints: vec![2, 7], owner_label: None };
        let written = DirectArgs { step, expires_at: 30, issued_at: 10, relay_fee: Some(5_000), labels: Some(&labels) };
        let bytes = written.bytes().unwrap();
        let read = DirectArgsView::parse(&bytes).unwrap();

        assert_eq!(read.step, StepView { rent_cap: 0, supplied: &[], ..step });
        assert_eq!((read.expires_at, read.issued_at, read.relay_fee), (30, 10, Some(5_000)));
        assert_eq!(read.labels.map(|labels| (labels.book, labels.entries.len())), Some((labels.book, 2)));
        assert!(DirectArgsView::parse(&[bytes.as_slice(), &[0]].concat()).is_err());

        let check = intents_spec::registry::checks::check_direct_data(
            &Address([1; 32]),
            &Address([2; 32]),
            &[3],
            b"text",
            &bytes,
        );
        let landed = check.as_deref().ok().and_then(CheckDirectView::parse).and_then(Result::ok);

        assert_eq!(landed.map(|landed| (landed.authority, landed.args)), Some((Address([2; 32]), read)));
        assert!(CheckDirectView::parse(&bytes).is_none());
    }
}
