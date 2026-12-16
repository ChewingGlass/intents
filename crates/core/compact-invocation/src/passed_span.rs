use alloc::vec::Vec;
use intents_spec::builder::IndexedInstructions;
use intents_spec::invocation::cursor::ByteCursor;
use intents_spec::invocation::verify_args::{SegmentLayoutView, SEGMENT_LAYOUT_LEN};
use intents_spec::{Address, SpecError};

use crate::invocation::{compact_parts, CheckParts};
use crate::{Invocation, VersionIds, WireResult};

/// Replaces the instruction vector with one writable bit per inner account in call order.
pub fn compact_passed_span(check: &[u8], accounts: &[Address]) -> WireResult<Vec<u8>> {
    let parts = CheckParts::read(check)?;
    let field = SpanField::read(parts.args)?;
    let writes = writable_bitmap(IndexedInstructions::parse(field.span)?)?;
    let len = u32::try_from(writes.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();

    compact_parts(parts.intent, &[field.before, &len, &writes, field.after], accounts)
}

pub struct PassedSpan<'a> {
    invocation: &'a Invocation,
    field: SpanField<'a>,
}

impl<'a> PassedSpan<'a> {
    pub(crate) fn new(invocation: &'a Invocation, args: &'a [u8]) -> WireResult<Self> {
        Ok(Self { invocation, field: SpanField::read(args)? })
    }

    pub fn writes(&self) -> &'a [u8] {
        self.field.span
    }

    pub fn call_count(&self) -> u8 {
        self.field.layout.built()
    }

    pub fn expand(&self, ids: VersionIds<'_>, discriminator: &[u8; 8], instructions: &[u8]) -> WireResult<Vec<u8>> {
        let len = u32::try_from(instructions.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();

        self.invocation.expand_with(ids, discriminator, &[self.field.before, &len, instructions, self.field.after])
    }
}

struct SpanField<'a> {
    before: &'a [u8],
    layout: SegmentLayoutView<'a>,
    span: &'a [u8],
    after: &'a [u8],
}

impl<'a> SpanField<'a> {
    fn read(args: &'a [u8]) -> WireResult<Self> {
        let mut reader = ByteCursor::new(args, SpecError::Truncated);
        for _ in 0..3 {
            reader.u32_vec()?;
        }

        let layout = SegmentLayoutView::from_bytes(reader.array::<SEGMENT_LAYOUT_LEN>()?);
        reader.byte()?;
        let before_len = args.len().checked_sub(reader.rest().len()).ok_or(SpecError::Truncated)?;
        let before = args.get(..before_len).ok_or(SpecError::Truncated)?;
        let span = reader.u32_vec()?;
        let after = reader.rest();

        Ok(Self { before, layout, span, after })
    }
}

fn writable_bitmap(instructions: IndexedInstructions<'_>) -> WireResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut mask = 1u8;

    for instruction in instructions {
        for meta in instruction?.accounts {
            if mask == 1 {
                bytes.push(0);
            }

            if meta.role()?.writable() {
                *bytes.last_mut().ok_or(SpecError::Truncated)? |= mask;
            }

            mask = mask.rotate_left(1);
        }
    }

    Ok(bytes)
}
