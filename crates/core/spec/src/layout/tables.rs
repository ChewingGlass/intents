//! The markers of the tables that a `Range` or an `Index` points into, and the table that each
//! marker names in each kind.

use super::refs::{Table, TableOf};
use crate::wire::{
    AccountV1, AuthorityV1, EventFieldV1, EventFilterV1, EventV1, ImplementationDocV1, InputV1, LandedV1, ReadInputV1,
    SegmentV1, StepInputV1,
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
    /// The addresses of an interface or an implementation. The interface's `TableOf` is derived.
    Addresses { ImplementationDocV1 => addresses: Address }
    /// The interface's inputs, or the implementation's own inputs. The interface's `TableOf` is
    /// derived.
    Inputs { ImplementationDocV1 => own_inputs: InputV1 }
    ReadInputs { ImplementationDocV1 => read_inputs: ReadInputV1 }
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
