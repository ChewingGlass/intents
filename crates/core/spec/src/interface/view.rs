use super::wire::{InputV1, OutputV1};
use super::InterfaceDocV1;
use crate::document::{DocumentView, NamedPart, RecipePart};
use crate::template::{Template, TemplateScope};
use crate::{Address, BaseType, DocumentIdV1, LiteralV1, SpecError, Table, Text, ValueRef, ValueSource};

/// What places the decimal point of an `amount` display: the decimals of a `mint` value, or a `u8`
/// value that holds them. A mint that the intent creates has no decimals to read yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountUnit {
    None,
    Mint(ValueRef),
    Decimals(ValueRef),
}

/// An interface document that `parse` validated, borrowed from its bytes.
pub type Interface<'a> = DocumentView<'a, InterfaceDocV1>;

#[cfg(not(target_os = "solana"))]
impl crate::document::CheckedPart for InterfaceDocV1 {
    fn validate(document: &Interface<'_>) -> Result<(), SpecError> {
        document.validate()
    }
}

impl NamedPart for InterfaceDocV1 {
    fn id(&self) -> &DocumentIdV1 {
        &self.body.id
    }

    fn name(&self) -> Text {
        self.body.name
    }
}

impl RecipePart for InterfaceDocV1 {
    fn literals(&self) -> Table<LiteralV1> {
        self.body.literals
    }
}

impl<'a> Interface<'a> {
    /// The organization that owns the labels list that suggests input values, or zero.
    pub fn suggestions_owner(&self) -> &'a Address {
        &self.fixed().body.suggestions_owner
    }

    /// The name of the labels list.
    pub fn suggestions_name(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().body.suggestions_name)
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

    /// The mint of output `index`'s `amount` display, or source `None` when it has none.
    pub fn output_amount_mint(&self, index: u8) -> Result<ValueRef, SpecError> {
        self.outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?.amount_mint()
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

    /// The template for people, such as `Send {i3} {i2} to {i1}`.
    pub fn display(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().body.display)?, TemplateScope::VALUES))
    }

    /// Whether the interface reads chain state and builds no instructions.
    pub fn is_read(&self) -> bool {
        self.fixed().body.flags.contains(super::wire::InterfaceFlags::READ)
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

    /// `parse` runs the interface's own checks, which `parse_published` skips.
    #[test]
    fn parse_refuses_an_interface_that_fails_its_checks() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.post_conditions.push(crate::PostConditionV1 { check: 0xff, ..Default::default() });
        let bytes = fixture.build();

        assert!(Interface::parse_published(&bytes).is_ok());
        assert!(Interface::parse(&bytes).is_err());
    }

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Interface>(), 3 * core::mem::size_of::<usize>());
    }
}
