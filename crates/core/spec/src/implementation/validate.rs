//! The checks that `publish` runs. After them, every accessor of the view returns `Ok`, and every
//! index that an entry holds names an entry that exists, except in the client-hint tables. Those
//! are opaque bytes here: each lies inside the document, and `limits` bounds its count. `hints.rs`
//! checks what they hold, off chain.

use super::account::AddressSource;
use super::applies::{Applies, AppliesV1};
use super::entries::{AccountV1, InstructionV1, SegmentV1};
use super::fits::Implemented;
use super::names::{NameAddress, NameV1};
use super::segment::Segment;
use super::shielded::ShieldedEntry;
use super::view::Implementation;
use super::ImplementationDoc;
use crate::values::counts::{check_index, Counts};
use crate::values::post_condition::check_post_condition;
use crate::wire::IndexSet;
use crate::{InputRef, PostConditionV1, SpecError, Stater, ValueRef};

impl Implementation<'_> {
    pub(super) fn counts(&self, implemented: Implemented) -> Result<Counts, SpecError> {
        Ok(Counts {
            inputs: implemented.inputs,
            implementation_inputs: self.implementation_inputs()?.len(),
            outputs: implemented.outputs,
            accounts: self.accounts()?.len(),
            addresses: 0,
            literals: 0,
            implementation_addresses: self.implementation_addresses()?.len(),
            implementation_literals: self.implementation_literals()?.len(),
            bumps: false,
        })
    }

    pub(super) fn validate_without_hints(&self, implemented: Implemented) -> Result<(), SpecError> {
        self.check_layout()?;
        crate::wire::name::check_id_part(self.name()?)?;
        self.id_text_organization()?;
        self.validate_recipe()?;
        self.validate_shielded()?;
        self.runs()?;

        let counts = self.counts(implemented)?;
        let pool = self.pool()?;

        self.message()?.check(counts)?;
        self.check_url()?;
        self.accounts()?.iter().enumerate().try_for_each(|(position, account)| {
            pool.text(account.name)?;
            self.check_account(counts, position, account)
        })?;

        self.check_stated_payer()?;
        let call = Counts { bumps: self.recipe()?.parts().builder_call, ..counts };
        self.instructions()?.iter().try_for_each(|instruction| self.check_instruction(call, instruction))?;
        self.check_read_accounts()?;

        self.applies_checks()?.iter().try_for_each(|applies| check_applies(counts, applies))?;
        self.implementation_post_conditions()?
            .iter()
            .try_for_each(|condition| self.check_post_condition(counts, condition))?;

        self.output_bindings()?.iter().try_for_each(|binding| {
            check_index(binding.output, counts.outputs)?;
            check_index(binding.account, counts.accounts)
        })?;

        self.validate_landed(counts, implemented.landed_outputs)?;
        self.implementation_literals()?.iter().try_for_each(|literal| pool.text(literal.bytes).map(|_| ()))?;
        self.validate_declarations(counts)?;
        self.validate_stated_signers(counts)?;
        self.validate_implementation_inputs()?;
        self.names()?.iter().try_for_each(|name| self.check_name(counts, name))
    }

    /// One account at most pays for the stated intent. It is an account of a builder's
    /// call, so it is neither writable nor a signer.
    fn check_stated_payer(&self) -> Result<(), SpecError> {
        let mut payers = self.accounts()?.iter().filter(|account| account.stated_payer());
        let fits = match (payers.next(), payers.next()) {
            (None, _) => true,
            (Some(payer), None) => self.recipe()?.parts().builder_call && !payer.writable() && !payer.signer(),
            (Some(_), Some(_)) => false,
        };

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadRecipe),
        }
    }

    /// A signer reads the URL of a remote recipe, so it is a signable literal.
    fn check_url(&self) -> Result<(), SpecError> {
        match crate::template::text::signable_literal(self.url()?) {
            true => Ok(()),
            false => Err(SpecError::BadText),
        }
    }

    fn check_name(&self, counts: Counts, name: &NameV1) -> Result<(), SpecError> {
        self.name_label(name)?.check(counts)?;

        match name.address()? {
            NameAddress::Pda { program, seeds } => {
                counts.check_value(program)?;
                self.seeds_in(seeds)?.iter().try_for_each(|seed| self.check_segment(counts, seed))
            }
            NameAddress::Value { value, .. } => counts.check_value(value),
        }
    }

    /// Each part that the recipe kind does not fill is empty (`RecipeKind::parts`).
    fn validate_recipe(&self) -> Result<(), SpecError> {
        let parts = self.recipe()?.parts();
        let shielded_unused = self.fixed().shielded == ImplementationDoc::default().shielded;
        let declares = !(self.funder_slots()?.is_empty() && self.account_kinds()?.is_empty());
        let binds = !(self.output_bindings()?.is_empty() && self.implementation_post_conditions()?.is_empty());

        let fits = parts.instructions.fits(self.instructions()?.len())
            && parts.url == !self.url()?.is_empty()
            && (parts.shielded || shielded_unused)
            && (parts.builds_instructions || !(declares || binds))
            && (parts.own_inputs || self.implementation_inputs()?.is_empty());

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadRecipe),
        }
    }

    /// A shielded recipe's instructions are its notes, and it names its protocol and its circuit.
    fn validate_shielded(&self) -> Result<(), SpecError> {
        if !self.recipe()?.parts().shielded {
            return Ok(());
        }

        if !self.shielded_outputs_fit()? {
            return Err(SpecError::BadRecipe);
        }

        self.shielded_protocol()?;
        let circuit = self.shielded()?.ok_or(SpecError::BadRecipe)?.circuit;

        if circuit.is_empty() {
            return Err(SpecError::BadRecipe);
        }

        self.text(circuit.name).map(|_| ())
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
        account.flags.known()?;

        let earlier = Counts { accounts: position, ..counts };

        match account.address()? {
            // `Static` is the one form of an address of the implementation.
            AddressSource::Value { value: ValueRef::ImplementationAddress(_), .. } => Err(SpecError::BadCode),
            AddressSource::Value { value, .. } => earlier.check_value(value),
            AddressSource::Static { address, .. } => check_index(address, counts.implementation_addresses),
            AddressSource::Pda { program, seeds, .. } => {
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

    /// The fixed part names exactly the accounts whose bytes an instruction reads.
    fn check_read_accounts(&self) -> Result<(), SpecError> {
        let read = self.instructions()?.iter().try_fold(IndexSet::EMPTY, |read, instruction| {
            SegmentV1::read_accounts(self.instruction_segments(instruction)?).map(|segments| read.union(segments))
        })?;

        match read == self.read_accounts() {
            true => Ok(()),
            false => Err(SpecError::BadRecipe),
        }
    }

    pub(super) fn check_segment(&self, counts: Counts, segment: &SegmentV1) -> Result<(), SpecError> {
        match segment.decode()? {
            Segment::Literal { bytes, .. } => self.text(bytes).map(|_| ()),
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

fn check_applies(counts: Counts, applies: &AppliesV1) -> Result<(), SpecError> {
    match applies.applies()? {
        Applies::Owner { value, owner, discriminator } => {
            discriminator.prefix()?;
            counts.check_value(value)?;
            check_index(owner, counts.implementation_addresses)
        }
        Applies::HasExtension { value, owner, .. } | Applies::LacksExtension { value, owner, .. } => {
            counts.check_value(value)?;
            check_index(owner, counts.implementation_addresses)
        }
        Applies::InputEquals { input, address, .. } | Applies::InputNotEquals { input, address, .. } => {
            check_input(counts, input)?;
            check_index(address, counts.implementation_addresses)
        }
        Applies::InputPresent { input, .. }
        | Applies::InputAbsent { input, .. }
        | Applies::InputAtLeast { input, .. } => check_input(counts, input),
    }
}

fn check_input(counts: Counts, input: InputRef) -> Result<(), SpecError> {
    counts.check_value(input.into())
}

#[cfg(test)]
mod tests {
    use crate::test_support::Fixture;
    use crate::wire::Checked;
    use crate::{
        AddressSource, Check, Implementation, ImplementationDoc, Index, InstructionV1, PostConditionV1, Range,
        RecipeKind, SpecError, ValueRef,
    };

    /// A hint table is opaque at `publish`, but it must lie inside the document.
    #[test]
    fn publish_refuses_a_hint_table_outside_the_document() {
        let mut bytes = Fixture::system_transfer().build();
        let end = u16::try_from(bytes.len()).unwrap();
        let fixed: &mut ImplementationDoc = bytemuck::from_bytes_mut(&mut bytes[..size_of::<ImplementationDoc>()]);
        fixed.compute_nodes = crate::Table::new(end, 1);

        assert!(Implementation::parse(&bytes).is_err());
    }

    /// The id text is the organization, the name and the version, so a reader can print it alone.
    #[test]
    fn the_id_text_names_the_document() {
        let mut fixture = Fixture::system_transfer();
        let parsed = fixture.build();
        assert_eq!(Implementation::parse(&parsed).unwrap().id_text_organization(), Ok("chewing.glass"));

        for refused in [
            &b"chewing.glass/system.token.transfer@0.0.1"[..],
            b"/system.token.transfer@0.0.0",
            b"x y/system.token.transfer@0.0.0",
        ] {
            fixture.id_text = fixture.text(refused);

            assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::NameMismatch), "{refused:?}");
        }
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

    /// A resolve reads the set in place of the segments, so `publish` refuses a set that differs.
    #[test]
    fn refuses_read_accounts_that_differ_from_the_segments() {
        let mut fixture = Fixture::system_transfer();
        fixture.segments.push(crate::SegmentV1::new(crate::Segment::account_bytes(Index::new(1), Index::new(0), 0, 1)));
        fixture.instructions[0].segments = Range::new(0, 3);
        let mut bytes = fixture.build();
        assert!(Implementation::parse(&bytes).is_ok_and(|parsed| parsed.read_accounts().iter().eq([Index::new(1)])));

        for wrong in [0, 0b1, 0b11] {
            let fixed: &mut ImplementationDoc = bytemuck::from_bytes_mut(&mut bytes[..size_of::<ImplementationDoc>()]);
            fixed.read_accounts = crate::wire::PodU64::new(wrong);

            assert_eq!(Implementation::parse(&bytes).err(), Some(SpecError::BadRecipe), "{wrong:#b}");
        }
    }

    #[test]
    fn refuses_an_instruction_account_outside_the_table() {
        let mut fixture = Fixture::system_transfer();
        fixture.instruction_accounts = vec![Index::new(0), Index::new(5)];

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_an_account_bytes_address_that_reads_a_later_account() {
        let mut fixture = Fixture::system_transfer();
        let first = fixture.accounts.first_mut().unwrap();
        first.address = Checked::new(AddressSource::account_bytes(Index::new(1), Index::new(0), 8));

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadIndex));
    }

    #[test]
    fn refuses_a_static_address_in_the_form_of_a_value() {
        let mut fixture = Fixture::system_transfer();
        let address = Index::new(0);
        fixture.accounts.first_mut().unwrap().address = Checked::new(AddressSource::static_address(address));
        assert!(Implementation::parse(&fixture.build()).is_ok());

        let value = AddressSource::value(ValueRef::ImplementationAddress(address));
        fixture.accounts.first_mut().unwrap().address = Checked::new(value);
        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadCode));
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
        fixture.accounts.first_mut().unwrap().address = Checked::from_bytes([9, 0, 0, 0, 0, 0, 0]);

        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }
}
