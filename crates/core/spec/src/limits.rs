//! The limits of `DESIGN.md` 4.9. The compiler and the registry's `publish` both check them here,
//! so the two cannot disagree. A document that needs more uses a builder.
//!
//! A derived kind checks its limits with the `check_limits` that its declaration generates. Each
//! other check destructures every fixed part with no `..`, so a table that a later version adds
//! does not compile until it has a limit.

use crate::wire::CircuitDocV1;
use crate::{Circuit, Implementation, PoolRefV1, SpecError, Text};

pub const DOCUMENT_BYTES: usize = 10_000;
pub const POOL_BYTES: usize = 4_096;
pub const TEMPLATE_BYTES: usize = 256;
pub const INPUTS: usize = 32;
pub const OUTPUTS: usize = 32;
pub const POST_CONDITIONS: usize = 16;
pub const LITERALS: usize = 32;
/// The engine's `Recipe` holds a slot for each owner hint, and the registry holds a `Recipe` on its stack.
pub const APPLIES: usize = 4;
pub const ADDRESSES: usize = 32;
pub const ACCOUNTS: usize = 32;
pub const SEEDS: usize = 32;
pub const INSTRUCTIONS: usize = 12;
/// The accounts of every instruction together. One account can appear in several instructions.
pub const INSTRUCTION_ACCOUNTS: usize = 128;
pub const SEGMENTS: usize = 48;
pub const NAMES: usize = 32;
pub const STEPS: usize = 8;
pub const STEP_INPUTS: usize = 128;
pub const EVENTS: usize = 8;
pub const EVENT_FIELDS: usize = 64;
pub const EVENT_TYPES: usize = 64;
pub const EVENT_FILTERS: usize = 16;
pub const OUTCOMES: usize = 4;
pub const OUTCOME_OUTPUTS: usize = 32;
pub const SOURCES: usize = 8;
pub const READS: usize = 8;
pub const READ_INPUTS: usize = 32;
pub const COMPUTE_NODES: usize = 64;
pub const KEYWORDS: usize = 8;
pub const FUNDER_SLOTS: usize = 8;
pub const ACCOUNT_KINDS: usize = 4;
pub const AUTHORITIES: usize = 8;
/// An intent holds the interface's inputs and then these, so the two together stay within 64.
pub const IMPLEMENTATION_INPUTS: usize = 8;
pub const INTENT_INPUTS: usize = INPUTS + IMPLEMENTATION_INPUTS;

/// A count over its limit. `what` names the counted things, such as `accounts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exceeded {
    pub what: &'static str,
    pub count: usize,
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitError {
    Spec(SpecError),
    Exceeded(Exceeded),
}

impl From<SpecError> for LimitError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

/// A table's entries, a pool range's bytes, or a template's bytes, and its limit.
pub(crate) struct Bound {
    what: &'static str,
    count: usize,
    limit: usize,
}

impl Bound {
    pub(crate) fn table(what: &'static str, count: u8, limit: usize) -> Self {
        Self { what, count: usize::from(count), limit }
    }

    pub(crate) fn text(what: &'static str, text: &Text, limit: usize) -> Self {
        Self { what, count: usize::from(text.len()), limit }
    }

    pub(crate) fn pool(pool: &PoolRefV1) -> Self {
        Self { what: "bytes in the pool", count: usize::from(pool.len.get()), limit: POOL_BYTES }
    }

    pub(crate) fn check(self) -> Result<(), LimitError> {
        match self.count <= self.limit {
            true => Ok(()),
            false => Err(LimitError::Exceeded(Exceeded { what: self.what, count: self.count, limit: self.limit })),
        }
    }
}

pub(crate) fn check_all(bounds: impl IntoIterator<Item = Bound>) -> Result<(), LimitError> {
    bounds.into_iter().try_for_each(Bound::check)
}

pub fn check_implementation(implementation: &Implementation<'_>) -> Result<(), LimitError> {
    implementation.check_limits()?;

    implementation
        .names()?
        .iter()
        .try_for_each(|name| Bound::text("bytes of a name's label", &name.label, TEMPLATE_BYTES).check())
}

pub fn check_implementation_hints(implementation: &Implementation<'_>) -> Result<(), LimitError> {
    implementation
        .outcomes()?
        .iter()
        .try_for_each(|outcome| Bound::text("bytes of an outcome's message", &outcome.message, TEMPLATE_BYTES).check())
}

pub fn check_circuit(circuit: &Circuit<'_>) -> Result<(), LimitError> {
    let CircuitDocV1 {
        header: _,
        id: _,
        name,
        protocol: _,
        proof_system: _,
        proving_keys: _,
        module: _,
        sources,
        pool,
    } = circuit.fixed();

    check_all([
        Bound::text("bytes of the name", name, TEMPLATE_BYTES),
        Bound::table("sources", sources.count(), SOURCES),
        Bound::pool(pool),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Fixture;

    /// A change to a limit changes which documents `publish` accepts, so each value is pinned here.
    #[test]
    fn the_limits_are_pinned() {
        let limits = [
            DOCUMENT_BYTES,
            POOL_BYTES,
            TEMPLATE_BYTES,
            INPUTS,
            OUTPUTS,
            POST_CONDITIONS,
            LITERALS,
            APPLIES,
            ADDRESSES,
            ACCOUNTS,
            SEEDS,
            INSTRUCTIONS,
            INSTRUCTION_ACCOUNTS,
            SEGMENTS,
            NAMES,
            STEPS,
            STEP_INPUTS,
            EVENTS,
            EVENT_FIELDS,
            EVENT_TYPES,
            EVENT_FILTERS,
            OUTCOMES,
            OUTCOME_OUTPUTS,
            SOURCES,
            READS,
            READ_INPUTS,
            COMPUTE_NODES,
            KEYWORDS,
            FUNDER_SLOTS,
            ACCOUNT_KINDS,
            AUTHORITIES,
            IMPLEMENTATION_INPUTS,
            INTENT_INPUTS,
        ];

        assert_eq!(
            limits,
            [
                10_000, 4_096, 256, 32, 32, 16, 32, 4, 32, 32, 32, 12, 128, 48, 32, 8, 128, 8, 64, 64, 16, 4, 32, 8, 8,
                32, 64, 8, 8, 4, 8, 8, 40
            ]
        );
    }

    #[test]
    fn every_table_has_a_limit() {
        let mut fixture = Fixture::system_transfer();
        assert_eq!(check_implementation(&Implementation::parse(&fixture.build()).unwrap()), Ok(()));

        fixture.instruction_accounts = vec![crate::Index::new(0); INSTRUCTION_ACCOUNTS + 1];
        let bytes = fixture.build();
        let error = check_implementation(&Implementation::parse(&bytes).unwrap());

        assert_eq!(
            error,
            Err(LimitError::Exceeded(Exceeded {
                what: "instruction accounts",
                count: INSTRUCTION_ACCOUNTS + 1,
                limit: INSTRUCTION_ACCOUNTS
            }))
        );
    }
}
