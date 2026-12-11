use super::wire::{AccountV1, AppliesV1, ImplementationDocV1, InstructionV1, OutputBindingV1, RecipeKind, SegmentV1};
use crate::document::{DocumentView, FixedPart};
use crate::name::{DocumentName, NameHasher};
use crate::template::{Template, TemplateScope};
use crate::{
    Address, DocumentIdV1, DocumentKind, LiteralV1, PoolRefV1, PostConditionV1, RangeV1, SpecError, TableRefV1,
};

/// An implementation document that `parse` validated, borrowed from its bytes. Each accessor finds
/// its table from the fixed part, and returns entries in place.
#[derive(Clone, Copy)]
pub struct Implementation<'a> {
    document: DocumentView<'a, ImplementationDocV1>,
}

impl FixedPart for ImplementationDocV1 {
    const KIND: DocumentKind = DocumentKind::Implementation;

    fn pool(&self) -> PoolRefV1 {
        self.pool
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> crate::document::Texts<'a> for Implementation<'a> {
    fn text(&self, range: PoolRefV1) -> Result<&'a [u8], SpecError> {
        self.document.text(range)
    }
}

impl<'a> Implementation<'a> {
    #[cfg(not(target_os = "solana"))]
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let implementation = Self::parse_published(bytes)?;
        implementation.validate()?;

        Ok(implementation)
    }

    /// Reads the header and the fixed part, and skips the checks of [`Self::parse`]. Only for a
    /// document that the registry published: `publish` writes a version account once, after
    /// `parse` passes, and the account never changes. An accessor still fails on an index out
    /// of bounds.
    pub fn parse_published(bytes: &'a [u8]) -> Result<Self, SpecError> {
        Ok(Self { document: DocumentView::parse(bytes)? })
    }

    pub(crate) fn fixed(&self) -> &'a ImplementationDocV1 {
        self.document.fixed()
    }

    pub fn id(&self) -> &'a DocumentIdV1 {
        &self.fixed().id
    }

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

    /// Bytes of the pool, such as a name, a template, or a literal.
    pub fn text(&self, range: PoolRefV1) -> Result<&'a [u8], SpecError> {
        self.document.text(range)
    }

    /// The name's bytes. Text that names the document uses [`Self::bound_name`].
    pub fn name(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().name)
    }

    /// The name, checked against the id's name hash.
    pub fn bound_name<H: NameHasher>(&self) -> Result<DocumentName<'a>, SpecError> {
        DocumentName::bind::<H>(self.name()?, self.id())
    }

    pub fn message(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().message)?, TemplateScope::VALUES))
    }

    /// Empty unless the recipe is remote. A signer reads it, so it is a signable literal.
    pub fn url(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().url)
    }

    pub fn applies(&self) -> Result<&'a [AppliesV1], SpecError> {
        self.table(self.fixed().applies)
    }

    pub fn post_conditions(&self) -> Result<&'a [PostConditionV1], SpecError> {
        self.table(self.fixed().post_conditions)
    }

    pub fn addresses(&self) -> Result<&'a [Address], SpecError> {
        self.table(self.fixed().addresses)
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

    pub fn literals(&self) -> Result<&'a [LiteralV1], SpecError> {
        self.table(self.fixed().literals)
    }

    /// Literal `index` as an amount, such as a postcondition's bound.
    pub fn literal_amount(&self, index: u8) -> Result<u128, SpecError> {
        let literal = self.literals()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        crate::literal::literal_amount(literal, self.text(literal.bytes)?)
    }

    /// One account index for each account of the instruction, in order.
    pub fn instruction_accounts(&self, instruction: &InstructionV1) -> Result<&'a [u8], SpecError> {
        self.range(self.fixed().instruction_accounts, instruction.accounts)
    }

    /// The segments of the instruction data, in order.
    pub fn instruction_segments(&self, instruction: &InstructionV1) -> Result<&'a [SegmentV1], SpecError> {
        self.range(self.fixed().segments, instruction.segments)
    }

    /// The seeds of a PDA, from the range in its `AddressSource::Pda`.
    pub fn seeds(&self, seeds: RangeV1) -> Result<&'a [SegmentV1], SpecError> {
        self.range(self.fixed().seeds, seeds)
    }

    pub(super) fn table<T: bytemuck::Pod>(&self, table: TableRefV1) -> Result<&'a [T], SpecError> {
        self.document.table(table)
    }

    fn range<T: bytemuck::Pod>(&self, table: TableRefV1, range: RangeV1) -> Result<&'a [T], SpecError> {
        let entries: &'a [T] = self.table(table)?;

        entries.get(range.within(entries.len())?).ok_or(SpecError::OutOfBounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Fixture;
    use crate::{AddressSource, Encoding, Segment, ValueRef, ValueSource};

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

        assert_eq!(instruction.program, 2);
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

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Implementation>(), 3 * core::mem::size_of::<usize>());
    }
}
