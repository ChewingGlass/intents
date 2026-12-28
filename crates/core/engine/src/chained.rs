//! What an input that reads a measured output of an earlier step needs from the two recipes. The
//! output is a balance increase or an account field of the earlier step. A later step must limit
//! what an input that reads an increase spends.

use intents_spec::wire::{Accounts, ImplementationAddresses, Inputs, MeasuredOutputs};
use intents_spec::{Address, Holding, Index, Measurement, Place, PostConditionV1, SpecError, ValueRef, ValueType};

use crate::value::Context;
use crate::{AccountField, Condition, EngineError, NoAccounts, Recipe};

/// A measured output that a later step can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasuredSource<'a> {
    pub name: &'a [u8],
    pub value_type: ValueType,
    pub by: MeasuredBy,
}

/// What a measured output that a later step reads measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasuredBy {
    /// How much the step added to the holding.
    Increase(Holding<Address>),
    /// A field of an account of the step, after the step.
    Field(MeasuredField),
}

/// A field of the account at `address`, implementation account `account`, which `owner` must own.
/// `len` is the width of the measured output's unsigned type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasuredField {
    pub account: Index<Accounts>,
    pub address: Address,
    pub owner: Address,
    pub offset: usize,
    pub len: usize,
}

impl MeasuredField {
    /// The little-endian value of the field in `data`, the data of an account that `owner` owns.
    #[inline]
    pub fn value(&self, data: &[u8], owner: &Address) -> Result<u128, EngineError> {
        let field = AccountField { account: self.account, owner: &self.owner, offset: self.offset, len: self.len };
        let bytes = field.read(data, owner)?;
        let mut value = [0; 16];
        value.get_mut(..bytes.len()).ok_or(EngineError::BadCondition)?.copy_from_slice(bytes);

        Ok(u128::from_le_bytes(value))
    }
}

impl<'a> Recipe<'a> {
    /// Measured output `index`, or `None` when the implementation measures it as no increase and no
    /// field. A field's account must be resolved.
    pub fn measured_source(
        &self,
        outputs: &[u8],
        index: Index<MeasuredOutputs>,
    ) -> Result<Option<MeasuredSource<'a>>, EngineError> {
        let output = self.interface().measured_outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let name = self.interface().text(output.name)?;
        let value_type = output.value_type()?;
        let measurement = self
            .implementation()
            .implementation_measured_outputs()?
            .iter()
            .find(|measurement| measurement.output == index);
        let Some(measurement) = measurement else { return Ok(None) };

        let by = match measurement.source()? {
            Measurement::Increase { owner, mint, .. } => {
                MeasuredBy::Increase(measured_holding(&self.condition_context(outputs), owner, mint)?)
            }
            Measurement::Decrease { .. } => return Ok(None),
            Measurement::Field { account, owner, offset, .. } => {
                MeasuredBy::Field(self.measured_field(account, owner, offset.get(), value_type)?)
            }
        };

        Ok(Some(MeasuredSource { name, value_type, by }))
    }

    /// A field is an unsigned integer that is no array.
    fn measured_field(
        &self,
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: u16,
        value_type: ValueType,
    ) -> Result<MeasuredField, EngineError> {
        let unsigned = value_type.base.is_unsigned() && !value_type.array;
        let len = value_type.base.integer_len().filter(|_| unsigned).ok_or(EngineError::BadCondition)?;
        let address = *self.address(account).ok_or(EngineError::Unresolved { account })?;
        let owners = self.implementation().implementation_addresses()?;
        let owner = *owners.get(usize::from(owner)).ok_or(SpecError::BadIndex)?;

        Ok(MeasuredField { account, address, owner, offset: usize::from(offset), len })
    }

    /// The outflows and the delegations whose maximum is `input` of the interface.
    pub fn conditions_limited_by<'r>(
        &'r self,
        input: Index<Inputs>,
        outputs: &'r [u8],
    ) -> Result<impl Iterator<Item = Result<Condition<'r>, EngineError>> + 'r, EngineError> {
        let interface = self.interface().post_conditions()?.iter();
        let implementation = self.implementation().implementation_post_conditions()?.iter();
        let context = self.condition_context(outputs);
        let limited = move |stated: &PostConditionV1| {
            let limit = stated.decode()?.limit();

            Ok::<_, EngineError>(limit.is_some_and(|limit| limit.amount == ValueRef::Input(input)))
        };

        Ok(interface.chain(implementation).filter_map(move |stated| match limited(stated) {
            Ok(true) => Some(context.condition(stated)),
            Ok(false) => None,
            Err(error) => Some(Err(error)),
        }))
    }
}

/// The holding that a measured output measures. Each value is an input, an output, or an address of
/// the implementation.
pub(crate) fn measured_holding(
    context: &Context<'_, NoAccounts>,
    owner: ValueRef,
    mint: ValueRef,
) -> Result<Holding<Address>, EngineError> {
    let address = |value| match Place::Balance.allows(value) {
        true => context.condition_address(value).copied(),
        false => Err(EngineError::BadCondition),
    };

    Ok(Holding { owner: address(owner)?, mint: address(mint)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{address, Compiled, FROM, TO, USDC};

    #[test]
    fn an_increase_names_the_holding_of_its_measurement() {
        let compiled = Compiled::chain();
        let recipe = compiled.recipe().unwrap();

        for (index, name, owner) in [(0, "received", FROM), (2, "otherReceived", TO)] {
            let source = recipe.measured_source(&[], Index::new(index)).unwrap().unwrap();

            assert_eq!(source.name, name.as_bytes());
            assert_eq!(source.by, MeasuredBy::Increase(Holding { owner: address(owner), mint: address(USDC) }));
        }
    }

    #[test]
    fn a_decrease_and_an_unbound_output_are_no_source() {
        let compiled = Compiled::chain();
        let recipe = compiled.recipe().unwrap();

        for index in [1, 3] {
            assert_eq!(recipe.measured_source(&[], Index::new(index)), Ok(None), "output {index}");
        }
        assert_eq!(recipe.measured_source(&[], Index::new(4)), Err(SpecError::BadIndex.into()));
    }

    #[test]
    fn a_field_names_its_resolved_account() {
        let compiled = Compiled::chain_with_field();
        let mut recipe = compiled.recipe().unwrap();
        let account = Index::new(0);
        assert_eq!(recipe.measured_source(&[], Index::new(3)), Err(EngineError::Unresolved { account }));

        recipe.resolve(&NoAccounts).unwrap();
        let source = recipe.measured_source(&[], Index::new(3)).unwrap().unwrap();
        let field = MeasuredField { account, address: address(FROM), owner: Address([0; 32]), offset: 0, len: 8 };

        assert_eq!(source.by, MeasuredBy::Field(field));
    }

    #[test]
    fn a_field_reads_its_width_and_its_owner() {
        let field = MeasuredField {
            account: Index::new(0),
            address: Address([1; 32]),
            owner: Address([2; 32]),
            offset: 1,
            len: 2,
        };
        let data = [9, 0x34, 0x12, 7];

        assert_eq!(field.value(&data, &Address([2; 32])), Ok(0x1234));
        assert_eq!(field.value(&data, &Address([3; 32])), Err(EngineError::WrongOwner { account: Index::new(0) }));
        assert_eq!(field.value(&data[..2], &Address([2; 32])), Err(EngineError::ShortData { account: Index::new(0) }));
    }

    #[test]
    fn an_input_limits_its_outflows_and_its_delegations() {
        let compiled = Compiled::chain();
        let recipe = compiled.recipe().unwrap();
        let limits = |input| {
            let conditions = recipe.conditions_limited_by(Index::new(input), &[]).unwrap();

            conditions.map(|condition| condition.unwrap().limit().unwrap()).collect::<Vec<_>>()
        };
        let [amount, low, high] = [3, 4, 5].map(limits);

        assert_eq!(amount.len(), 2);
        assert!(amount.iter().all(|limit| *limit.owner == address(FROM) && limit.amount == 9));
        assert_eq!(low, []);
        assert!(matches!(high[..], [limit] if *limit.owner == address(TO) && limit.amount == 7));
    }
}
