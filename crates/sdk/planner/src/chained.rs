//! What the planner and the readers of a landed transaction share about an input that reads a landed
//! output of an earlier intent.

use std::sync::OnceLock;

use intents_spec::invocation::execute_args::ChainedInputV1;

/// The intents of a request with each chained input at its estimate. A recipe borrows its intent,
/// so the request owns the ones that the planner writes.
#[derive(Debug, Default)]
pub struct Estimates(OnceLock<Box<EstimatedIntent>>);

#[derive(Debug)]
struct EstimatedIntent {
    bytes: Vec<u8>,
    later: Estimates,
}

impl Estimates {
    pub(crate) fn keep(&self, bytes: Vec<u8>) -> &[u8] {
        let mut unkept = Some(bytes);
        let mut slot = self;

        loop {
            let kept = slot.0.get_or_init(|| {
                Box::new(EstimatedIntent { bytes: unkept.take().unwrap_or_default(), later: Self::default() })
            });

            if unkept.is_none() {
                return &kept.bytes;
            }

            slot = &kept.later;
        }
    }
}

/// Bit `i` marks input `i` as chained. An input past the last bit has none, as in the registry.
pub fn unmeasured_inputs(chained: &[ChainedInputV1]) -> u64 {
    chained.iter().fold(0, |mask, reference| mask | 1u64.checked_shl(u32::from(u8::from(reference.input))).unwrap_or(0))
}
