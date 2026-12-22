//! The checks that `publish` runs. The client-hint tables are opaque bytes here: the layout check
//! puts each inside the document, and `check_limits` bounds its count. `hints.rs` checks what they
//! hold, off chain.

use super::entries::{Display, InputV1, LandedOutputV1, OutputV1};
use super::view::{AmountUnit, Interface};
use crate::values::counts::Counts;
use crate::values::post_condition::check_post_condition;
use crate::{BaseType, Placeholder, PostConditionV1, SpecError, Stater, ValueRef, ValueType};

impl<'a> Interface<'a> {
    /// Reads an interface with the checks of `publish`, which skip what the client hints hold. A
    /// reader that shows or uses a hint calls `Interface::parse`.
    pub fn parse_without_hints(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let interface = Self::parse_published(bytes)?;
        interface.validate_without_hints()?;

        Ok(interface)
    }

    pub(super) fn counts(&self) -> Result<Counts, SpecError> {
        Ok(Counts {
            inputs: Some(self.inputs()?.len()),
            implementation_inputs: 0,
            outputs: Some(self.outputs()?.len()),
            accounts: 0,
            addresses: self.addresses()?.len(),
            literals: self.literals()?.len(),
            implementation_addresses: 0,
            implementation_literals: 0,
            bumps: false,
        })
    }

    pub(super) fn validate_without_hints(&self) -> Result<(), SpecError> {
        self.check_layout()?;
        crate::wire::name::check_id_part(self.name()?)?;

        let inputs = self.inputs()?;
        let outputs = self.outputs()?;
        let counts = self.counts()?;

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
        self.check_display_coverage()?;
        self.literals()?.iter().try_for_each(|literal| {
            if matches!(literal.value_type()?.base, BaseType::Intent | BaseType::StatedIntent) {
                return Err(SpecError::BadCode);
            }

            self.text(literal.bytes).map(|_| ())
        })
    }

    /// A read moves nothing and no one signs it, so it has no postcondition and no signer. Its
    /// outputs are what it reads, so it has at least one, and no intent output.
    fn check_read(&self) -> Result<(), SpecError> {
        self.fixed().flags.known()?;

        if !self.is_read() {
            return Ok(());
        }

        let outputs = self.outputs()?;
        let intent_output =
            outputs.iter().any(|output| output.value_type().is_ok_and(|kind| kind.base == BaseType::Intent));
        let fits = self.post_conditions()?.is_empty()
            && !self.inputs()?.iter().any(InputV1::signer)
            && !outputs.is_empty()
            && !intent_output;

        if !fits {
            return Err(SpecError::BadCode);
        }

        Ok(())
    }

    /// A landed output is a scalar of fixed size, and a read reports none.
    fn check_landed_outputs(&self, counts: Counts) -> Result<(), SpecError> {
        let landed = self.landed_outputs()?;

        if self.is_read() && !landed.is_empty() {
            return Err(SpecError::BadCode);
        }

        landed.iter().try_for_each(|output| self.check_landed_output(counts, output))
    }

    /// A landed output's display names a mint. The planner reads its decimals from the chain.
    fn check_landed_output(&self, counts: Counts, output: &LandedOutputV1) -> Result<(), SpecError> {
        self.text(output.name)?;
        let value_type = output.value_type()?;

        if value_type.fixed_len().is_none() {
            return Err(SpecError::BadCode);
        }

        if matches!(output.display.get()?, Display::AmountDecimals { .. }) {
            return Err(SpecError::BadIndex);
        }

        self.check_display(counts, value_type, output.display.get()?)
    }

    fn check_output_displays(&self, counts: Counts) -> Result<(), SpecError> {
        self.outputs()?
            .iter()
            .try_for_each(|output| self.check_display(counts, output.value_type()?, output.display.get()?))
    }

    /// A client can offer every input: the display names it, the client fills it, or it is an
    /// option.
    fn check_display_coverage(&self) -> Result<(), SpecError> {
        let bit = |index: u8| 1u64.checked_shl(u32::from(index)).unwrap_or(0);
        let shown = self.display()?.placeholders().fold(0, |shown, placeholder| match placeholder {
            Ok(Placeholder::Input(index)) => shown | bit(u8::from(index)),
            Ok(
                Placeholder::ImplementationInput(_)
                | Placeholder::Output(_)
                | Placeholder::Payer(_)
                | Placeholder::Account(_),
            )
            | Err(_) => shown,
        });
        let sourced = self.input_sources()?.iter().fold(0, |sourced, entry| sourced | bit(entry.input.into()));

        self.inputs()?.iter().zip(0u8..).try_for_each(|(input, index)| {
            let covered = input.signer() || input.optional() || (shown | sourced) & bit(index) != 0;

            match covered {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    /// An `amount` display names a mint for an integer, or a `u8` that holds its decimals, so the
    /// display can place the decimal point.
    fn check_input(&self, counts: Counts, input: &InputV1) -> Result<(), SpecError> {
        input.flags.known()?;
        self.text(input.name)?;
        input.rank()?;
        let value_type = input.value_type()?;

        let stated_intent = value_type.base == BaseType::StatedIntent;

        if value_type.base == BaseType::Intent || (stated_intent && (value_type.array || input.optional())) {
            return Err(SpecError::BadCode);
        }

        self.check_display(counts, value_type, input.display.get()?)
    }

    /// The variant of an amount display agrees with the type of the value that it names.
    pub(super) fn check_display(
        &self,
        counts: Counts,
        value_type: ValueType,
        display: Display,
    ) -> Result<(), SpecError> {
        let amount_mint = display.amount_mint()?;

        if amount_mint.is_none() {
            return Ok(());
        }

        counts.check_value(amount_mint)?;
        self.check_not_optional_output(amount_mint)?;

        let unit = self.amount_unit(amount_mint)?;
        let agrees = matches!(
            (display, unit),
            (Display::Amount { .. }, AmountUnit::Mint(_)) | (Display::AmountDecimals { .. }, AmountUnit::Decimals(_))
        );

        if !agrees {
            return Err(SpecError::BadIndex);
        }

        // A decimals value with a display of its own could name the first value back.
        if let AmountUnit::Decimals(value) = unit {
            if !self.display_of(value)?.is_none() {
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
        match value {
            ValueRef::Input(input) => self.entry(input)?.amount_mint(),
            ValueRef::Output(output) => self.entry(output)?.amount_mint(),
            ValueRef::None(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::NestedCall(_) => Err(SpecError::BadIndex),
        }
    }

    /// An intent output is one intent or a list of them. A read's `intent` output holds one stated
    /// intent's document, such as the intent that a multisig's transaction stores.
    fn check_output(&self, output: &OutputV1) -> Result<(), SpecError> {
        self.text(output.name)?;
        let read_states = self.is_read();

        if output.optional() {
            return self.check_optional_output(output.value_type()?);
        }

        match output.value_type()? {
            ValueType { base: BaseType::StatedIntent, array: true } => Err(SpecError::BadCode),
            ValueType { base: BaseType::StatedIntent, array: false } if !read_states => Err(SpecError::BadCode),
            _ => Ok(()),
        }
    }

    /// An optional output can be absent, so no check or display can take its value.
    fn check_not_optional_output(&self, value: ValueRef) -> Result<(), SpecError> {
        let optional = match value {
            ValueRef::Output(output) => self.outputs()?.get(usize::from(output)).is_some_and(OutputV1::optional),
            ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::NestedCall(_) => false,
        };

        match optional {
            true => Err(SpecError::BadCode),
            false => Ok(()),
        }
    }

    /// An output can be absent: a number, a bool or a string that a message prints
    /// in an optional segment. No postcondition, binding, display or read takes such a value.
    fn check_optional_output(&self, value_type: ValueType) -> Result<(), SpecError> {
        let printable = value_type.base.is_unsigned()
            || value_type.base.is_signed()
            || matches!(value_type.base, BaseType::Bool | BaseType::String);
        let fits = printable && !value_type.array && !self.is_read();

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        }
    }

    fn check_post_condition(&self, counts: Counts, condition: &PostConditionV1) -> Result<(), SpecError> {
        let check = condition.decode()?;
        check.addresses().chain(check.amount()).try_for_each(|value| self.check_not_optional_output(value))?;

        check_post_condition(counts, &check, Stater::Interface)?;

        if let Some(ValueRef::Literal(literal)) = check.amount() {
            self.literal_amount(literal)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::limits::{Exceeded, LimitError};
    use crate::test_support::InterfaceFixture;
    use crate::wire::Checked;
    use crate::{
        BaseType, Check, Display, Index, InputFlags, Interface, InterfaceDoc, LandedOutputV1, PostConditionV1, Range,
        SourcedInputV1, SpecError, ValueRef, ValueType,
    };

    fn publish(fixture: &InterfaceFixture) -> Result<(), SpecError> {
        Interface::parse_without_hints(&fixture.build()).map(|_| ())
    }

    /// A source covers an input that the display does not name. `publish` tests only that a
    /// source entry exists, and does not decode it.
    #[test]
    fn publish_refuses_an_input_that_no_display_names_and_no_source_fills() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.display = fixture.text(b"Send {i3} {i2}");
        assert_eq!(publish(&fixture), Err(SpecError::BadIndex));

        fixture.input_sources = vec![SourcedInputV1::new(1, crate::InputSource::NEW)];
        assert_eq!(publish(&fixture), Ok(()));
        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    /// The compat rule reads an input's rank, so the rank flags have one meaning at `publish`.
    #[test]
    fn publish_refuses_an_input_that_ranks_both_ways() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.inputs[3].flags = fixture.inputs[3].flags | InputFlags::RANK_HIGHER | InputFlags::RANK_LOWER;

        assert_eq!(publish(&fixture), Err(SpecError::BadCode));
    }

    /// `execute` reads the type of a landed output, so `publish` checks it.
    #[test]
    fn publish_refuses_a_landed_output_of_no_fixed_size() {
        let landed = |base| {
            let mut fixture = InterfaceFixture::token_transfer();
            let name = fixture.text(b"received");
            fixture.landed_outputs = vec![LandedOutputV1 {
                name,
                value_type: Checked::new(ValueType { base, array: false }),
                display: Checked::new(Display::default()),
            }];

            publish(&fixture)
        };

        assert_eq!(landed(BaseType::U64), Ok(()));
        assert_eq!(landed(BaseType::String), Err(SpecError::BadCode));
    }

    /// The bytes of the token transfer fixture, with `change` applied to its fixed part.
    fn changed(change: impl FnOnce(&mut InterfaceDoc)) -> Vec<u8> {
        let mut bytes = InterfaceFixture::token_transfer().build();
        change(bytemuck::from_bytes_mut(&mut bytes[..size_of::<InterfaceDoc>()]));

        bytes
    }

    /// A hint table is opaque at `publish`, but it must lie inside the document.
    #[test]
    fn publish_refuses_a_hint_table_outside_the_document() {
        let end = u16::try_from(InterfaceFixture::token_transfer().build().len()).unwrap();
        let bytes = changed(|fixed| fixed.output_intent_sources = crate::Table::new(end, 1));

        assert_eq!(Interface::parse_without_hints(&bytes).err(), Some(SpecError::NotCanonical));
    }

    /// Two tables that hold the same bytes pass the bounds checks, so only the layout check
    /// refuses them.
    #[test]
    fn publish_refuses_a_table_that_aliases_another() {
        let bytes = changed(|fixed| fixed.outputs = crate::Table::new(fixed.inputs.offset(), 1));

        assert_eq!(Interface::parse_without_hints(&bytes).err(), Some(SpecError::NotCanonical));
    }

    #[test]
    fn publish_refuses_a_reserved_byte_that_is_not_zero() {
        let bytes = changed(|fixed| fixed.reserved = bytemuck::cast([0u8, 0, 0, 0, 0, 0, 0, 1]));

        assert_eq!(Interface::parse_without_hints(&bytes).err(), Some(SpecError::NotCanonical));
        assert!(Interface::parse_published(&bytes).is_ok());
    }

    /// The pool fills the document after the last table, so a text past its end is refused.
    #[test]
    fn publish_refuses_a_text_past_the_end_of_the_pool() {
        let bytes = changed(|fixed| fixed.display = crate::Text::new(u16::MAX, 1));

        assert_eq!(Interface::parse_without_hints(&bytes).err(), Some(SpecError::NotCanonical));
    }

    /// The derived limit check names the table by its field.
    #[test]
    fn check_limits_refuses_a_table_over_its_limit() {
        let mut fixture = InterfaceFixture::token_transfer();
        assert_eq!(Interface::parse(&fixture.build()).unwrap().check_limits(), Ok(()));

        fixture.keywords = vec![crate::Text::default(); crate::limits::KEYWORDS + 1];
        let bytes = fixture.build();
        let exceeded =
            Exceeded { what: "keywords", count: crate::limits::KEYWORDS + 1, limit: crate::limits::KEYWORDS };

        assert_eq!(Interface::parse_published(&bytes).unwrap().check_limits(), Err(LimitError::Exceeded(exceeded)));
    }

    #[test]
    fn publish_accepts_a_bad_keyword_that_every_reader_refuses() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.keywords = vec![fixture.text(b"Not Lowercase")];

        assert_eq!(publish(&fixture), Ok(()));
        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadText));
    }

    #[test]
    fn refuses_an_amount_display_whose_mint_is_not_a_mint() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.inputs[3].display =
            crate::wire::Checked::new(crate::Display::Amount { mint: ValueRef::Input(Index::new(1)) });

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_invokes_only_in_an_interface() {
        let mut fixture = InterfaceFixture::token_transfer();
        *fixture.post_conditions.first_mut().unwrap() =
            PostConditionV1::new(Check::InvokesOnly { programs: Range::new(0, 0) });

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    #[test]
    fn refuses_a_condition_on_an_input_that_does_not_exist() {
        let mut fixture = InterfaceFixture::token_transfer();
        let from = ValueRef::Input(Index::new(9));
        *fixture.post_conditions.first_mut().unwrap() = PostConditionV1::new(Check::NoOtherOutflows { from });

        assert_eq!(Interface::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }
}
