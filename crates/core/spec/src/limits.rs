//! The limits of `DESIGN.md` 4.9. The compiler and the registry's `publish` both check them here,
//! so the two cannot disagree. A document that needs more uses a builder.
//!
//! Each check destructures every fixed part with no `..`, so a table that a later version adds does
//! not compile until it has a limit.

use crate::interface::InterfaceSuggestionsV1;
use crate::wire::{CircuitDocV1, ImplementationDocV1, InterfaceDocV1};
use crate::{Circuit, Implementation, Interface, PoolRefV1, SpecError, Text};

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
struct Bound {
    what: &'static str,
    count: usize,
    limit: usize,
}

impl Bound {
    fn table(what: &'static str, count: u8, limit: usize) -> Self {
        Self { what, count: usize::from(count), limit }
    }

    fn bytes(what: &'static str, text: &Text, limit: usize) -> Self {
        Self { what, count: usize::from(text.len()), limit }
    }

    fn pool(pool: &PoolRefV1) -> Self {
        Self { what: "bytes in the pool", count: usize::from(pool.len.get()), limit: POOL_BYTES }
    }

    fn check(self) -> Result<(), LimitError> {
        match self.count <= self.limit {
            true => Ok(()),
            false => Err(LimitError::Exceeded(Exceeded { what: self.what, count: self.count, limit: self.limit })),
        }
    }
}

fn check_all(bounds: impl IntoIterator<Item = Bound>) -> Result<(), LimitError> {
    bounds.into_iter().try_for_each(Bound::check)
}

pub fn check_interface(interface: &Interface<'_>) -> Result<(), LimitError> {
    let InterfaceDocV1 {
        header: _,
        id: _,
        name,
        display,
        inputs,
        outputs,
        post_conditions,
        addresses,
        literals,
        output_amount_mints,
        landed_outputs,
        suggestions: InterfaceSuggestionsV1 { owner: _, name: suggestions_name, input_kinds },
        reads,
        read_inputs,
        input_sources,
        keywords,
        witness_sources,
        intent_checks,
        pool,
        flags: _,
    } = interface.fixed();

    check_all([
        Bound::bytes("bytes of the name", name, TEMPLATE_BYTES),
        Bound::bytes("bytes of the display", display, TEMPLATE_BYTES),
        Bound::table("inputs", inputs.count(), INPUTS),
        Bound::table("outputs", outputs.count(), OUTPUTS),
        Bound::table("post conditions", post_conditions.count(), POST_CONDITIONS),
        Bound::table("addresses", addresses.count(), ADDRESSES),
        Bound::table("literals", literals.count(), LITERALS),
        Bound::table("output displays", output_amount_mints.count(), OUTPUTS),
        Bound::table("landed outputs", landed_outputs.count(), OUTPUTS),
        Bound::bytes("bytes of the suggestions' name", suggestions_name, TEMPLATE_BYTES),
        Bound::table("input kinds", input_kinds.count(), INPUTS),
        Bound::table("reads", reads.count(), READS),
        Bound::table("read inputs", read_inputs.count(), READ_INPUTS),
        Bound::table("input sources", input_sources.count(), INPUTS),
        Bound::table("keywords", keywords.count(), KEYWORDS),
        Bound::table("witness sources", witness_sources.count(), OUTPUTS),
        Bound::table("intent checks", intent_checks.count(), OUTPUTS),
        Bound::pool(pool),
    ])
}

pub fn check_implementation(implementation: &Implementation<'_>) -> Result<(), LimitError> {
    let ImplementationDocV1 {
        header: _,
        id: _,
        implements: _,
        cluster: _,
        recipe_kind: _,
        name,
        message,
        url,
        applies,
        applies_messages,
        post_conditions,
        addresses,
        accounts,
        seeds,
        instructions,
        instruction_accounts,
        segments,
        output_bindings,
        literals,
        names,
        events,
        event_fields,
        event_types,
        landed,
        event_filters,
        outcomes,
        outcome_outputs,
        compute_nodes,
        computed_outputs,
        read_bindings,
        funder_slots,
        account_kinds,
        authorities,
        stated_signers: _,
        own_inputs,
        own_input_kinds,
        own_input_sources,
        read_inputs,
        steps,
        step_inputs,
        flow_max_tier: _,
        shielded: _,
        pool,
    } = implementation.fixed();

    check_all([
        Bound::bytes("bytes of the name", name, TEMPLATE_BYTES),
        Bound::bytes("bytes of the message", message, TEMPLATE_BYTES),
        Bound::bytes("bytes of the URL", url, TEMPLATE_BYTES),
        Bound::table("applies checks", applies.count(), APPLIES),
        Bound::table("applies messages", applies_messages.count(), APPLIES),
        Bound::table("post conditions", post_conditions.count(), POST_CONDITIONS),
        Bound::table("addresses", addresses.count(), ADDRESSES),
        Bound::table("accounts", accounts.count(), ACCOUNTS),
        Bound::table("seeds", seeds.count(), SEEDS),
        Bound::table("instructions", instructions.count(), INSTRUCTIONS),
        Bound::table("instruction accounts", instruction_accounts.count(), INSTRUCTION_ACCOUNTS),
        Bound::table("segments", segments.count(), SEGMENTS),
        Bound::table("output bindings", output_bindings.count(), OUTPUTS),
        Bound::table("literals", literals.count(), LITERALS),
        Bound::table("names", names.count(), NAMES),
        Bound::pool(pool),
    ])?;

    check_all([
        Bound::table("events", events.count(), EVENTS),
        Bound::table("event fields", event_fields.count(), EVENT_FIELDS),
        Bound::table("event types", event_types.count(), EVENT_TYPES),
        Bound::table("landed outputs", landed.count(), OUTPUTS),
        Bound::table("event filters", event_filters.count(), EVENT_FILTERS),
        Bound::table("outcomes", outcomes.count(), OUTCOMES),
        Bound::table("outcome outputs", outcome_outputs.count(), OUTCOME_OUTPUTS),
        Bound::table("compute nodes", compute_nodes.count(), COMPUTE_NODES),
        Bound::table("computed outputs", computed_outputs.count(), OUTPUTS),
        Bound::table("read bindings", read_bindings.count(), READS),
        Bound::table("funder slots", funder_slots.count(), FUNDER_SLOTS),
        Bound::table("account kinds", account_kinds.count(), ACCOUNT_KINDS),
        Bound::table("authorities", authorities.count(), AUTHORITIES),
    ])?;

    check_all([
        Bound::table("implementation inputs", own_inputs.count(), IMPLEMENTATION_INPUTS),
        Bound::table("implementation input kinds", own_input_kinds.count(), IMPLEMENTATION_INPUTS),
        Bound::table("implementation input sources", own_input_sources.count(), IMPLEMENTATION_INPUTS),
        Bound::table("read inputs", read_inputs.count(), READ_INPUTS),
        Bound::table("steps", steps.count(), STEPS),
        Bound::table("step inputs", step_inputs.count(), STEP_INPUTS),
    ])?;

    implementation
        .names()?
        .iter()
        .try_for_each(|name| Bound::bytes("bytes of a name's label", &name.label, TEMPLATE_BYTES).check())
}

/// The limits of what the client-hint tables hold. `publish` bounds only their counts.
#[cfg(not(target_os = "solana"))]
pub fn check_implementation_hints(implementation: &Implementation<'_>) -> Result<(), LimitError> {
    implementation
        .outcomes()?
        .iter()
        .try_for_each(|outcome| Bound::bytes("bytes of an outcome's message", &outcome.message, TEMPLATE_BYTES).check())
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
        Bound::bytes("bytes of the name", name, TEMPLATE_BYTES),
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
        ];

        assert_eq!(
            limits,
            [
                10_000, 4_096, 256, 32, 32, 16, 32, 4, 32, 32, 32, 12, 128, 48, 32, 8, 128, 8, 64, 64, 16, 4, 32, 8, 8,
                32, 64, 8, 8, 4, 8, 8
            ]
        );
    }

    #[test]
    fn every_table_has_a_limit() {
        let mut fixture = Fixture::system_transfer();
        assert_eq!(check_implementation(&Implementation::parse(&fixture.build()).unwrap()), Ok(()));

        fixture.instruction_accounts = vec![0; INSTRUCTION_ACCOUNTS + 1];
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
