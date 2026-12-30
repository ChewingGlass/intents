//! The limits of `DESIGN.md` 4.9. The compiler and the registry's `publish` both check them here,
//! so the two cannot disagree. A document that needs more uses a builder.
//!
//! Each kind checks its limits with the `check_limits` that its declaration generates, so a table
//! that a later version adds does not compile until it has a limit.

use crate::{Implementation, SpecError, Text};

pub const DOCUMENT_BYTES: usize = 10_000;
pub const POOL_BYTES: usize = 4_096;
pub const TEMPLATE_BYTES: usize = 256;
/// The longest name of an organization, and of an interface, implementation or circuit.
pub const MAX_ORGANIZATION_NAME: usize = 64;
pub const MAX_DOCUMENT_NAME: usize = 128;
/// The runtime's `MAX_PERMITTED_DATA_INCREASE`: the most that one instruction grows an account.
pub const ACCOUNT_GROWTH_PER_INSTRUCTION: usize = 10_240;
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
pub const SOURCES: usize = 8;
pub const READS: usize = 8;
pub const READ_INPUTS: usize = 32;
pub const COMPUTE_NODES: usize = 64;
pub const KEYWORDS: usize = 8;
pub const ACCOUNT_KINDS: usize = 4;
pub const AUTHORITIES: usize = 8;
/// An intent holds the interface's inputs and then these, so the two together stay within 64.
pub const IMPLEMENTATION_INPUTS: usize = 8;
pub const INTENT_INPUTS: usize = INPUTS + IMPLEMENTATION_INPUTS;
/// The rules of a scope guard, and the slots of its counter (`registry::guard`). A counter document at
/// these counts is 9,345 bytes, and an account that a program creates holds at most 10,240.
pub const GUARD_MINT_RULES: usize = 32;
pub const GUARD_TIMING_RULES: usize = 32;
pub const GUARD_TRACKED: usize = 64;
/// A guard's delay or cooldown is shorter than this. A pending scope change stays ready at least this
/// long, so its second run can always meet the guard's timing.
pub const GUARD_TIMING_LIMIT_SECONDS: u32 = 30 * 24 * 60 * 60;
/// The least SOL that a guard's SOL cap lets leave in a window. Each call pays its relay fee and its
/// rent in SOL, so a lower cap can refuse every call, the removal of the guard included.
pub const GUARD_MIN_SOL_CAP_LAMPORTS: u64 = 10_000_000;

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

    pub(crate) fn pool(pool_len: usize) -> Self {
        Self { what: "bytes in the pool", count: pool_len, limit: POOL_BYTES }
    }

    pub(crate) fn check(self) -> Result<(), LimitError> {
        match self.count <= self.limit {
            true => Ok(()),
            false => Err(LimitError::Exceeded(Exceeded { what: self.what, count: self.count, limit: self.limit })),
        }
    }
}

pub fn check_implementation(implementation: &Implementation<'_>) -> Result<(), LimitError> {
    implementation.check_limits()?;

    implementation
        .names()?
        .iter()
        .try_for_each(|name| Bound::text("bytes of a name's label", &name.label, TEMPLATE_BYTES).check())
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
            SOURCES,
            READS,
            READ_INPUTS,
            COMPUTE_NODES,
            KEYWORDS,
            ACCOUNT_KINDS,
            AUTHORITIES,
            IMPLEMENTATION_INPUTS,
            INTENT_INPUTS,
            MAX_ORGANIZATION_NAME,
            MAX_DOCUMENT_NAME,
        ];

        assert_eq!(
            limits,
            [10_000, 4_096, 256, 32, 32, 16, 32, 4, 32, 32, 32, 12, 128, 48, 32, 8, 8, 32, 64, 8, 4, 8, 8, 40, 64, 128]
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
