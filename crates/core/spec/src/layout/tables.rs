//! The markers of the tables that a `Range` or an `Index` points into, and the table that each
//! marker names in each kind.

use super::refs::{Table, TableOf};
use crate::wire::{
    AccountV1, AuthorityV1, EventFieldV1, EventFilterV1, EventV1, ImplementationDocV1, InputV1, InterfaceDocV1,
    InterfaceReadV1, LandedV1, OutputV1, ReadInputV1, SegmentV1, StepInputV1,
};
use crate::Address;

macro_rules! tables {
    ($($(#[$doc:meta])* $marker:ident { $($fixed:ty => $field:ident: $entry:ty),+ $(,)? })*) => {
        $(
            $(#[$doc])*
            #[repr(C)]
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
            pub struct $marker;

            $(
                impl TableOf<$fixed> for $marker {
                    type Entry = $entry;

                    fn table(fixed: &$fixed) -> Table<$entry> {
                        fixed.$field
                    }
                }
            )+
        )*
    };
}

tables! {
    Addresses { InterfaceDocV1 => addresses: Address, ImplementationDocV1 => addresses: Address }
    /// The interface's inputs, or the implementation's own inputs.
    Inputs { InterfaceDocV1 => inputs: InputV1, ImplementationDocV1 => own_inputs: InputV1 }
    ReadInputs { InterfaceDocV1 => read_inputs: ReadInputV1, ImplementationDocV1 => read_inputs: ReadInputV1 }
    Outputs { InterfaceDocV1 => outputs: OutputV1 }
    Reads { InterfaceDocV1 => reads: InterfaceReadV1 }
    Accounts { ImplementationDocV1 => accounts: AccountV1 }
    InstructionAccounts { ImplementationDocV1 => instruction_accounts: u8 }
    Segments { ImplementationDocV1 => segments: SegmentV1 }
    Seeds { ImplementationDocV1 => seeds: SegmentV1 }
    Authorities { ImplementationDocV1 => authorities: AuthorityV1 }
    StepInputs { ImplementationDocV1 => step_inputs: StepInputV1 }
    Events { ImplementationDocV1 => events: EventV1 }
    EventFields { ImplementationDocV1 => event_fields: EventFieldV1 }
    EventFilters { ImplementationDocV1 => event_filters: EventFilterV1 }
    OutcomeOutputs { ImplementationDocV1 => outcome_outputs: LandedV1 }
}
