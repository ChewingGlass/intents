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
    ImplementationAddresses, ImplementationInputKinds, ImplementationMeasuredOutputs,
    ImplementationInputSources, ImplementationInputs, ImplementationLiterals, ImplementationPostConditions,
    ImplementationReadInputs, InputKinds, InputSources, Inputs, InstructionAccounts, Instructions, IntentInputs, Keywords, LabelKinds, Literals, MeasuredOutputs, Names, OutputAccounts, Outputs, PostConditions,
    ProhibitedCountries, QualifiedOnlyCountries, ReadBindings, ReadInputs, Reads, Seeds, Segments, Sources, Steps, OutputIntentSources,
    Mints, Timings, Holdings, Debts, Cooldowns, Scheduled,
}
