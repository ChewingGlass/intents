//! Reads the value that a `ValueRef` names, as an address or as bytes in an encoding.

use intents_spec::wire::{OutputV1, SegmentV1};
use intents_spec::{Address, BaseType, Encoding, PayerRole, Segment, ValueRef, ValueType};

use crate::borsh::{output_len, LENGTH_PREFIX};
use crate::documents::Documents;
use crate::resolve::Addresses;
use crate::{AccountData, Chain, EngineError};

const WIDEST_INTEGER: usize = 16;
const BAD_INDEX: EngineError = EngineError::Spec(intents_spec::SpecError::BadIndex);

/// The bytes of one data segment or seed. Most borrow from the documents or the chain. Only an
/// integer that an encoding widens is held in place.
#[derive(Clone, Copy, Debug)]
pub struct Bytes<'r>(Repr<'r>);

#[derive(Clone, Copy, Debug)]
enum Repr<'r> {
    Borrowed(&'r [u8]),
    Widened { bytes: [u8; WIDEST_INTEGER], len: usize },
}

impl AsRef<[u8]> for Bytes<'_> {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<'r> Bytes<'r> {
    pub(crate) const EMPTY: Bytes<'static> = Bytes(Repr::Borrowed(&[]));

    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            Repr::Borrowed(bytes) => bytes,
            Repr::Widened { bytes, len } => bytes.get(..*len).unwrap_or_default(),
        }
    }

    pub(crate) fn from_address(address: &'r Address) -> Self {
        Self::borrowed(&address.0)
    }

    pub(crate) fn borrowed(bytes: &'r [u8]) -> Self {
        Self(Repr::Borrowed(bytes))
    }
}

/// What a read needs: the documents, the addresses resolved so far, the chain, and for a builder
/// call the stated intent's build.
pub(crate) struct Context<'r, C> {
    pub(crate) documents: Documents<'r>,
    pub(crate) addresses: &'r Addresses,
    pub(crate) chain: &'r C,
    pub(crate) stated_build: &'r [u8],
    pub(crate) outputs: Outputs<'r>,
    /// The document whose address table an `Address` value indexes. A postcondition reads the
    /// table of the document that states it, so an implementation cannot change what an
    /// interface postcondition names.
    pub(crate) table: Table,
}

/// The document whose address table a value with source `Address` indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Table {
    Interface,
    Implementation,
}

/// Where a value with source `Output` comes from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Outputs<'r> {
    /// The account that the implementation binds to the output.
    Bound,
    /// The interface's outputs in borsh, as a builder returned them.
    Returned(&'r [u8]),
}

/// The outputs that a builder returned in borsh, split by the interface's outputs. A bad output
/// ends the walk.
pub(crate) struct ReturnedOutputs<'r> {
    outputs: core::slice::Iter<'r, OutputV1>,
    rest: &'r [u8],
}

impl<'r> Iterator for ReturnedOutputs<'r> {
    type Item = Result<TypedBytes<'r>, EngineError>;

    fn next(&mut self) -> Option<Self::Item> {
        let output = self.outputs.next()?;
        let split = output_len(output, self.rest).and_then(|len| self.rest.split_at_checked(len));
        let typed = output.value_type().map_err(EngineError::from).and_then(|value_type| {
            let (bytes, after) = split.ok_or(EngineError::BadCondition)?;
            self.rest = after;

            Ok(TypedBytes { value_type, bytes })
        });

        if typed.is_err() {
            self.outputs = [].iter();
        }

        Some(typed)
    }
}

/// A value with its declared type.
pub(crate) struct TypedBytes<'b> {
    pub(crate) value_type: ValueType,
    pub(crate) bytes: &'b [u8],
}

impl<C> Clone for Context<'_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Context<'_, C> {}

impl<'r, C: Chain> Context<'r, C> {
    /// A context that reads the implementation's table and the bound outputs.
    pub(crate) fn new(documents: Documents<'r>, addresses: &'r Addresses, chain: &'r C) -> Self {
        Self { documents, addresses, chain, stated_build: &[], outputs: Outputs::Bound, table: Table::Implementation }
    }

    pub(crate) fn address(&self, value: ValueRef) -> Result<&'r Address, EngineError> {
        match value {
            ValueRef::Input(input) => self.input_address(value, input.into()),
            ValueRef::ImplementationInput(input) => self.input_address(value, input.into()),
            ValueRef::Payer(PayerRole::Fee) => Ok(self.documents.payers.fee),
            ValueRef::Payer(PayerRole::Rent) => Ok(self.documents.payers.rent),
            ValueRef::Account(account) => {
                let account = u8::from(account);

                self.addresses.get(account).ok_or(EngineError::Unresolved { account })
            }
            ValueRef::Address(address) => match self.table {
                Table::Interface => self.documents.interface.addresses()?.get(usize::from(address)).ok_or(BAD_INDEX),
                Table::Implementation => self.static_address(address.into()),
            },
            ValueRef::Output(output) => match self.outputs {
                Outputs::Bound => self.output_address(output.into()),
                Outputs::Returned(_) => bytemuck::try_from_bytes(self.returned_output(output.into())?.bytes)
                    .map_err(|_| EngineError::BadCondition),
            },
            ValueRef::IntentInterface(input) => self.stated_intent(input.into()).map(|stated| &stated.interface),
            ValueRef::IntentImplementation(input) => {
                self.stated_intent(input.into()).map(|stated| &stated.implementation)
            }
            ValueRef::None(_) | ValueRef::Literal(_) | ValueRef::Bumps(_) | ValueRef::StatedBuild(_) => {
                Err(EngineError::BadEncoding)
            }
        }
    }

    /// The address that input `value` holds. `input` is its index, which an error reports.
    fn input_address(&self, value: ValueRef, input: u8) -> Result<&'r Address, EngineError> {
        let Repr::Borrowed(bytes) = self.input(value, Encoding::Address)?.0 else {
            return Err(EngineError::BadEncoding);
        };

        bytemuck::try_from_bytes(bytes).map_err(|_| EngineError::BadInput { input })
    }

    /// The versions of the stated intent at input `input`.
    fn stated_intent(&self, input: u8) -> Result<&'r crate::stated::StatedVersions, EngineError> {
        let stated = self.addresses.stated_intent.as_ref().filter(|stated| stated.input == input);

        stated.ok_or(EngineError::BadInput { input })
    }

    pub(crate) fn static_address(&self, index: u8) -> Result<&'r Address, EngineError> {
        let addresses = self.documents.implementation.addresses()?;

        addresses.get(usize::from(index)).ok_or(BAD_INDEX)
    }

    /// Output `index` of the outputs that a builder returned, after the outputs before it.
    pub(crate) fn returned_output(&self, index: u8) -> Result<TypedBytes<'r>, EngineError> {
        self.returned_outputs()?.nth(usize::from(index)).ok_or(EngineError::BadCondition)?
    }

    /// Each output that a builder returned, in interface order. One walk reads them all.
    pub(crate) fn returned_outputs(&self) -> Result<ReturnedOutputs<'r>, EngineError> {
        let Outputs::Returned(rest) = self.outputs else {
            return Err(EngineError::BadCondition);
        };

        Ok(ReturnedOutputs { outputs: self.documents.interface.outputs()?.iter(), rest })
    }

    /// A static recipe binds each output to the address of an account.
    pub(crate) fn output_address(&self, output: u8) -> Result<&'r Address, EngineError> {
        let binding = self.documents.implementation.output_bindings()?.iter().find(|binding| binding.output == output);
        let account = binding.ok_or(EngineError::UnboundOutput { output })?.account.into();

        self.addresses.get(account).ok_or(EngineError::Unresolved { account })
    }

    pub(crate) fn segment(&self, segment: &SegmentV1) -> Result<Bytes<'r>, EngineError> {
        match segment.decode()? {
            Segment::Literal(range) => Ok(Bytes::borrowed(self.documents.implementation.text(range)?)),
            Segment::Reference { value, encoding } => self.encoded(value, encoding),
            Segment::AccountBytes { account, owner, offset, length } => {
                let data = self.account_data(account, owner)?;
                let start = usize::from(offset);
                let end = start.checked_add(usize::from(length)).ok_or(EngineError::ShortData { account })?;

                data.get(start..end).map(Bytes::borrowed).ok_or(EngineError::ShortData { account })
            }
        }
    }

    /// The data of an account that the implementation reads, once the owner is the program it names.
    pub(crate) fn account_data(&self, account: u8, owner: u8) -> Result<&'r [u8], EngineError> {
        let found = self.held_account(account)?;

        if found.owner != self.static_address(owner)? {
            return Err(EngineError::WrongOwner { account });
        }

        Ok(found.data)
    }

    /// Account `account` as the chain holds it, which is the default account when it does not exist.
    pub(crate) fn held_account(&self, account: u8) -> Result<AccountData<'r>, EngineError> {
        let address = self.addresses.get(account).ok_or(EngineError::Unresolved { account })?;

        self.chain.account(address).ok_or(EngineError::MissingData { account })
    }

    fn encoded(&self, value: ValueRef, encoding: Encoding) -> Result<Bytes<'r>, EngineError> {
        match value {
            ValueRef::Input(_) | ValueRef::ImplementationInput(_) => self.input(value, encoding),
            ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::Output(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_) => {
                if !matches!(encoding, Encoding::Address | Encoding::Borsh) {
                    return Err(EngineError::BadEncoding);
                }

                self.address(value).map(|address| Bytes::borrowed(&address.0))
            }
            ValueRef::Bumps(_) if encoding == Encoding::Borsh => Ok(Bytes::borrowed(self.addresses.builder_bumps())),
            ValueRef::StatedBuild(_) if encoding == Encoding::Borsh => Ok(Bytes::borrowed(self.stated_build)),
            ValueRef::None(_) | ValueRef::Literal(_) | ValueRef::Bumps(_) | ValueRef::StatedBuild(_) => {
                Err(EngineError::BadEncoding)
            }
        }
    }

    /// The intent holds each input in borsh, so `borsh` is the bytes as they are. Every other
    /// encoding reads a value that is not an array. An optional input that the intent states reads
    /// as its value, and an absent one has no form, so an implementation that reads it in another
    /// encoding states an `applies` hint that it is present.
    fn input(&self, value: ValueRef, encoding: Encoding) -> Result<Bytes<'r>, EngineError> {
        let held = self.documents.input(value)?;
        let value_type = held.declaration.value_type()?;

        if encoding == Encoding::Borsh {
            return Ok(Bytes::borrowed(held.bytes));
        }

        let bytes = held.present().ok_or(EngineError::BadEncoding)?;

        if value_type.array {
            return Err(EngineError::BadEncoding);
        }

        match (value_type.base, encoding) {
            (BaseType::Bool, Encoding::Bool) | (BaseType::Address | BaseType::Mint, Encoding::Address) => {
                Ok(Bytes::borrowed(bytes))
            }
            (BaseType::String, Encoding::Utf8) => {
                bytes.get(LENGTH_PREFIX..).map(Bytes::borrowed).ok_or(EngineError::BadInput { input: held.position })
            }
            (base, encoding) => widen(base, encoding, bytes),
        }
    }
}

/// Writes an integer at the width of its encoding. A signed value extends its sign.
fn widen<'r>(base: BaseType, encoding: Encoding, value: &[u8]) -> Result<Bytes<'r>, EngineError> {
    let encoded_type = encoding.integer_type().ok_or(EngineError::BadEncoding)?;
    let from = base.integer_len().ok_or(EngineError::BadEncoding)?;
    let to = encoded_type.integer_len().ok_or(EngineError::BadEncoding)?;
    let signed = encoded_type.is_signed();

    if signed != base.is_signed() || to < from || value.len() != from {
        return Err(EngineError::BadEncoding);
    }

    let negative = signed && value.last().is_some_and(|top| top & 0x80 != 0);
    let mut bytes = [if negative { 0xff } else { 0 }; WIDEST_INTEGER];
    bytes.get_mut(..from).ok_or(EngineError::BadEncoding)?.copy_from_slice(value);

    Ok(Bytes(Repr::Widened { bytes, len: to }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widens_an_integer_and_extends_its_sign() {
        let widened = widen(BaseType::U32, Encoding::U64Le, &[1, 0, 0, 0]).unwrap();
        assert_eq!(widened.as_slice(), [1, 0, 0, 0, 0, 0, 0, 0]);

        let negative = widen(BaseType::I8, Encoding::I32Le, &[0xfe]).unwrap();
        assert_eq!(negative.as_slice(), [0xfe, 0xff, 0xff, 0xff]);

        assert_eq!(widen(BaseType::U64, Encoding::U32Le, &[0; 8]).err(), Some(EngineError::BadEncoding));
        assert_eq!(widen(BaseType::U8, Encoding::I16Le, &[0]).err(), Some(EngineError::BadEncoding));
    }

    #[test]
    fn a_widened_value_stays_small() {
        assert!(core::mem::size_of::<Bytes>() <= 32);
    }
}
