//! Reads the values that templates and postconditions name: the intent's inputs, the recipe's
//! outputs, the payers, the accounts, and the static addresses. Inputs and outputs are borsh.

use alloc::vec::Vec;

use intents_engine::{BorshReader, Chain, Recipe, Scalar};
use intents_spec::values::mint::{mint_decimals, MintAccount, NATIVE_MINT};
use intents_spec::wire::{ImplementationInputs, Inputs, Outputs};
use intents_spec::ValueType;
use intents_spec::{Address, AddressRef, AmountRef, AmountUnit, BaseType, Index, PayerRole, SpecError, ValueRef};
use intents_spec::{InputV1, OutputV1};

use crate::RenderError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value<'v> {
    Absent,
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

/// The outputs that a message prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputValues<'r> {
    /// The interface's outputs, in order, in borsh.
    Stated(&'r [u8]),
    /// The outputs of a nested intent that no stored `execute` runs, such as the action that a
    /// schedule states. A template prints each one as [`UNMEASURED_OUTPUT`], and nothing else reads them.
    Unmeasured,
}

pub const UNMEASURED_OUTPUT: &[u8] = b"(measured when it runs)";

impl OutputValues<'_> {
    /// Each hash that the intent outputs hold ([`intent_outputs`]). An unmeasured output names no
    /// stored call, so an interface with an intent output fails.
    pub fn intent_hashes(&self, recipe: &Recipe<'_>) -> Result<Vec<[u8; 32]>, RenderError> {
        let Self::Stated(outputs) = self else {
            let outputs = recipe.interface().outputs()?;
            let names_a_call = outputs
                .iter()
                .map(OutputV1::value_type)
                .any(|kind| kind.is_ok_and(|kind| kind.base == BaseType::Intent));

            return if names_a_call { Err(RenderError::Unresolved) } else { Ok(Vec::new()) };
        };

        intent_outputs(recipe, outputs)
    }
}

pub struct Values<'r, 'a, C> {
    pub recipe: &'r Recipe<'a>,
    pub chain: &'r C,
    pub outputs: OutputValues<'r>,
    /// The nested texts of the step's nested calls ([`crate::nested_intent_text`]), joined in order,
    /// which the stated intent input and the intent outputs print. The caller checked each call
    /// against its output. A nested block ends a template, so one placeholder prints them all.
    pub nested: Option<&'r str>,
    /// The labels that the message prints for their addresses (`names.rs`).
    pub names: crate::Names<'r>,
    /// The inputs that read a measured output of an earlier step. The caller checked each one.
    pub chained: &'r [crate::ChainedText<'r>],
}

impl<'r, 'a, C> Values<'r, 'a, C> {
    /// The values of `recipe` on `chain`, with no outputs, nested call, or names.
    pub fn new(recipe: &'r Recipe<'a>, chain: &'r C) -> Self {
        Self {
            recipe,
            chain,
            outputs: OutputValues::Stated(&[]),
            nested: None,
            names: crate::Names::default(),
            chained: &[],
        }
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

        if value_type.base == BaseType::StatedIntent {
            let message = self.nested.ok_or(RenderError::NoNestedIntent)?;

            return Ok(Typed { value: Value::Text(message), base: BaseType::StatedIntent, decimals: None });
        }

        let value = Reader::new(self.recipe.intent().input(index.into())?).read(value_type, input.optional())?;
        let decimals = self.unit_decimals(input.amount_mint()?)?;

        Ok(Typed { value, base: value_type.base, decimals })
    }

    /// An intent output reads as the text of the nested calls.
    pub fn output(&self, index: Index<Outputs>) -> Result<Typed<'r>, RenderError> {
        let OutputValues::Stated(outputs) = self.outputs else { return Err(RenderError::Unresolved) };
        let mut reader = Reader::new(outputs);
        let outputs = self.recipe.interface().outputs()?;
        let earlier = outputs.get(..usize::from(index)).ok_or(SpecError::BadIndex)?;
        let output = outputs.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        for output in earlier {
            reader.read(output.value_type()?, output.optional())?;
        }

        let value_type = output.value_type()?;
        let value = match (reader.read(value_type, output.optional())?, value_type.base) {
            (_, BaseType::Intent) => Value::Text(self.nested.ok_or(RenderError::NoNestedIntent)?),
            (value, _) => value,
        };
        let decimals = self.unit_decimals(output.amount_mint()?)?;

        Ok(Typed { value, base: value_type.base, decimals })
    }

    pub fn address(&self, value: ValueRef) -> Result<Address, RenderError> {
        let typed = match value.address_ref().ok_or(SpecError::BadCode)? {
            AddressRef::Input(input) => self.input_value(input.into())?,
            AddressRef::Output(output) => self.output(output)?.value,
            AddressRef::Payer(PayerRole::Fee) => Value::Address(*self.recipe.payers().fee),
            AddressRef::Payer(PayerRole::Rent) => Value::Address(*self.recipe.payers().rent),
            AddressRef::Account(account) => {
                Value::Address(*self.recipe.address(account).ok_or(RenderError::Unresolved)?)
            }
            AddressRef::Address(address) => Value::Address(*self.recipe.interface().entry(address)?),
            AddressRef::ImplementationAddress(address) => Value::Address(*self.recipe.implementation().entry(address)?),
        };

        match typed {
            Value::Address(address) => Ok(address),
            Value::Absent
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
        match value.amount_ref().ok_or(SpecError::BadCode)? {
            AmountRef::Literal(literal) => Ok(self.recipe.interface().literal_amount(literal)?),
            AmountRef::ImplementationLiteral(literal) => Ok(self.recipe.implementation().literal_amount(literal)?),
            AmountRef::Input(_) | AmountRef::Output(_) => self.integer(value),
        }
    }

    /// An unsigned integer input or output.
    pub fn integer(&self, value: ValueRef) -> Result<u128, RenderError> {
        let typed = match value.amount_ref().ok_or(SpecError::BadCode)? {
            AmountRef::Input(input) => self.input_value(input.into())?,
            AmountRef::Output(output) => self.output(output)?.value,
            AmountRef::Literal(_) | AmountRef::ImplementationLiteral(_) => Value::Absent,
        };

        match typed {
            Value::Unsigned(integer) => Ok(integer),
            Value::Absent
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
        let input_mints = interface.inputs()?.iter().map(InputV1::amount_mint);
        let output_mints = interface.outputs()?.iter().map(OutputV1::amount_mint);

        input_mints
            .chain(output_mints)
            .filter_map(|display| match display.and_then(|display| interface.amount_unit(display)) {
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
        let interface = self.recipe.interface();
        let units = interface.inputs()?.iter().map(|input| interface.amount_unit(input.amount_mint()?));

        units
            .filter_map(|unit| match unit {
                Ok(AmountUnit::Mint(mint)) => mint.input().is_some().then(|| self.address(mint)),
                Ok(AmountUnit::None | AmountUnit::Decimals(_)) => None,
                Err(error) => Some(Err(error.into())),
            })
            .collect()
    }

    /// The accounts that the message reads: the amount mints. The id line comes from the
    /// implementation document, so no organization account is read.
    pub fn message_accounts(&self) -> Result<Vec<Address>, RenderError> {
        self.amount_mints()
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

        Reader::new(schema.value(self.recipe.intent(), value)?).read(input.value_type()?, input.optional())
    }
}

/// Each hash that the intent outputs hold, in order: the SHA-256 of the call that a stored transaction
/// holds (`intents_engine::StoredCall`). The outputs are borsh, so the reader walks every output
/// to find them.
pub fn intent_outputs(recipe: &Recipe<'_>, outputs: &[u8]) -> Result<Vec<[u8; 32]>, RenderError> {
    let mut reader = Reader::new(outputs);

    recipe.interface().outputs()?.iter().try_fold(Vec::new(), |mut found, output| {
        let value_type = output.value_type()?;
        let value = reader.read(value_type, output.optional())?;

        if value_type.base != BaseType::Intent {
            return Ok(found);
        }

        let hashes = if let Value::List(hashes) = &value { hashes } else { core::slice::from_ref(&value) };

        for hash in hashes {
            if let Value::Bytes(bytes) = hash {
                found.push(<[u8; 32]>::try_from(*bytes).map_err(|_| SpecError::Truncated)?);
            }
        }

        Ok(found)
    })
}

/// Reads borsh values with the engine's reader, so the renderer accepts only the bytes that the
/// engine accepts.
pub struct Reader<'v>(BorshReader<'v>);

impl<'v> Reader<'v> {
    pub fn new(bytes: &'v [u8]) -> Self {
        Self(BorshReader::new(bytes))
    }

    #[inline]
    pub fn read(&mut self, value_type: ValueType, optional: bool) -> Result<Value<'v>, RenderError> {
        if optional && !self.0.tag().ok_or(SpecError::BadCode)? {
            return Ok(Value::Absent);
        }

        if !value_type.array {
            return self.base(value_type.base);
        }

        let count = self.0.length().ok_or(SpecError::Truncated)?;
        let items = (0..count).map(|_| self.base(value_type.base)).collect::<Result<Vec<_>, _>>()?;

        Ok(Value::List(items))
    }

    fn base(&mut self, base: BaseType) -> Result<Value<'v>, RenderError> {
        let value = match self.0.scalar(base).ok_or(SpecError::BadCode)? {
            Scalar::Bool(value) => Value::Bool(value),
            Scalar::Address(address) => Value::Address(*address),
            Scalar::Text(text) => Value::Text(text),
            Scalar::Bytes(bytes) => Value::Bytes(bytes),
            Scalar::Unsigned(value) => Value::Unsigned(value),
            Scalar::Signed(value) => Value::Signed(value),
        };

        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use alloc::{format, vec};
    use proptest::prelude::*;

    use super::*;

    fn borsh_bytes() -> impl Strategy<Value = Vec<u8>> {
        let parts = (prop::option::of(0u8..3), prop::option::of(0u32..6), prop::collection::vec(any::<u8>(), 0..40));

        parts.prop_map(|(tag, len, rest)| {
            let len = len.map(|len| len.to_le_bytes().to_vec()).unwrap_or_default();

            tag.into_iter().chain(len).chain(rest).collect()
        })
    }

    proptest! {
        /// The engine measures a value where the renderer reads one, and both end at the same byte.
        #[test]
        fn the_renderer_reads_exactly_the_values_that_the_engine_measures(
            code in 1u8..=17,
            array in any::<bool>(),
            optional in any::<bool>(),
            bytes in borsh_bytes(),
        ) {
            let value_type = ValueType { base: BaseType::try_from(code).unwrap(), array };
            let output = OutputV1::new(Default::default(), value_type, optional, intents_spec::Display::PLAIN);
            let mut reader = Reader::new(&bytes);
            let read = reader.read(value_type, optional).ok().and_then(|_| bytes.len().checked_sub(reader.0.rest().len()));

            prop_assert_eq!(read, intents_engine::output_len(&output, &bytes));
        }
    }

    #[test]
    fn reads_borsh_values() {
        let string = ValueType { base: BaseType::String, array: false };
        let signed = ValueType { base: BaseType::I16, array: false };
        let list = ValueType { base: BaseType::U8, array: true };

        assert_eq!(Reader::new(&[0]).read(string, true), Ok(Value::Absent));
        assert_eq!(Reader::new(&[1, 2, 0, 0, 0, b'h', b'i']).read(string, true), Ok(Value::Text("hi")));
        assert_eq!(Reader::new(&[0xfe, 0xff]).read(signed, false), Ok(Value::Signed(-2)));
        assert_eq!(
            Reader::new(&[2, 0, 0, 0, 7, 8]).read(list, false),
            Ok(Value::List(vec![Value::Unsigned(7), Value::Unsigned(8)]))
        );
        assert!(Reader::new(&[1]).read(signed, false).is_err());
    }
}
