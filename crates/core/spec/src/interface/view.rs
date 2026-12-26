use super::entries::InputOrOutput;
use super::InterfaceDoc;
use crate::template::Template;
use crate::wire::document::{DocumentView, NamedPart, RecipePart};
use crate::wire::DocumentIdV1;
#[cfg(not(target_os = "solana"))]
use crate::wire::Inputs;
use crate::wire::{Index, Outputs};
use crate::{Address, BaseType, SpecError, Text, ValueRef, ValueType};

/// What places the decimal point of an `amount` display: the decimals of a `mint` value, or a `u8`
/// value that holds them. A mint that the intent creates has no decimals to read yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountUnit {
    None,
    Mint(ValueRef),
    Decimals(ValueRef),
}

/// What an interface declares for one of its inputs or outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared {
    pub value_type: ValueType,
    /// The unit of an amount display, or `ValueRef::None` for a plain one.
    pub amount_mint: ValueRef,
    pub optional: bool,
}

/// An interface document that `parse` validated, borrowed from its bytes.
pub type Interface<'a> = DocumentView<'a, InterfaceDoc>;

#[cfg(not(target_os = "solana"))]
impl crate::wire::document::CheckedPart for InterfaceDoc {
    fn validate(document: &Interface<'_>) -> Result<(), SpecError> {
        document.validate()
    }
}

impl NamedPart for InterfaceDoc {
    fn id(&self) -> &DocumentIdV1 {
        &self.id
    }

    fn name(&self) -> Text {
        self.name
    }
}

impl RecipePart for InterfaceDoc {
    type Literals = crate::wire::Literals;
}

impl<'a> Interface<'a> {
    /// The organization that owns the labels list that suggests input values, or zero.
    pub fn suggestions_owner(&self) -> &'a Address {
        &self.fixed().suggestions_owner
    }

    /// The name of the labels list.
    pub fn suggestions_name(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed().suggestions_name)
    }

    /// The kind of the suggestions for input `input`, such as `mint`.
    #[cfg(not(target_os = "solana"))]
    pub fn input_kind(&self, input: Index<Inputs>) -> Result<Option<&'a str>, SpecError> {
        self.kind_of(InputOrOutput::Input(input))
    }

    /// The label kind of output `output`, such as `multisig`.
    #[cfg(not(target_os = "solana"))]
    pub fn output_kind(&self, output: Index<Outputs>) -> Result<Option<&'a str>, SpecError> {
        self.kind_of(InputOrOutput::Output(output))
    }

    #[cfg(not(target_os = "solana"))]
    fn kind_of(&self, of: InputOrOutput) -> Result<Option<&'a str>, SpecError> {
        let Some(entry) = self.input_kinds()?.iter().find(|entry| entry.of.get() == Ok(of)) else { return Ok(None) };

        core::str::from_utf8(self.text(entry.kind)?).map(Some).map_err(|_| SpecError::BadCode)
    }

    #[inline]
    pub fn declared(&self, of: InputOrOutput) -> Result<Declared, SpecError> {
        match of {
            InputOrOutput::Input(input) => {
                let input = self.entry(input)?;

                Ok(Declared {
                    value_type: input.value_type()?,
                    amount_mint: input.amount_mint()?,
                    optional: input.optional(),
                })
            }
            InputOrOutput::Output(output) => {
                let output = self.entry(output)?;

                Ok(Declared {
                    value_type: output.value_type()?,
                    amount_mint: output.amount_mint()?,
                    optional: output.optional(),
                })
            }
        }
    }

    /// The mint of output `index`'s `amount` display, or `ValueRef::None` when it has none.
    pub fn output_amount_mint(&self, index: Index<Outputs>) -> Result<ValueRef, SpecError> {
        self.entry(index)?.amount_mint()
    }

    /// The unit of an `amount` display, by the type of the input or output that it names. A display
    /// can name a mint by its address, such as SOL's.
    #[inline]
    pub fn amount_unit(&self, display: ValueRef) -> Result<AmountUnit, SpecError> {
        if display.is_none() {
            return Ok(AmountUnit::None);
        }

        if let ValueRef::Address(address) = display {
            self.entry(address)?;

            return Ok(AmountUnit::Mint(display));
        }

        let named = display.input_or_output().ok_or(SpecError::BadIndex)?;
        let named_type = self.declared(named)?.value_type;

        match (named_type.base, named_type.array) {
            (BaseType::Mint, false) => Ok(AmountUnit::Mint(display)),
            (BaseType::U8, false) => Ok(AmountUnit::Decimals(display)),
            _ => Err(SpecError::BadIndex),
        }
    }

    /// The template for people, such as `Send {i3} {i2} to {i1}`.
    pub fn display(&self) -> Result<Template<'a>, SpecError> {
        Ok(Template::unchecked(self.text(self.fixed().display)?))
    }

    /// Whether the interface reads chain state and builds no instructions.
    pub fn is_read(&self) -> bool {
        self.fixed().flags.contains(super::entries::InterfaceFlags::READ)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::InterfaceFixture;
    use crate::{BaseType, Index, ValueRef};

    #[test]
    fn reads_the_token_transfer_interface() {
        let bytes = InterfaceFixture::token_transfer().build();
        let interface = Interface::parse(&bytes).unwrap();

        assert_eq!(interface.name().unwrap(), b"token.transfer");
        assert_eq!(interface.inputs().unwrap().len(), 5);

        let amount = interface.inputs().unwrap().get(3).unwrap();
        assert_eq!(interface.text(amount.name).unwrap(), b"amount");
        assert_eq!(amount.value_type().unwrap().base, BaseType::U64);
        assert_eq!(amount.amount_mint(), Ok(ValueRef::Input(Index::new(2))));
        assert!(interface.inputs().unwrap().get(4).unwrap().optional());
    }

    /// `parse` runs the interface's own checks, which `parse_published` skips.
    #[test]
    fn parse_refuses_an_interface_that_fails_its_checks() {
        let mut fixture = InterfaceFixture::token_transfer();
        fixture.post_conditions.push(crate::PostConditionV1 { condition: crate::wire::Checked::from_bytes([0xff; 9]) });
        let bytes = fixture.build();

        assert!(Interface::parse_published(&bytes).is_ok());
        assert!(Interface::parse(&bytes).is_err());
    }

    #[test]
    fn a_read_refuses_a_held_table_outside_the_document() {
        let mut bytes = InterfaceFixture::token_transfer().build();
        let end = u16::try_from(bytes.len()).unwrap();
        let fixed: &mut InterfaceDoc = bytemuck::from_bytes_mut(&mut bytes[..core::mem::size_of::<InterfaceDoc>()]);
        fixed.inputs = crate::Table::new(end, 1);

        assert_eq!(Interface::parse_published(&bytes).err(), Some(crate::SpecError::OutOfBounds));
    }
}
