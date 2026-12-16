//! The table markers. A `Range` or an `Index` names the table that it points into by one. A derived
//! kind finds the marker of each table by the table's name, so the markers live here, where an
//! entry type that two kinds share can name one, such as `PostConditionV1` naming `ImplementationAddresses`.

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
    AccountKinds, Accounts, Addresses, AppliesChecks, AppliesMessages, Authorities, ComputeNodes, ComputedOutputs,
    EventFields, EventFilters, EventTypes, Events, FunderSlots, ImplementationAddresses, ImplementationInputKinds,
    ImplementationInputSources, ImplementationInputs, ImplementationLiterals, ImplementationPostConditions,
    ImplementationReadInputs, InputKinds, InputSources, Inputs, InstructionAccounts, Instructions, IntentChecks,
    IntentInputs,
    Keywords, LabelKinds, Landed, LandedOutputs, Literals, Names, OutcomeOutputs, Outcomes, OutputBindings, Outputs,
    PostConditions, ReadBindings, ReadInputs, Reads, Seeds, Segments, Sources, StepInputs, Steps, WitnessSources,
}
