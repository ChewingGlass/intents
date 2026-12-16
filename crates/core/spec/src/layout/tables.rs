//! The table markers. A `Range` or an `Index` names the table that it points into by one. A derived
//! kind finds the marker of each table by the table's name, so the markers live here, where an
//! entry type that two kinds share can name one, such as `PostConditionV1` naming `ImplementationAddresses`.

use super::refs::{Table, TableOf};
use crate::wire::{
    AccountV1, AuthorityV1, EventFieldV1, EventFilterV1, EventV1, ImplementationDocV1, InputV1, LandedV1, LiteralV1,
    ReadBindingV1, ReadInputV1, SegmentV1, StepInputV1,
};
use crate::Address;

macro_rules! markers {
    ($($marker:ident),* $(,)?) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
            pub struct $marker;
        )*
    };
}

markers! {
    Accounts, Addresses, Authorities, EventFields, EventFilters, Events, ImplementationAddresses, ImplementationInputs, ImplementationLiterals, InputKinds, InputSources, Inputs,
    InstructionAccounts, IntentChecks, Keywords, LandedOutputs, Literals, OutcomeOutputs, Outputs, PostConditions,
    ReadInputs, Reads, Seeds, Segments, StepInputs, WitnessSources,
}

/// The tables of the implementation, which is not derived yet.
macro_rules! implementation_tables {
    ($($marker:ident => $field:ident: $entry:ty),* $(,)?) => {
        $(
            impl TableOf<ImplementationDocV1> for $marker {
                type Entry = $entry;

                fn table(fixed: &ImplementationDocV1) -> Table<$entry> {
                    fixed.$field
                }
            }
        )*
    };
}

implementation_tables! {
    ImplementationAddresses => addresses: Address,
    ImplementationLiterals => literals: LiteralV1,
    ImplementationInputs => own_inputs: InputV1,
    ReadInputs => read_inputs: ReadInputV1,
    Reads => read_bindings: ReadBindingV1,
    Accounts => accounts: AccountV1,
    InstructionAccounts => instruction_accounts: u8,
    Segments => segments: SegmentV1,
    Seeds => seeds: SegmentV1,
    Authorities => authorities: AuthorityV1,
    StepInputs => step_inputs: StepInputV1,
    Events => events: EventV1,
    EventFields => event_fields: EventFieldV1,
    EventFilters => event_filters: EventFilterV1,
    OutcomeOutputs => outcome_outputs: LandedV1,
}
