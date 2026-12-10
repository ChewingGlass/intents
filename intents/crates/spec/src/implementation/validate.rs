//! The checks that `Implementation::parse` runs. After them, every accessor of the view returns
//! `Ok`, and every index that an entry holds names an entry that exists.

use super::account::AddressSource;
use super::names::NameV1;
use super::segment::Segment;
use super::shielded::ShieldedEntry;
use super::view::Implementation;
use super::wire::{
    AccountV1, AppliesKind, AppliesV1, ImplementationDocV1, InstructionV1, RecipeKind, SegmentV1, EXTENSION_BYTES,
    MAX_DISCRIMINATOR,
};
use crate::counts::{check_index, Counts};
use crate::{CheckKind, PostConditionV1, SpecError, TableRefV1, ValueRef, ValueSource};

impl Implementation<'_> {
    pub(super) fn validate(&self) -> Result<(), SpecError> {
        crate::name::check_id_part(self.name()?)?;
        self.validate_recipe()?;
        self.validate_recipe_parts()?;

        let counts = Counts {
            inputs: None,
            implementation_inputs: self.implementation_inputs()?.len(),
            outputs: None,
            accounts: self.accounts()?.len(),
            addresses: self.addresses()?.len(),
            literals: self.literals()?.len(),
            bumps: false,
        };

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
        self.validate_applies_messages()?;
        self.post_conditions()?.iter().try_for_each(|condition| self.check_post_condition(counts, condition))?;

        self.output_bindings()?.iter().try_for_each(|binding| check_index(binding.account, counts.accounts))?;
        self.literals()?.iter().try_for_each(|literal| self.text(literal.bytes).map(|_| ()))?;
        self.validate_compute(counts)?;
        self.validate_declarations(counts)?;
        self.validate_stated_signers(counts)?;
        self.validate_implementation_inputs(counts)?;
        self.names()?.iter().try_for_each(|name| self.check_name(counts, name))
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
                self.seeds(seeds)?.iter().try_for_each(|seed| self.check_segment(counts, seed))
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
        Ok(self.output_bindings()?.is_empty() && self.post_conditions()?.is_empty())
    }

    /// A flow's tables and tier, a shielded recipe's part, and a static read's outputs are empty or
    /// zero unless the recipe is theirs, so a document has one encoding.
    fn validate_recipe_parts(&self) -> Result<(), SpecError> {
        let fixed = self.fixed();
        let recipe = self.recipe()?;
        let empty = |tables: &[TableRefV1]| tables.iter().all(|table| table.count == 0);
        let flow_unused = empty(&[fixed.steps, fixed.step_inputs, fixed.conditions]) && fixed.flow_max_tier == 0;
        let shielded_unused = fixed.shielded == ImplementationDocV1::default().shielded;

        if (recipe != RecipeKind::Flow && !flow_unused)
            || (recipe != RecipeKind::Shielded && !shielded_unused)
            || (recipe != RecipeKind::Read && fixed.read_outputs.count != 0)
        {
            return Err(SpecError::BadRecipe);
        }

        self.validate_landed()?;
        self.validate_read_bindings()?;

        match self.recipe()? {
            RecipeKind::Flow => self.validate_flow(self.literals()?.len()),
            RecipeKind::Read => self.validate_read(),
            RecipeKind::Static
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
            let segments = instruction.segments.count;
            let segments_fit = match self.shielded_entry(index)? {
                Some(ShieldedEntry::Note) => segments >= 2,
                Some(ShieldedEntry::Deposit | ShieldedEntry::Withdrawal) => segments == 2,
                None => false,
            };

            Ok::<_, SpecError>(
                fit && Some(instruction.program) == pool && instruction.accounts.count == 1 && segments_fit,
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
            AddressSource::Static { address } => check_index(address, counts.addresses),
            AddressSource::Pda { program, seeds } => {
                earlier.check_value(program)?;
                self.seeds(seeds)?.iter().try_for_each(|seed| self.check_segment(earlier, seed))
            }
            AddressSource::Ata { owner, mint, token_program } => {
                [owner, mint, token_program].into_iter().try_for_each(|value| earlier.check_value(value))
            }
            AddressSource::AccountBytes { account, owner, .. } => {
                check_index(account, position)?;
                check_index(owner, counts.addresses)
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
                check_index(owner, counts.addresses)
            }
        }
    }

    fn check_post_condition(&self, counts: Counts, condition: &PostConditionV1) -> Result<(), SpecError> {
        condition.check_message_absent()?;
        self.post_condition_message(condition)?.check(counts)?;
        condition.args.iter().try_for_each(|arg| counts.check_value(ValueRef::try_from(*arg)?))?;

        match CheckKind::try_from(condition.check)? {
            CheckKind::InvokesOnly => {
                condition.programs.within(counts.addresses)?;
            }
            CheckKind::Delegates => counts.check_value(ValueRef::try_from(condition.delegate())?)?,
            _ if condition.programs.count != 0 => return Err(SpecError::BadCode),
            CheckKind::SetsAuthority
            | CheckKind::Outflow
            | CheckKind::Inflow
            | CheckKind::NoOtherOutflows
            | CheckKind::NoAuthorityChange
            | CheckKind::NoDelegate
            | CheckKind::NoOutflow
            | CheckKind::Closes => {}
        }

        Ok(())
    }
}

/// A bound check holds its whole bound. An extension check holds its 2-byte type.
fn check_applies(counts: Counts, applies: &AppliesV1) -> Result<(), SpecError> {
    let value = ValueRef::try_from(applies.value)?;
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
            check_index(applies.owner, counts.addresses)
        }
        AppliesKind::InputEquals | AppliesKind::InputNotEquals => {
            check_input(counts, value)?;
            check_index(applies.owner, counts.addresses)
        }
        AppliesKind::InputAtLeast | AppliesKind::InputAtMost if applies.discriminator_len != MAX_DISCRIMINATOR => {
            Err(SpecError::BadCode)
        }
        AppliesKind::InputPresent | AppliesKind::InputAbsent | AppliesKind::InputAtLeast | AppliesKind::InputAtMost => {
            check_input(counts, value)
        }
        AppliesKind::OptionEquals => {
            counts.check_value(value)?;
            check_index(applies.owner, counts.addresses)?;
            check_input(counts, applies.option_equals()?.input)
        }
    }
}

/// An input hint reads an input of the interface or of the implementation.
fn check_input(counts: Counts, value: ValueRef) -> Result<(), SpecError> {
    match value.source {
        ValueSource::Input => Ok(()),
        ValueSource::ImplementationInput => counts.check_value(value),
        ValueSource::None
        | ValueSource::Output
        | ValueSource::Payer
        | ValueSource::Account
        | ValueSource::Address
        | ValueSource::Literal
        | ValueSource::Bumps
        | ValueSource::StepOutput
        | ValueSource::StepFact
        | ValueSource::IntentInterface
        | ValueSource::IntentImplementation
        | ValueSource::StatedBuild => Err(SpecError::BadIndex),
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::Fixture;
    use crate::{
        AccountSourceKind, CheckKind, Implementation, InstructionV1, PostConditionV1, RangeV1, RecipeKind, SpecError,
        ValueRefV1,
    };

    #[test]
    fn refuses_a_program_range_on_a_check_that_names_no_programs() {
        let mut fixture = Fixture::system_transfer();
        let input = ValueRefV1 { source: 1, index: 0 };
        let none = ValueRefV1 { source: 0, index: 0 };
        let condition = PostConditionV1 {
            check: CheckKind::NoOtherOutflows.into(),
            args: [input, none, none],
            programs: RangeV1::default(),
            message: crate::PoolRefV1::default(),
        };
        fixture.post_conditions = vec![condition];
        assert!(Implementation::parse(&fixture.build()).is_ok());

        fixture.post_conditions = vec![PostConditionV1 { programs: RangeV1 { first: 0, count: 1 }, ..condition }];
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
        let instruction = InstructionV1 {
            program: 2,
            accounts: RangeV1 { first: 0, count: 2 },
            segments: RangeV1 { first: 0, count: 2 },
        };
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
