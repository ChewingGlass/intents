use super::wire::{InputKindV1, InputV1, InterfaceDocV1, InterfaceSuggestionsV1, LandedOutputV1, OutputV1};
use crate::document::{DocumentView, FixedPart};
use crate::name::{DocumentName, NameHasher};
use crate::template::{Template, TemplateScope};
use crate::{
    Address, BaseType, DocumentIdV1, DocumentKind, LiteralV1, PoolRefV1, PostConditionV1, SpecError, TableRefV1,
    ValueRef, ValueRefV1, ValueSource,
};

/// What places the decimal point of an `amount` display: the decimals of a `mint` value, or a `u8`
/// value that holds them. A mint that the intent creates has no decimals to read yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountUnit {
    None,
    Mint(ValueRef),
    Decimals(ValueRef),
}

/// An interface document that `parse` validated, borrowed from its bytes. Each accessor returns
/// entries in place.
#[derive(Clone, Copy)]
pub struct Interface<'a> {
    document: DocumentView<'a, InterfaceDocV1>,
}

impl FixedPart for InterfaceDocV1 {
    const KIND: DocumentKind = DocumentKind::Interface;

    fn pool(&self) -> PoolRefV1 {
        self.pool
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> crate::document::Texts<'a> for Interface<'a> {
    fn text(&self, range: PoolRefV1) -> Result<&'a [u8], SpecError> {
        self.document.text(range)
    }
}

impl<'a> Interface<'a> {
    #[cfg(not(target_os = "solana"))]
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let interface = Self::parse_published(bytes)?;
        interface.validate()?;

        Ok(interface)
    }

    /// Reads the header and the fixed part, and skips the checks of [`Self::parse`]. Only for a
    /// document that the registry published: `publish` writes a version account once, after
    /// `parse` passes, and the account never changes. An accessor still fails on an index out
    /// of bounds.
    pub fn parse_published(bytes: &'a [u8]) -> Result<Self, SpecError> {
        Ok(Self { document: DocumentView::parse(bytes)? })
    }

    /// The labels list that suggests values for the inputs. Its owner is zero when the interface
    /// names none.
    pub fn suggestions(&self) -> &'a InterfaceSuggestionsV1 {
        &self.fixed().suggestions
    }

    /// The kind of the suggestions for each input that names one.
    pub fn input_kinds(&self) -> Result<&'a [InputKindV1], SpecError> {
        self.table(self.fixed().suggestions.input_kinds)
    }

    /// The kind of the suggestions for input `input`, such as `mint`.
    #[cfg(not(target_os = "solana"))]
    pub fn input_kind(&self, input: u8) -> Result<Option<&'a str>, SpecError> {
        let Some(entry) = self.input_kinds()?.iter().find(|entry| entry.input == input) else { return Ok(None) };

        core::str::from_utf8(self.text(entry.kind)?).map(Some).map_err(|_| SpecError::BadCode)
    }

    /// The label kind of output `output`, such as `multisig`.
    #[cfg(not(target_os = "solana"))]
    pub fn output_kind(&self, output: u8) -> Result<Option<&'a str>, SpecError> {
        self.input_kind(output | super::wire::OUTPUT_KIND)
    }

    /// The values that the intent reports after it lands.
    pub fn landed_outputs(&self) -> Result<&'a [LandedOutputV1], SpecError> {
        self.table(self.fixed().landed_outputs)
    }

    /// The mint of output `index`'s `amount` display, or source `None` when it has none.
    pub fn output_amount_mint(&self, index: u8) -> Result<ValueRef, SpecError> {
        let mints: &[ValueRefV1] = self.table(self.fixed().output_amount_mints)?;

        ValueRef::try_from(*mints.get(usize::from(index)).ok_or(SpecError::BadIndex)?)
    }

    /// The unit of an `amount` display, by the type of the input or output that it names. A display
    /// can name a mint by its address, such as SOL's.
    pub fn amount_unit(&self, display: ValueRef) -> Result<AmountUnit, SpecError> {
        let named_type = match display.source {
            ValueSource::None => return Ok(AmountUnit::None),
            ValueSource::Address => {
                self.addresses()?.get(usize::from(display.index)).ok_or(SpecError::BadIndex)?;

                return Ok(AmountUnit::Mint(display));
            }
            ValueSource::Input => self.inputs()?.get(usize::from(display.index)).map(InputV1::value_type),
            ValueSource::Output => self.outputs()?.get(usize::from(display.index)).map(OutputV1::value_type),
            ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => None,
        }
        .ok_or(SpecError::BadIndex)??;

        match (named_type.base, named_type.array) {
            (BaseType::Mint, false) => Ok(AmountUnit::Mint(display)),
            (BaseType::U8, false) => Ok(AmountUnit::Decimals(display)),
            _ => Err(SpecError::BadIndex),
        }
    }

    pub(crate) fn fixed(&self) -> &'a InterfaceDocV1 {
        self.document.fixed()
    }

    pub fn id(&self) -> &'a DocumentIdV1 {
        &self.fixed().id
    }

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

    /// The template for people, such as `Send {i3} {i2} to {i1}`.
    pub fn display(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().display)?, TemplateScope::VALUES))
    }

    /// Whether the interface reads chain state and builds no instructions.
    pub fn is_read(&self) -> bool {
        self.fixed().flags & super::wire::INTERFACE_READ != 0
    }

    pub fn inputs(&self) -> Result<&'a [InputV1], SpecError> {
        self.table(self.fixed().inputs)
    }

    pub fn outputs(&self) -> Result<&'a [OutputV1], SpecError> {
        self.table(self.fixed().outputs)
    }

    pub fn post_conditions(&self) -> Result<&'a [PostConditionV1], SpecError> {
        self.table(self.fixed().post_conditions)
    }

    pub fn addresses(&self) -> Result<&'a [Address], SpecError> {
        self.table(self.fixed().addresses)
    }

    pub fn literals(&self) -> Result<&'a [LiteralV1], SpecError> {
        self.table(self.fixed().literals)
    }

    /// Literal `index` as an amount, such as a postcondition's bound.
    pub fn literal_amount(&self, index: u8) -> Result<u128, SpecError> {
        let literal = self.literals()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        crate::literal::literal_amount(literal, self.text(literal.bytes)?)
    }

    pub(super) fn table<T: bytemuck::Pod>(&self, table: TableRefV1) -> Result<&'a [T], SpecError> {
        self.document.table(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::InterfaceFixture;
    use crate::{BaseType, ValueRef, ValueSource};

    #[test]
    fn reads_the_token_transfer_interface() {
        let bytes = InterfaceFixture::token_transfer().build();
        let interface = Interface::parse(&bytes).unwrap();

        assert_eq!(interface.name().unwrap(), b"token.transfer");
        assert_eq!(interface.inputs().unwrap().len(), 5);

        let amount = interface.inputs().unwrap().get(3).unwrap();
        assert_eq!(interface.text(amount.name).unwrap(), b"amount");
        assert_eq!(amount.value_type().unwrap().base, BaseType::U64);
        assert_eq!(amount.amount_mint(), Ok(ValueRef { source: ValueSource::Input, index: 2 }));
        assert!(interface.inputs().unwrap().get(4).unwrap().optional());
    }

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Interface>(), 3 * core::mem::size_of::<usize>());
    }
}
