//! The checks that `publish` runs. After them, every accessor of the view returns `Ok`, and every
//! index that an entry holds names an entry that exists, except in the client-hint tables. Those
//! are opaque bytes here: each lies inside the document, and `limits` bounds its count. `hints.rs`
//! checks what they hold, off chain.

use super::account::AddressSource;
use super::names::NameV1;
use super::segment::Segment;
use super::shielded::ShieldedEntry;
use super::view::Implementation;
use super::wire::{
    AccountV1, AppliesKind, AppliesV1, InstructionV1, RecipeKind, SegmentV1, EXTENSION_BYTES, MAX_DISCRIMINATOR,
};
use super::ImplementationDoc;
use crate::counts::{check_index, Counts};
use crate::post_condition::check_post_condition;
use crate::wire::{
    ComputeNodeV1, EventFieldV1, EventFilterV1, EventTypeV1, EventV1, ImplementationInputKindV1, LandedV1, OutcomeV1,
    ReadBindingV1, ReadInputV1,
};
use crate::{InputTable, PostConditionV1, SpecError, Stater, Text, ValueRef};

impl<'a> Implementation<'a> {
    /// Reads an implementation with the checks of `publish`, which skip what the client hints hold.
    /// A reader that shows or uses a hint calls `Implementation::parse`.
    pub fn parse_without_hints(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let implementation = Self::parse_published(bytes)?;
        implementation.validate_without_hints()?;

        Ok(implementation)
    }

    pub(super) fn counts(&self) -> Result<Counts, SpecError> {
        Ok(Counts {
            inputs: None,
            implementation_inputs: self.implementation_inputs()?.len(),
            outputs: None,
            accounts: self.accounts()?.len(),
            addresses: 0,
            literals: 0,
            implementation_addresses: self.implementation_addresses()?.len(),
            implementation_literals: self.implementation_literals()?.len(),
            bumps: false,
        })
    }

    pub(super) fn validate_without_hints(&self) -> Result<(), SpecError> {
        self.check_layout()?;
        crate::name::check_id_part(self.name()?)?;
        self.validate_recipe()?;
        self.validate_recipe_parts()?;

        let counts = self.counts()?;

        self.message()?.check(counts)?;
        self.check_url()?;
        self.accounts()?
            .iter()
            .enumerate()
            .try_for_each(|(position, account)| self.check_account(counts, position, account))?;
        self.check_stated_payer()?;
        let call = Counts { bumps: self.recipe()? == RecipeKind::Program, ..counts };
        self.instructions()?.iter().try_for_each(|instruction| self.check_instruction(call, instruction))?;

        self.applies()?.iter().try_for_each(|applies| check_applies(counts, applies))?;
        self.implementation_post_conditions()?
            .iter()
            .try_for_each(|condition| self.check_post_condition(counts, condition))?;

        self.output_bindings()?.iter().try_for_each(|binding| check_index(binding.account, counts.accounts))?;
        self.implementation_literals()?.iter().try_for_each(|literal| self.text(literal.bytes).map(|_| ()))?;
        self.validate_declarations(counts)?;
        self.validate_stated_signers(counts)?;
        self.validate_implementation_inputs()?;
        self.names()?.iter().try_for_each(|name| self.check_name(counts, name))?;
        self.check_hint_tables()
    }

    /// Each client-hint table lies inside the document.
    fn check_hint_tables(&self) -> Result<(), SpecError> {
        let fixed = self.fixed();

        self.table::<Text>(fixed.applies_messages)?;
        self.table::<EventV1>(fixed.events)?;
        self.table::<EventFieldV1>(fixed.event_fields)?;
        self.table::<EventTypeV1>(fixed.event_types)?;
        self.table::<LandedV1>(fixed.landed)?;
        self.table::<EventFilterV1>(fixed.event_filters)?;
        self.table::<OutcomeV1>(fixed.outcomes)?;
        self.table::<LandedV1>(fixed.outcome_outputs)?;
        self.table::<ComputeNodeV1>(fixed.compute_nodes)?;
        self.table::<u8>(fixed.computed_outputs)?;
        self.table::<ReadBindingV1>(fixed.read_bindings)?;
        self.table::<ImplementationInputKindV1>(fixed.implementation_input_kinds)?;
        self.table::<super::ImplementationSourcedInputV1>(fixed.implementation_input_sources)?;
        self.table::<ReadInputV1>(fixed.implementation_read_inputs)?;

        Ok(())
    }

    /// One account at most pays for the stated intent. It is an account of a builder's
    /// call, so it is neither writable nor a signer.
    fn check_stated_payer(&self) -> Result<(), SpecError> {
        let mut payers = self.accounts()?.iter().filter(|account| account.stated_payer());
        let fits = match (payers.next(), payers.next()) {
            (None, _) => true,
            (Some(payer), None) => self.recipe()? == RecipeKind::Program && !payer.writable() && !payer.signer(),
            (Some(_), Some(_)) => false,
        };

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadRecipe),
        }
    }

    /// A signer reads the URL of a remote recipe, so it is a signable literal.
    fn check_url(&self) -> Result<(), SpecError> {
        match crate::text::signable_literal(self.url()?) {
            true => Ok(()),
            false => Err(SpecError::BadText),
        }
    }

    fn check_name(&self, counts: Counts, name: &NameV1) -> Result<(), SpecError> {
        self.name_label(name)?.check(counts)?;

        match name.address()? {
            AddressSource::Pda { program, seeds } => {
                counts.check_value(program)?;
                self.seeds_in(seeds)?.iter().try_for_each(|seed| self.check_segment(counts, seed))
            }
            AddressSource::Value(value) => counts.check_value(value),
            AddressSource::Static { .. } | AddressSource::Ata { .. } | AddressSource::AccountBytes { .. } => {
                Err(SpecError::BadCode)
            }
        }
    }

    fn validate_recipe(&self) -> Result<(), SpecError> {
        let instruction_count = self.instructions()?.len();
        let has_url = !self.url()?.is_empty();

        let fits = match self.recipe()? {
            RecipeKind::Static => instruction_count > 0 && !has_url,
            RecipeKind::Program => instruction_count == 1 && !has_url,
            RecipeKind::Remote | RecipeKind::RemoteTransaction => instruction_count == 0 && has_url,
            RecipeKind::RemoteOutputs => instruction_count == 0 && has_url && self.reads_only()?,
            RecipeKind::Shielded => instruction_count > 0 && !has_url && self.shielded_outputs_fit()?,
            RecipeKind::Flow => instruction_count == 0 && !has_url && self.accounts()?.is_empty(),
            RecipeKind::Read => instruction_count == 0 && !has_url && self.reads_only()?,
        };

        if !fits {
            return Err(SpecError::BadRecipe);
        }

        Ok(())
    }

    /// A read builds no instructions, so nothing binds an output to an account and no postcondition
    /// bounds it.
    fn reads_only(&self) -> Result<bool, SpecError> {
        Ok(self.output_bindings()?.is_empty() && self.implementation_post_conditions()?.is_empty())
    }

    /// A flow's tables and tier and a shielded recipe's part are empty or zero unless the recipe is
    /// theirs, so a document has one encoding.
    fn validate_recipe_parts(&self) -> Result<(), SpecError> {
        let fixed = self.fixed();
        let recipe = self.recipe()?;
        let flow_counts = [
            fixed.steps.count(),
            fixed.step_inputs.count(),
            fixed.outcomes.count(),
            fixed.outcome_outputs.count(),
            fixed.event_filters.count(),
        ];
        let flow_unused = flow_counts.iter().all(|count| *count == 0) && fixed.flow_max_tier == 0;
        let shielded_unused = fixed.shielded == ImplementationDoc::default().shielded;

        if (recipe != RecipeKind::Flow && !flow_unused) || (recipe != RecipeKind::Shielded && !shielded_unused) {
            return Err(SpecError::BadRecipe);
        }

        match self.recipe()? {
            RecipeKind::Flow => self.validate_flow(self.implementation_literals()?.len()),
            RecipeKind::Static
            | RecipeKind::Read
            | RecipeKind::Program
            | RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::RemoteOutputs => Ok(()),
            RecipeKind::Shielded => {
                self.shielded_protocol()?;
                let circuit = self.shielded()?.ok_or(SpecError::BadRecipe)?.circuit;

                if circuit.is_empty() {
                    return Err(SpecError::BadRecipe);
                }

                self.text(circuit.name).map(|_| ())
            }
        }
    }

    /// Each entry names the pool as its program and one account. A note has at least the asset and
    /// the amount, and a deposit or a withdrawal has exactly those two.
    fn shielded_outputs_fit(&self) -> Result<bool, SpecError> {
        let instructions = self.instructions()?;
        let pool = instructions.first().map(|instruction| instruction.program);
        let entries_fit = instructions.iter().enumerate().try_fold(true, |fit, (index, instruction)| {
            let segments = instruction.segments.count();
            let segments_fit = match self.shielded_entry(index)? {
                Some(ShieldedEntry::Note) => segments >= 2,
                Some(ShieldedEntry::Deposit | ShieldedEntry::Withdrawal) => segments == 2,
                None => false,
            };

            Ok::<_, SpecError>(
                fit && Some(instruction.program) == pool && instruction.accounts.count() == 1 && segments_fit,
            )
        })?;

        Ok(!self.accounts()?.is_empty() && entries_fit)
    }

    /// An account can name only accounts before it, so resolving the table in order never loops.
    fn check_account(&self, counts: Counts, position: usize, account: &AccountV1) -> Result<(), SpecError> {
        account.check_flags()?;
        self.text(account.name)?;

        let earlier = Counts { accounts: position, ..counts };

        match account.address()? {
            AddressSource::Value(value) => earlier.check_value(value),
            AddressSource::Static { address } => check_index(address, counts.implementation_addresses),
            AddressSource::Pda { program, seeds } => {
                earlier.check_value(program)?;
                self.seeds_in(seeds)?.iter().try_for_each(|seed| self.check_segment(earlier, seed))
            }
            AddressSource::Ata { owner, mint, token_program } => {
                [owner, mint, token_program].into_iter().try_for_each(|value| earlier.check_value(value))
            }
            AddressSource::AccountBytes { account, owner, .. } => {
                check_index(account, position)?;
                check_index(owner, counts.implementation_addresses)
            }
        }
    }

    fn check_instruction(&self, counts: Counts, instruction: &InstructionV1) -> Result<(), SpecError> {
        check_index(instruction.program, counts.accounts)?;

        self.instruction_accounts(instruction)?
            .iter()
            .try_for_each(|account| check_index(*account, counts.accounts))?;
        self.instruction_segments(instruction)?.iter().try_for_each(|segment| self.check_segment(counts, segment))
    }

    pub(super) fn check_segment(&self, counts: Counts, segment: &SegmentV1) -> Result<(), SpecError> {
        match segment.decode()? {
            Segment::Literal(bytes) => self.text(bytes).map(|_| ()),
            Segment::Reference { value, .. } => counts.check_value(value),
            Segment::AccountBytes { account, owner, .. } => {
                check_index(account, counts.accounts)?;
                check_index(owner, counts.implementation_addresses)
            }
        }
    }

    fn check_post_condition(&self, counts: Counts, condition: &PostConditionV1) -> Result<(), SpecError> {
        let check = condition.decode()?;
        check_post_condition(counts, &check, Stater::Implementation)?;

        if let Some(ValueRef::ImplementationLiteral(literal)) = check.amount() {
            self.literal_amount(literal)?;
        }

        Ok(())
    }
}

/// A bound check holds its whole bound. An extension check holds its 2-byte type.
fn check_applies(counts: Counts, applies: &AppliesV1) -> Result<(), SpecError> {
    let value = applies.value.get()?;
    let kind = AppliesKind::try_from(applies.kind)?;

    if applies.discriminator_len > MAX_DISCRIMINATOR {
        return Err(SpecError::BadCode);
    }

    if kind.is_extension() && applies.discriminator_len != EXTENSION_BYTES {
        return Err(SpecError::BadCode);
    }

    match kind {
        AppliesKind::Owner | AppliesKind::HasExtension | AppliesKind::LacksExtension => {
            counts.check_value(value)?;
            check_index(applies.owner, counts.implementation_addresses)
        }
        AppliesKind::InputEquals | AppliesKind::InputNotEquals => {
            check_input(counts, value)?;
            check_index(applies.owner, counts.implementation_addresses)
        }
        AppliesKind::InputAtLeast if applies.discriminator_len != MAX_DISCRIMINATOR => Err(SpecError::BadCode),
        AppliesKind::InputPresent | AppliesKind::InputAbsent | AppliesKind::InputAtLeast => check_input(counts, value),
    }
}

/// An input hint reads an input of the interface or of the implementation.
fn check_input(counts: Counts, value: ValueRef) -> Result<(), SpecError> {
    match value.input_table() {
        Some(InputTable::Interface) => Ok(()),
        Some(InputTable::Implementation) => counts.check_value(value),
        None => Err(SpecError::BadIndex),
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::Checked;
    use crate::test_support::Fixture;
    use crate::Check;
    use crate::{
        AccountSourceKind, Implementation, ImplementationDoc, Index, InstructionV1, PostConditionV1, Range, RecipeKind,
        SpecError, ValueRef,
    };

    /// A hint table is opaque at `publish`, but it must lie inside the document.
    #[test]
    fn publish_refuses_a_hint_table_outside_the_document() {
        let mut bytes = Fixture::system_transfer().build();
        let end = u16::try_from(bytes.len()).unwrap();
        let fixed: &mut ImplementationDoc = bytemuck::from_bytes_mut(&mut bytes[..size_of::<ImplementationDoc>()]);
        fixed.compute_nodes = crate::Table::new(end, 1);

        assert!(Implementation::parse_without_hints(&bytes).is_err());
    }

    #[test]
    fn refuses_a_program_range_on_a_check_that_names_no_programs() {
        let mut fixture = Fixture::system_transfer();
        let condition = PostConditionV1::new(Check::NoOtherOutflows { from: ValueRef::Input(Index::new(0)) });
        fixture.post_conditions = vec![condition];
        assert!(Implementation::parse(&fixture.build()).is_ok());

        let programs = Checked::from_bytes([3, 1, 0, 0, 0, 0, 0, 0, 1]);
        fixture.post_conditions = vec![PostConditionV1 { condition: programs }];
        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    #[test]
    fn refuses_an_instruction_account_outside_the_table() {
        let mut fixture = Fixture::system_transfer();
        fixture.instruction_accounts = vec![0, 5];

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_an_account_bytes_address_that_reads_a_later_account() {
        let mut fixture = Fixture::system_transfer();
        let first = fixture.accounts.first_mut().unwrap();
        first.source = AccountSourceKind::AccountBytes.into();
        first.payload = [1, 0, 8, 0, 0, 0];

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_a_program_recipe_with_two_instructions() {
        let mut fixture = Fixture::system_transfer();
        fixture.recipe = RecipeKind::Program;
        let instruction =
            InstructionV1 { program: crate::Index::new(2), accounts: Range::new(0, 2), segments: Range::new(0, 2) };
        fixture.instructions = vec![instruction, instruction];

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadRecipe));
    }

    #[test]
    fn refuses_a_static_recipe_with_a_url() {
        let mut fixture = Fixture::system_transfer();
        fixture.url = fixture.text(b"https://example.invalid");

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadRecipe));
    }

    #[test]
    fn refuses_an_unknown_account_source() {
        let mut fixture = Fixture::system_transfer();
        fixture.accounts.first_mut().unwrap().source = 9;

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }
}
