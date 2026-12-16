use super::wire::{AccountV1, AppliesV1, ImplementationDocV1, InstructionV1, OutputBindingV1, RecipeKind, SegmentV1};
use crate::document::{DocumentView, FixedPart, NamedPart, RecipePart};
use crate::layout::{Range, Seeds};
use crate::template::{Template, TemplateScope};
use crate::{Address, DocumentIdV1, DocumentKind, LiteralV1, PoolRefV1, PostConditionV1, SpecError, Table, Text};

/// An implementation document that `parse` validated, borrowed from its bytes.
pub type Implementation<'a> = DocumentView<'a, ImplementationDocV1>;

impl FixedPart for ImplementationDocV1 {
    const KIND: DocumentKind = DocumentKind::Implementation;

    fn pool(&self) -> PoolRefV1 {
        self.pool
    }
}

#[cfg(not(target_os = "solana"))]
impl crate::document::CheckedPart for ImplementationDocV1 {
    fn validate(document: &Implementation<'_>) -> Result<(), SpecError> {
        document.validate()
    }
}

impl NamedPart for ImplementationDocV1 {
    fn id(&self) -> &DocumentIdV1 {
        &self.id
    }

    fn name(&self) -> Text {
        self.name
    }
}

impl RecipePart for ImplementationDocV1 {
    fn literals(&self) -> Table<LiteralV1> {
        self.literals
    }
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
        RecipeKind::try_from(self.fixed().recipe_kind)
    }

    pub fn message(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().message)?, TemplateScope::VALUES))
    }

    /// Empty unless the recipe is remote. A signer reads it, so it is a signable literal.
    pub fn url(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().url)
    }

    #[inline]
    pub fn post_conditions(&self) -> Result<&'a [PostConditionV1], SpecError> {
        self.table(self.fixed().post_conditions)
    }

    #[inline]
    pub fn addresses(&self) -> Result<&'a [Address], SpecError> {
        self.table(self.fixed().addresses)
    }

    #[inline]
    pub fn literals(&self) -> Result<&'a [LiteralV1], SpecError> {
        self.table(self.fixed().literals)
    }

    pub fn applies(&self) -> Result<&'a [AppliesV1], SpecError> {
        self.table(self.fixed().applies)
    }

    pub fn accounts(&self) -> Result<&'a [AccountV1], SpecError> {
        self.table(self.fixed().accounts)
    }

    pub fn instructions(&self) -> Result<&'a [InstructionV1], SpecError> {
        self.table(self.fixed().instructions)
    }

    /// The index of the account that pays for the stated intent, if an account does.
    pub fn stated_payer(&self) -> Result<Option<u8>, SpecError> {
        let position = self.accounts()?.iter().position(AccountV1::stated_payer);

        position.map(|position| u8::try_from(position).map_err(|_| SpecError::OutOfBounds)).transpose()
    }

    pub fn output_bindings(&self) -> Result<&'a [OutputBindingV1], SpecError> {
        self.table(self.fixed().output_bindings)
    }

    /// One account index for each account of the instruction, in order.
    pub fn instruction_accounts(&self, instruction: &InstructionV1) -> Result<&'a [u8], SpecError> {
        self.resolve(instruction.accounts)
    }

    /// The segments of the instruction data, in order.
    pub fn instruction_segments(&self, instruction: &InstructionV1) -> Result<&'a [SegmentV1], SpecError> {
        self.resolve(instruction.segments)
    }

    /// The seeds of a PDA, from the range in its `AddressSource::Pda`.
    pub fn seeds(&self, seeds: Range<Seeds>) -> Result<&'a [SegmentV1], SpecError> {
        self.resolve(seeds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Fixture;
    use crate::{AddressSource, Encoding, PostConditionV1, Segment, ValueRef, ValueSource};

    #[test]
    fn reads_a_static_system_transfer() {
        let bytes = Fixture::system_transfer().build();
        let implementation = Implementation::parse(&bytes).unwrap();

        assert_eq!(implementation.recipe(), Ok(RecipeKind::Static));
        assert_eq!(implementation.name().unwrap(), b"system.token.transfer");
        assert_eq!(implementation.message().unwrap().as_bytes(), b"transfer {i3} lamports from {i0} to {i1}");

        let from = implementation.accounts().unwrap().first().unwrap();
        assert!(from.writable() && from.signer());
        assert_eq!(from.address(), Ok(AddressSource::Value(ValueRef { source: ValueSource::Input, index: 0 })));

        let instruction = implementation.instructions().unwrap().first().unwrap();
        let segments = implementation.instruction_segments(instruction).unwrap();
        let Ok(Segment::Literal(discriminator)) = segments.first().unwrap().decode() else {
            panic!("the first segment is the discriminator literal");
        };

        assert_eq!(u8::from(instruction.program), 2);
        assert_eq!(implementation.instruction_accounts(instruction).unwrap(), &[0, 1]);
        assert_eq!(implementation.text(discriminator).unwrap(), &[2, 0, 0, 0]);
        assert_eq!(
            segments[1].decode(),
            Ok(Segment::Reference {
                value: ValueRef { source: ValueSource::Input, index: 3 },
                encoding: Encoding::U64Le
            })
        );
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
        fixture.post_conditions.push(PostConditionV1 { check: 0xff, ..Default::default() });
        let bytes = fixture.build();

        assert!(Implementation::parse_published(&bytes).is_ok());
        assert!(Implementation::parse(&bytes).is_err());
    }

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Implementation>(), 3 * core::mem::size_of::<usize>());
    }
}
