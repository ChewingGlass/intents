use super::entries::{AccountV1, RecipeKind, Runs, SegmentV1, Tier};
use super::{AddressSource, ImplementationDoc};
use crate::template::Template;
use crate::wire::document::{DocumentView, NamedPart, RecipePart};
use crate::wire::{Accounts, DocumentIdV1, ImplementationAddresses, Index, Range, Seeds};
use crate::{Address, SpecError, Text};

/// An implementation document that `parse` validated, borrowed from its bytes.
pub type Implementation<'a> = DocumentView<'a, ImplementationDoc>;

#[cfg(not(target_os = "solana"))]
impl crate::wire::document::CheckedPart for ImplementationDoc {
    fn validate(document: &Implementation<'_>) -> Result<(), SpecError> {
        document.validate()
    }
}

impl NamedPart for ImplementationDoc {
    fn id(&self) -> &DocumentIdV1 {
        &self.id
    }

    fn name(&self) -> Text {
        self.name
    }
}

impl RecipePart for ImplementationDoc {
    type Literals = crate::wire::ImplementationLiterals;
}

impl<'a> Implementation<'a> {
    pub fn implements(&self) -> &'a DocumentIdV1 {
        &self.fixed().implements
    }

    /// The genesis hash of the implementation's cluster.
    pub fn cluster(&self) -> &'a crate::Address {
        &self.fixed().cluster
    }

    pub fn recipe(&self) -> Result<RecipeKind, SpecError> {
        self.fixed().recipe_kind.get()
    }

    pub fn runs(&self) -> Result<Runs, SpecError> {
        self.fixed().runs.get()
    }

    /// The recipe's trust tier, which the recipe kind fixes.
    pub fn tier(&self) -> Result<Tier, SpecError> {
        Ok(self.recipe()?.tier())
    }

    pub fn message(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().message)?))
    }

    /// Empty unless the recipe is remote. A signer reads it, so it is a signable literal.
    pub fn url(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().url)
    }

    /// The index of the account that pays for the stated intent, if an account does.
    pub fn stated_payer(&self) -> Result<Option<Index<Accounts>>, SpecError> {
        let position = self.accounts()?.iter().position(AccountV1::stated_payer);

        position.map(|position| u8::try_from(position).map(Index::new).map_err(|_| SpecError::OutOfBounds)).transpose()
    }

    /// The builder of a `Program` recipe, which the document must name with a static address.
    pub fn builder(&self) -> Result<&'a Address, SpecError> {
        let call = self.instructions()?.first().ok_or(SpecError::BadRecipe)?;
        let AddressSource::Static { address, .. } = self.entry::<Accounts>(call.program)?.address()? else {
            return Err(SpecError::BadRecipe);
        };

        self.entry::<ImplementationAddresses>(address)
    }

    /// The seeds of a PDA, from the range in its `AddressSource::Pda`.
    pub fn seeds_in(&self, seeds: Range<Seeds>) -> Result<&'a [SegmentV1], SpecError> {
        self.resolve(seeds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Fixture;
    use crate::{Encoding, Index, PostConditionV1, Segment, ValueRef};

    #[test]
    fn reads_a_static_system_transfer() {
        let bytes = Fixture::system_transfer().build();
        let implementation = Implementation::parse(&bytes).unwrap();

        assert_eq!(implementation.recipe(), Ok(RecipeKind::Static));
        assert_eq!(implementation.name().unwrap(), b"system.token.transfer");
        assert_eq!(implementation.message().unwrap().as_bytes(), b"transfer {i3} lamports from {i0} to {i1}");

        let from = implementation.accounts().unwrap().first().unwrap();
        assert!(from.writable() && from.signer());
        assert_eq!(from.address(), Ok(AddressSource::value(ValueRef::Input(Index::new(0)))));

        let instruction = implementation.instructions().unwrap().first().unwrap();
        let segments = implementation.instruction_segments(instruction).unwrap();
        let Ok(Segment::Literal { bytes: discriminator, .. }) = segments.first().unwrap().decode() else {
            panic!("the first segment is the discriminator literal");
        };

        assert_eq!(u8::from(instruction.program), 2);
        assert_eq!(implementation.instruction_accounts(instruction).unwrap(), &[Index::new(0), Index::new(1)]);
        assert_eq!(implementation.text(discriminator).unwrap(), &[2, 0, 0, 0]);
        assert_eq!(segments[1].decode(), Ok(Segment::reference(ValueRef::Input(Index::new(3)), Encoding::U64Le)));
    }

    #[test]
    fn refuses_a_document_cut_short() {
        let bytes = Fixture::system_transfer().build();

        assert!(Implementation::parse(&bytes[..bytes.len().saturating_sub(1)]).is_err());
    }

    /// `parse` runs the implementation's own checks, which `parse_published` skips.
    #[test]
    fn parse_refuses_an_implementation_that_fails_its_checks() {
        let mut fixture = Fixture::system_transfer();
        fixture.post_conditions.push(PostConditionV1 { condition: crate::wire::Checked::from_bytes([0xff; 9]) });
        let bytes = fixture.build();

        assert!(Implementation::parse_published(&bytes).is_ok());
        assert!(Implementation::parse(&bytes).is_err());
    }

    /// A document written before `runs` holds zero in the byte, so it runs through `execute`.
    #[test]
    fn runs_reads_its_byte_and_refuses_an_unknown_one() {
        let mut fixture = Fixture::system_transfer();
        assert_eq!(Implementation::parse(&fixture.build()).unwrap().runs(), Ok(Runs::Execute));

        fixture.runs = Runs::Direct;
        let mut bytes = fixture.build();
        assert_eq!(Implementation::parse(&bytes).unwrap().runs(), Ok(Runs::Direct));

        bytes[core::mem::offset_of!(ImplementationDoc, runs)] = 2;
        assert_eq!(Implementation::parse(&bytes).err(), Some(crate::SpecError::BadCode));
    }

    #[test]
    fn parse_accepts_the_result_flag_and_refuses_an_unknown_bit() {
        let mut fixture = Fixture::system_transfer();
        fixture.accounts[1] = fixture.accounts[1].with_result();
        assert!(Implementation::parse(&fixture.build()).unwrap().accounts().unwrap()[1].result());

        fixture.accounts[1].flags = crate::AccountFlags::from_bits(16);
        assert_eq!(Implementation::parse(&fixture.build()).err(), Some(crate::SpecError::BadCode));
    }

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Implementation>(), 3 * core::mem::size_of::<usize>());
    }
}
