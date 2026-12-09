//! The checks that `Interface::parse` runs. After them, every accessor of the view returns `Ok`.

use super::keywords::InterfaceKeywordsV1;
use super::sources::InterfaceSourcesV1;
use super::view::{AmountUnit, Interface};
use super::wire::{
    InputV1, InterfaceExtensionV1, InterfaceLandedV1, InterfaceSuggestionsV1, LandedOutputV1, OutputV1,
    INPUT_NO_EFFECT, INPUT_OPTIONAL, INPUT_RANK_HIGHER, INPUT_RANK_LOWER, INPUT_SIGNER, INTERFACE_READ,
    INTERFACE_SETTLES_LATER, OUTPUT_KIND,
};
use crate::counts::Counts;
use crate::{
    BaseType, CheckKind, PostConditionV1, SpecError, ValueRef, ValueSource, ValueType, EXTENSION_MINOR, LANDED_MINOR,
    SOURCES_MINOR, SUGGESTIONS_MINOR,
};

impl Interface<'_> {
    pub(super) fn validate(&self) -> Result<(), SpecError> {
        crate::name::check_id_part(self.name()?)?;

        let inputs = self.inputs()?;
        let outputs = self.outputs()?;
        let counts = Counts {
            inputs: Some(inputs.len()),
            implementation_inputs: 0,
            outputs: Some(outputs.len()),
            accounts: 0,
            addresses: self.addresses()?.len(),
            literals: self.literals()?.len(),
            bumps: false,
        };

        self.display()?.check(counts)?;
        inputs.iter().try_for_each(|input| self.check_input(counts, input))?;
        outputs.iter().try_for_each(|output| self.check_output(output))?;

        let stated =
            inputs.iter().filter(|input| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));

        if stated.count() > 1 {
            return Err(SpecError::BadCode);
        }

        self.post_conditions()?.iter().try_for_each(|condition| self.check_post_condition(counts, condition))?;
        self.check_read()?;
        self.check_output_displays(counts)?;
        self.check_landed_outputs(counts)?;
        self.literals()?.iter().try_for_each(|literal| {
            if matches!(ValueType::try_from(literal.value_type)?.base, BaseType::Intent | BaseType::StatedIntent) {
                return Err(SpecError::BadCode);
            }

            self.text(literal.bytes).map(|_| ())
        })
    }

    /// A read moves nothing and no one signs it, so it has no postcondition, no signer, and no
    /// settlement. Its outputs are what it reads, so it has at least one, and no intent output.
    fn check_read(&self) -> Result<(), SpecError> {
        let flags = self.fixed().flags;

        if flags & !(INTERFACE_SETTLES_LATER | INTERFACE_READ) != 0 {
            return Err(SpecError::BadCode);
        }

        if !self.is_read() {
            return Ok(());
        }

        let outputs = self.outputs()?;
        let intent_output =
            outputs.iter().any(|output| output.value_type().is_ok_and(|kind| kind.base == BaseType::Intent));
        let fits = !self.settles_later()
            && self.post_conditions()?.is_empty()
            && !self.inputs()?.iter().any(InputV1::signer)
            && !outputs.is_empty()
            && !intent_output;

        if !fits {
            return Err(SpecError::BadCode);
        }

        Ok(())
    }

    /// The extension needs spec 1.1, and names one display for each output.
    fn check_output_displays(&self, counts: Counts) -> Result<(), SpecError> {
        let Some(extension) = self.extension_fields()? else { return Ok(()) };
        let outputs = self.outputs()?;

        if self.fixed().header.spec_minor < EXTENSION_MINOR
            || usize::from(extension.output_amount_mints.count) != outputs.len()
        {
            return Err(SpecError::BadCode);
        }

        outputs.iter().zip(0u8..).try_for_each(|(output, index)| {
            self.check_amount_mint(counts, output.value_type()?, self.output_amount_mint(index)?)
        })
    }

    /// From spec 1.3 the extension holds the output displays and the landed outputs, and nothing
    /// else. A landed output is a scalar of fixed size, and a read reports none.
    fn check_landed_outputs(&self, counts: Counts) -> Result<(), SpecError> {
        let minor = self.fixed().header.spec_minor;
        let landed_len =
            core::mem::size_of::<InterfaceExtensionV1>().saturating_add(core::mem::size_of::<InterfaceLandedV1>());
        let part_len = |from: u8, len: usize| if minor >= from { len } else { 0 };
        let expected_len = landed_len
            .saturating_add(part_len(SUGGESTIONS_MINOR, core::mem::size_of::<InterfaceSuggestionsV1>()))
            .saturating_add(part_len(SOURCES_MINOR, core::mem::size_of::<InterfaceSourcesV1>()))
            .saturating_add(part_len(crate::GUARANTEES_MINOR, core::mem::size_of::<InterfaceKeywordsV1>()))
            .saturating_add(part_len(
                crate::NESTED_MINOR,
                core::mem::size_of::<super::witnesses::InterfaceWitnessesV1>(),
            ))
            .saturating_add(part_len(crate::CHECKS_MINOR, core::mem::size_of::<super::InterfaceIntentChecksV1>()));
        let extension_len = usize::from(self.fixed().header.extension_len.get());

        if minor >= LANDED_MINOR && extension_len != expected_len {
            return Err(SpecError::BadCode);
        }

        self.check_input_kinds(counts)?;
        self.check_keywords()?;
        self.check_sources(counts)?;
        self.check_rank()?;
        self.check_witness_sources()?;
        self.check_intent_checks()?;
        self.check_display_coverage()?;

        let landed = self.landed_outputs()?;

        if self.is_read() && !landed.is_empty() {
            return Err(SpecError::BadCode);
        }

        landed.iter().try_for_each(|output| self.check_landed_output(counts, output))
    }

    /// From spec 1.5, a client can offer every input: the display names it, the client fills it, or
    /// it is an option. An earlier document predates the rule.
    fn check_display_coverage(&self) -> Result<(), SpecError> {
        if self.fixed().header.spec_minor < SOURCES_MINOR {
            return Ok(());
        }

        let display = self.display()?;
        let shown =
            |index: u8| display.placeholders().any(|placeholder| placeholder == Ok(crate::Placeholder::Input(index)));

        self.inputs()?.iter().zip(0u8..).try_for_each(|(input, index)| {
            let covered = input.signer() || input.optional() || shown(index) || self.input_source(index)?.is_some();

            match covered {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    /// One input at most states a rank. It is a `u64` that a read fills, because a client ranks
    /// routes by the value that each route's quote gives it.
    fn check_rank(&self) -> Result<(), SpecError> {
        let ranked = self.inputs()?.iter().zip(0u8..).try_fold(0usize, |ranked, (input, index)| {
            if input.rank()?.is_none() {
                return Ok(ranked);
            }

            let value_type = input.value_type()?;
            let filled = matches!(self.input_source(index)?, Some(super::InputSource::From { .. }));

            match filled && !value_type.array && value_type.base == BaseType::U64 {
                true => Ok(ranked.saturating_add(1)),
                false => Err(SpecError::BadCode),
            }
        })?;

        match ranked <= 1 {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        }
    }

    /// Each input, and from spec 1.8 each output, names one kind at most, as a kind of a labels list
    /// spells it.
    fn check_input_kinds(&self, counts: Counts) -> Result<(), SpecError> {
        if let Some(suggestions) = self.suggestions()? {
            core::str::from_utf8(self.text(suggestions.name)?).map_err(|_| SpecError::BadCode)?;
        }

        let kinds = self.input_kinds()?;
        let inputs = counts.inputs.unwrap_or_default();
        let outputs = match self.fixed().header.spec_minor >= crate::GUARANTEES_MINOR {
            true => counts.outputs.unwrap_or_default(),
            false => 0,
        };
        let exists = |entry: u8| match entry & OUTPUT_KIND {
            0 => usize::from(entry) < inputs,
            _ => usize::from(entry & !OUTPUT_KIND) < outputs,
        };

        kinds.iter().enumerate().try_for_each(|(position, entry)| {
            let repeated = kinds.iter().skip(position.saturating_add(1)).any(|other| other.input == entry.input);
            let text = core::str::from_utf8(self.text(entry.kind)?).map_err(|_| SpecError::BadCode)?;

            match exists(entry.input) && !repeated && crate::labels::check_kind(text).is_ok() {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    /// A landed output's display names a mint. The planner reads its decimals from the chain.
    fn check_landed_output(&self, counts: Counts, output: &LandedOutputV1) -> Result<(), SpecError> {
        self.text(output.name)?;
        let value_type = output.value_type()?;

        if value_type.fixed_len().is_none() {
            return Err(SpecError::BadCode);
        }

        let amount_mint = output.amount_mint()?;

        if matches!(self.amount_unit(amount_mint), Ok(AmountUnit::Decimals(_))) {
            return Err(SpecError::BadIndex);
        }

        self.check_amount_mint(counts, value_type, amount_mint)
    }

    /// An `amount` display names a mint for an integer, or a `u8` that holds its decimals, so the
    /// display can place the decimal point.
    fn check_input(&self, counts: Counts, input: &InputV1) -> Result<(), SpecError> {
        let minor = self.fixed().header.spec_minor;
        let known = match (minor >= crate::INPUT_RANK_MINOR, minor >= SOURCES_MINOR) {
            (true, _) => INPUT_SIGNER | INPUT_OPTIONAL | INPUT_NO_EFFECT | INPUT_RANK_HIGHER | INPUT_RANK_LOWER,
            (false, true) => INPUT_SIGNER | INPUT_OPTIONAL | INPUT_NO_EFFECT,
            (false, false) => INPUT_SIGNER | INPUT_OPTIONAL,
        };

        if input.flags & !known != 0 {
            return Err(SpecError::BadCode);
        }

        self.text(input.name)?;
        let value_type = input.value_type()?;
        let amount_mint = input.amount_mint()?;

        let stated_intent = value_type.base == BaseType::StatedIntent;

        if value_type.base == BaseType::Intent || (stated_intent && (value_type.array || input.optional())) {
            return Err(SpecError::BadCode);
        }

        self.check_amount_mint(counts, value_type, amount_mint)
    }

    fn check_amount_mint(&self, counts: Counts, value_type: ValueType, amount_mint: ValueRef) -> Result<(), SpecError> {
        if amount_mint.source == ValueSource::None {
            return Ok(());
        }

        if amount_mint.source == ValueSource::Address && self.spec_minor() < crate::LITERAL_MINTS_MINOR {
            return Err(SpecError::BadIndex);
        }

        counts.check_value(amount_mint)?;
        self.check_not_optional_output(amount_mint.into())?;

        // A decimals value with a display of its own could name the first value back.
        if let AmountUnit::Decimals(value) = self.amount_unit(amount_mint)? {
            if self.display_of(value)?.source != ValueSource::None {
                return Err(SpecError::BadIndex);
            }
        }

        if value_type.array || !value_type.base.is_unsigned() {
            return Err(SpecError::BadIndex);
        }

        Ok(())
    }

    /// The `amount` display of the input or output that `value` names.
    fn display_of(&self, value: ValueRef) -> Result<ValueRef, SpecError> {
        match value.source {
            ValueSource::Input => {
                self.inputs()?.get(usize::from(value.index)).ok_or(SpecError::BadIndex)?.amount_mint()
            }
            ValueSource::Output => self.output_amount_mint(value.index),
            ValueSource::None
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        }
    }

    /// An intent output is one intent, never a list of them. From spec 1.10 a read's `intent` output
    /// holds a stated intent's document, such as the intent that a multisig's transaction stores.
    fn check_output(&self, output: &OutputV1) -> Result<(), SpecError> {
        self.text(output.name)?;
        let read_states = self.is_read() && self.fixed().header.spec_minor >= crate::NESTED_MINOR;

        if output.optional() {
            return self.check_optional_output(output.value_type()?);
        }

        match output.value_type()? {
            ValueType { base: BaseType::Intent, array: true }
            | ValueType { base: BaseType::StatedIntent, array: true } => Err(SpecError::BadCode),
            ValueType { base: BaseType::StatedIntent, array: false } if !read_states => Err(SpecError::BadCode),
            _ => Ok(()),
        }
    }

    /// An optional output can be absent, so no check or display can take its value.
    fn check_not_optional_output(&self, value: crate::ValueRefV1) -> Result<(), SpecError> {
        let Ok(value) = ValueRef::try_from(value) else { return Ok(()) };
        let output = (value.source == ValueSource::Output).then(|| self.outputs()).transpose()?;
        let optional = output.and_then(|outputs| outputs.get(usize::from(value.index))).is_some_and(OutputV1::optional);

        match optional {
            true => Err(SpecError::BadCode),
            false => Ok(()),
        }
    }

    /// From spec 1.13 an output can be absent: a number, a bool or a string that a message prints
    /// in an optional segment. No postcondition, binding, display or read takes such a value.
    fn check_optional_output(&self, value_type: ValueType) -> Result<(), SpecError> {
        let printable = value_type.base.is_unsigned()
            || value_type.base.is_signed()
            || matches!(value_type.base, BaseType::Bool | BaseType::String);
        let fits = self.fixed().header.spec_minor >= crate::OPTIONAL_OUTPUTS_MINOR
            && printable
            && !value_type.array
            && !self.is_read();

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        }
    }

    fn check_post_condition(&self, counts: Counts, condition: &PostConditionV1) -> Result<(), SpecError> {
        condition.check_message_absent(self.fixed().header.spec_minor)?;
        condition.args.iter().try_for_each(|arg| self.check_not_optional_output(*arg))?;
        self.post_condition_message(condition)?.check(counts)?;

        match CheckKind::try_from(condition.check)? {
            CheckKind::InvokesOnly | CheckKind::SetsAuthority => return Err(SpecError::BadCode),
            CheckKind::Delegates => counts.check_value(condition.delegate().try_into()?)?,
            _ if condition.programs.count != 0 => return Err(SpecError::BadCode),
            CheckKind::Outflow
            | CheckKind::Inflow
            | CheckKind::NoOtherOutflows
            | CheckKind::NoAuthorityChange
            | CheckKind::NoDelegate
            | CheckKind::NoOutflow
            | CheckKind::Closes => {}
        }

        condition.args.iter().try_for_each(|arg| counts.check_value((*arg).try_into()?))
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::InterfaceFixture;
    use crate::{CheckKind, Interface, SpecError, ValueRefV1};

    #[test]
    fn refuses_an_amount_display_whose_mint_is_not_a_mint() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.inputs[3].amount_mint = ValueRefV1 { source: 1, index: 1 };

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_invokes_only_in_an_interface() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.post_conditions.first_mut().unwrap().check = CheckKind::InvokesOnly.into();

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    #[test]
    fn refuses_a_condition_on_an_input_that_does_not_exist() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.post_conditions.first_mut().unwrap().args[0] = ValueRefV1 { source: 1, index: 9 };

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }
}
