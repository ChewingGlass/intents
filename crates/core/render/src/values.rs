//! Reads the values that templates and postconditions name: the intent's inputs, the recipe's
//! outputs, the payers, the accounts, and the static addresses. Inputs and outputs are borsh.

use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::{Chain, Recipe};
use intents_spec::values::mint::{mint_decimals, MintAccount, NATIVE_MINT};
use intents_spec::wire::{ImplementationInputs, Inputs, Outputs};
use intents_spec::OutputV1;
use intents_spec::{Address, AmountUnit, BaseType, Index, PayerRole, SpecError, ValueRef, ValueType};

use crate::RenderError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value<'v> {
    Absent,
    /// An input that the signed transaction does not bind, which prints as [`UNBOUND`].
    Unbound,
    Unsigned(u128),
    Signed(i128),
    Bool(bool),
    Address(Address),
    Text(&'v str),
    Bytes(&'v [u8]),
    List(Vec<Value<'v>>),
}

/// A value with what rendering needs: its type, and the decimals of an `amount` display.
pub struct Typed<'v> {
    pub value: Value<'v>,
    pub base: BaseType,
    pub decimals: Option<u8>,
}

pub struct Values<'r, 'a, C> {
    pub recipe: &'r Recipe<'a>,
    pub chain: &'r C,
    /// The interface's outputs, in order, in borsh.
    pub outputs: &'r [u8],
    /// The nested text of each intent output's witness ([`crate::MessagePart::nested_text`]), in
    /// the order of the outputs. The caller checked each witness against its output first.
    pub intents: &'r [String],
    /// The nested text of the stated intent input, which [`crate::stated_intent_message`] renders.
    pub stated_intent: Option<&'r str>,
    /// The labels that the message prints in place of their addresses (`names.rs`).
    pub names: &'r [crate::Name],
    /// The inputs that the signed transaction does not bind, such as a flow's inputs that a later
    /// step sets. Each prints as [`UNBOUND`], because no byte that the signer checks holds it.
    pub unbound: u64,
}

/// What a message prints for an input that the signed transaction does not bind.
pub const UNBOUND: &str = "(set by a later step)";

impl<'r, 'a, C> Values<'r, 'a, C> {
    /// The values of `recipe` on `chain`, with no outputs, intent witnesses, stated intent, or names.
    pub fn new(recipe: &'r Recipe<'a>, chain: &'r C) -> Self {
        Self { recipe, chain, outputs: &[], intents: &[], stated_intent: None, names: &[], unbound: 0 }
    }
}

impl<'r, C: Chain> Values<'r, '_, C> {
    /// An input of the implementation. It has no amount display.
    pub fn implementation_input(&self, index: Index<ImplementationInputs>) -> Result<Typed<'r>, RenderError> {
        let value = ValueRef::ImplementationInput(index);
        let value_type = self.recipe.schema().field(value)?.declaration.value_type()?;

        Ok(Typed { value: self.input_value(value)?, base: value_type.base, decimals: None })
    }

    pub fn input(&self, index: Index<Inputs>) -> Result<Typed<'r>, RenderError> {
        let inputs = self.recipe.interface().inputs()?;
        let input = inputs.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let value_type = input.value_type()?;

        if self.unbound.checked_shr(u32::from(u8::from(index))).is_some_and(|bits| bits & 1 == 1) {
            return Ok(Typed { value: Value::Unbound, base: BaseType::String, decimals: None });
        }

        if value_type.base == BaseType::StatedIntent {
            let message = self.stated_intent.ok_or(RenderError::NoWitness)?;

            return Ok(Typed { value: Value::Text(message), base: BaseType::StatedIntent, decimals: None });
        }

        let value = Reader(self.recipe.intent().input(index.into())?).read(value_type, input.optional())?;
        let decimals = self.unit_decimals(input.amount_mint()?)?;

        Ok(Typed { value, base: value_type.base, decimals })
    }

    /// An intent output reads as its witness's message.
    pub fn output(&self, index: Index<Outputs>) -> Result<Typed<'r>, RenderError> {
        let mut reader = Reader(self.outputs);
        let mut intents = self.intents.iter();
        let outputs = self.recipe.interface().outputs()?;
        let earlier = outputs.get(..usize::from(index)).ok_or(SpecError::BadIndex)?;
        let output = outputs.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        for output in earlier {
            let value_type = output.value_type()?;
            reader.read(value_type, output.optional())?;

            if value_type.base == BaseType::Intent {
                intents.next().ok_or(RenderError::NoWitness)?;
            }
        }

        let value_type = output.value_type()?;
        let value = match (reader.read(value_type, output.optional())?, value_type.base) {
            (_, BaseType::Intent) => Value::Text(intents.next().ok_or(RenderError::NoWitness)?),
            (value, _) => value,
        };
        let decimals = self.unit_decimals(output.amount_mint()?)?;

        Ok(Typed { value, base: value_type.base, decimals })
    }

    pub fn address(&self, value: ValueRef) -> Result<Address, RenderError> {
        let typed = match value {
            ValueRef::Input(_) | ValueRef::ImplementationInput(_) => self.input_value(value)?,
            ValueRef::Output(output) => self.output(output)?.value,
            ValueRef::Payer(PayerRole::Fee) => Value::Address(*self.recipe.payers().fee),
            ValueRef::Payer(PayerRole::Rent) => Value::Address(*self.recipe.payers().rent),
            ValueRef::Account(account) => Value::Address(*self.recipe.address(account).ok_or(RenderError::Unresolved)?),
            ValueRef::Address(address) => Value::Address(*self.recipe.interface().entry(address)?),
            ValueRef::ImplementationAddress(address) => Value::Address(*self.recipe.implementation().entry(address)?),
            ValueRef::IntentInterface(_) => {
                Value::Address(self.recipe.stated_intent()?.ok_or(RenderError::NoWitness)?.versions.interface)
            }
            ValueRef::IntentImplementation(_) => {
                Value::Address(self.recipe.stated_intent()?.ok_or(RenderError::NoWitness)?.versions.implementation)
            }
            ValueRef::None(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::StatedBuild(_) => Value::Absent,
        };

        match typed {
            Value::Address(address) => Ok(address),
            Value::Absent
            | Value::Unbound
            | Value::Unsigned(_)
            | Value::Signed(_)
            | Value::Bool(_)
            | Value::Text(_)
            | Value::Bytes(_)
            | Value::List(_) => Err(RenderError::Spec(SpecError::BadCode)),
        }
    }

    /// A postcondition's amount: an unsigned integer, or a literal of the document that states it.
    #[cfg(not(target_os = "solana"))]
    pub fn bound(&self, value: ValueRef) -> Result<u128, RenderError> {
        match value {
            ValueRef::Literal(literal) => Ok(self.recipe.interface().literal_amount(literal)?),
            ValueRef::ImplementationLiteral(literal) => Ok(self.recipe.implementation().literal_amount(literal)?),
            ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::StatedBuild(_) => self.integer(value),
        }
    }

    pub fn integer(&self, value: ValueRef) -> Result<u128, RenderError> {
        let typed = match value {
            ValueRef::Input(_) | ValueRef::ImplementationInput(_) => self.input_value(value)?,
            ValueRef::Output(output) => self.output(output)?.value,
            ValueRef::None(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::StatedBuild(_) => Value::Absent,
        };

        match typed {
            Value::Unsigned(integer) => Ok(integer),
            Value::Absent
            | Value::Unbound
            | Value::Signed(_)
            | Value::Bool(_)
            | Value::Address(_)
            | Value::Text(_)
            | Value::Bytes(_)
            | Value::List(_) => Err(RenderError::Spec(SpecError::BadCode)),
        }
    }

    /// The mints of the inputs and outputs with an `amount` display, which rendering reads the
    /// decimals of.
    pub fn amount_mints(&self) -> Result<Vec<Address>, RenderError> {
        let interface = self.recipe.interface();
        let input_mints = interface.inputs()?.iter().filter_map(|input| input.amount_mint().ok());
        let output_mints = interface.outputs()?.iter().map(OutputV1::amount_mint).collect::<Result<Vec<_>, _>>()?;

        input_mints
            .chain(output_mints)
            .filter_map(|display| match interface.amount_unit(display) {
                Ok(AmountUnit::Mint(mint)) => Some(Ok(mint)),
                Ok(AmountUnit::None | AmountUnit::Decimals(_)) => None,
                Err(error) => Some(Err(error)),
            })
            .map(|mint| self.address(mint?))
            .filter(|address| address.as_ref().map_or(true, |address| *address != NATIVE_MINT))
            .collect()
    }

    /// The mint of output `output` when it has an `amount` display.
    #[cfg(not(target_os = "solana"))]
    pub fn output_amount_mint(&self, output: u8) -> Result<Option<Address>, RenderError> {
        let interface = self.recipe.interface();

        match interface.amount_unit(interface.output_amount_mint(intents_spec::Index::new(output))?)? {
            AmountUnit::Mint(mint) => self.address(mint).map(Some),
            AmountUnit::None | AmountUnit::Decimals(_) => Ok(None),
        }
    }

    /// The mints of the amounts that an input names. A mint that an output names is not known
    /// before the recipe runs.
    #[cfg(not(target_os = "solana"))]
    pub fn input_mints(&self) -> Result<Vec<Address>, RenderError> {
        let inputs = self.recipe.interface().inputs()?;
        let interface = self.recipe.interface();
        let mints = inputs
            .iter()
            .filter_map(|input| match interface.amount_unit(input.amount_mint().ok()?) {
                Ok(AmountUnit::Mint(mint)) => Some(mint),
                Ok(AmountUnit::None | AmountUnit::Decimals(_)) | Err(_) => None,
            })
            .filter(|mint| mint.input().is_some());

        mints.map(|mint| self.address(mint)).collect()
    }

    /// The organization that publishes the implementation.
    pub fn publishers(&self) -> [Address; 1] {
        [self.recipe.implementation().id().publisher]
    }

    /// The accounts that the message reads: the amount mints and the document publishers.
    pub fn message_accounts(&self) -> Result<Vec<Address>, RenderError> {
        Ok(self.amount_mints()?.into_iter().chain(self.publishers()).collect())
    }

    pub fn decimals(&self, mint: &Address) -> Result<u8, RenderError> {
        let account = match *mint == NATIVE_MINT {
            true => None,
            false => Some(self.chain.account(mint).ok_or(RenderError::Unresolved)?),
        };
        let account = account.as_ref().map(|account| MintAccount { owner: account.owner, data: account.data });

        mint_decimals(mint, account).ok_or(RenderError::NotAMint(*mint))
    }

    /// The decimals that an `amount` display places, or `None` without a display.
    fn unit_decimals(&self, display: ValueRef) -> Result<Option<u8>, RenderError> {
        match self.recipe.interface().amount_unit(display)? {
            AmountUnit::None => Ok(None),
            AmountUnit::Mint(mint) => Ok(Some(self.decimals(&self.address(mint)?)?)),
            AmountUnit::Decimals(value) => {
                Ok(Some(u8::try_from(self.integer(value)?).map_err(|_| RenderError::Spec(SpecError::BadCode))?))
            }
        }
    }

    /// Reads an input without its amount display, so that a mint reads without its own decimals.
    fn input_value(&self, value: ValueRef) -> Result<Value<'r>, RenderError> {
        let schema = self.recipe.schema();
        let input = schema.field(value)?.declaration;

        Reader(schema.value(self.recipe.intent(), value)?).read(input.value_type()?, input.optional())
    }
}

/// The value of each intent output, in order: the SHA-256 that its witness must match. The outputs
/// are borsh, so the reader walks every output to find them.
pub fn intent_outputs(recipe: &Recipe<'_>, outputs: &[u8]) -> Result<Vec<[u8; 32]>, RenderError> {
    let mut reader = Reader(outputs);

    recipe.interface().outputs()?.iter().try_fold(Vec::new(), |mut found, output| {
        let value_type = output.value_type()?;

        if let (BaseType::Intent, Value::Bytes(bytes)) = (value_type.base, reader.read(value_type, output.optional())?)
        {
            found.push(<[u8; 32]>::try_from(bytes).map_err(|_| SpecError::Truncated)?);
        }

        Ok(found)
    })
}

/// Reads borsh values from the front of some bytes. `Recipe::bind` checked every input, so a read
/// fails only on outputs that a builder wrote wrong.
pub struct Reader<'v>(pub &'v [u8]);

impl<'v> Reader<'v> {
    pub fn read(&mut self, value_type: ValueType, optional: bool) -> Result<Value<'v>, RenderError> {
        if optional && self.take(1)? == [0] {
            return Ok(Value::Absent);
        }

        if !value_type.array {
            return self.base(value_type.base);
        }

        let count = self.length()?;
        let items = (0..count).map(|_| self.base(value_type.base)).collect::<Result<Vec<_>, _>>()?;

        Ok(Value::List(items))
    }

    fn base(&mut self, base: BaseType) -> Result<Value<'v>, RenderError> {
        let value = match base {
            BaseType::Bool => Value::Bool(self.take(1)? == [1]),
            BaseType::Address | BaseType::Mint => Value::Address(Address(self.array()?)),
            BaseType::Intent => Value::Bytes(self.take(32)?),
            BaseType::String => {
                let len = self.length()?;
                Value::Text(core::str::from_utf8(self.take(len)?).map_err(|_| SpecError::BadCode)?)
            }
            BaseType::Bytes | BaseType::StatedIntent => {
                let len = self.length()?;
                Value::Bytes(self.take(len)?)
            }
            BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
                Value::Unsigned(u128::from_le_bytes(widen(self.integer(base)?, 0)?))
            }
            BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
                let bytes = self.integer(base)?;
                let fill = if bytes.last().is_some_and(|top| top & 0x80 != 0) { 0xff } else { 0 };

                Value::Signed(i128::from_le_bytes(widen(bytes, fill)?))
            }
        };

        Ok(value)
    }

    fn integer(&mut self, base: BaseType) -> Result<&'v [u8], RenderError> {
        self.take(base.integer_len().ok_or(SpecError::BadCode)?)
    }

    fn array(&mut self) -> Result<[u8; 32], RenderError> {
        self.take(32)?.try_into().map_err(|_| RenderError::Spec(SpecError::Truncated))
    }

    fn length(&mut self) -> Result<usize, RenderError> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| SpecError::Truncated)?;

        usize::try_from(u32::from_le_bytes(bytes)).map_err(|_| RenderError::Spec(SpecError::OutOfBounds))
    }

    fn take(&mut self, len: usize) -> Result<&'v [u8], RenderError> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(SpecError::Truncated)?;
        self.0 = rest;

        Ok(taken)
    }
}

fn widen(bytes: &[u8], fill: u8) -> Result<[u8; 16], RenderError> {
    let mut wide = [fill; 16];
    wide.get_mut(..bytes.len()).ok_or(SpecError::OutOfBounds)?.copy_from_slice(bytes);

    Ok(wide)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn reads_borsh_values() {
        let string = ValueType { base: BaseType::String, array: false };
        let signed = ValueType { base: BaseType::I16, array: false };
        let list = ValueType { base: BaseType::U8, array: true };

        assert_eq!(Reader(&[0]).read(string, true), Ok(Value::Absent));
        assert_eq!(Reader(&[1, 2, 0, 0, 0, b'h', b'i']).read(string, true), Ok(Value::Text("hi")));
        assert_eq!(Reader(&[0xfe, 0xff]).read(signed, false), Ok(Value::Signed(-2)));
        assert_eq!(
            Reader(&[2, 0, 0, 0, 7, 8]).read(list, false),
            Ok(Value::List(vec![Value::Unsigned(7), Value::Unsigned(8)]))
        );
        assert!(Reader(&[1]).read(signed, false).is_err());
    }
}
