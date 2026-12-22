//! What an input that reads a landed output of an earlier step needs from the two recipes. The
//! earlier step must enforce a minimum for the output. The later step must limit what the input
//! spends.

use intents_spec::wire::{Inputs, LandedOutputs};
use intents_spec::{Address, Holding, Index, LandedSource, Place, PostConditionV1, SpecError, ValueRef, ValueType};

use crate::value::Context;
use crate::{Condition, EngineError, NoAccounts, Recipe};

/// A landed output that a balance increase gives, with the greatest minimum that a postcondition
/// enforces for that increase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnforcedIncrease<'a> {
    pub name: &'a [u8],
    pub value_type: ValueType,
    pub holding: Holding<Address>,
    pub minimum: u128,
}

impl<'a> Recipe<'a> {
    /// Landed output `index`, or `None` when no postcondition enforces a minimum for it. The minimum
    /// comes from an inflow to the owner of the mint that the binding names. So a wrong binding
    /// promises nothing that no check enforces.
    pub fn enforced_increase(
        &self,
        outputs: &[u8],
        index: Index<LandedOutputs>,
    ) -> Result<Option<EnforcedIncrease<'a>>, EngineError> {
        let output = self.interface().landed_outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let name = self.interface().text(output.name)?;
        let value_type = output.value_type()?;
        let binding = self.implementation().landed()?.iter().find(|binding| binding.output == index);
        let Some(binding) = binding else { return Ok(None) };

        let (owner, mint) = match binding.source()? {
            LandedSource::Increase { owner, mint, .. } => (owner, mint),
            LandedSource::Decrease { .. } => return Ok(None),
        };
        let holding = landed_holding(&self.condition_context(outputs), owner, mint)?;

        let minimum = self.onchain_conditions(outputs)?.try_fold(None, |greatest: Option<u128>, condition| {
            let inflow = condition?.inflow();
            let minimum = inflow.filter(|inflow| inflow.holding() == holding);

            Ok::<_, EngineError>(greatest.max(minimum.map(|inflow| inflow.amount)))
        })?;

        Ok(minimum.map(|minimum| EnforcedIncrease { name, value_type, holding, minimum }))
    }

    /// The outflows and the delegations whose maximum is `input` of the interface.
    pub fn conditions_limited_by<'r>(
        &'r self,
        input: Index<Inputs>,
        outputs: &'r [u8],
    ) -> Result<impl Iterator<Item = Result<Condition, EngineError>> + 'r, EngineError> {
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

/// The holding that a landed output measures. Each value is an input, an output, or an address of
/// the implementation.
pub(crate) fn landed_holding(
    context: &Context<'_, NoAccounts>,
    owner: ValueRef,
    mint: ValueRef,
) -> Result<Holding<Address>, EngineError> {
    let address = |value| match Place::Balance.allows(value) {
        true => context.condition_address(value),
        false => Err(EngineError::BadCondition),
    };

    Ok(Holding { owner: address(owner)?, mint: address(mint)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{address, Compiled, FROM, TO, USDC};

    #[test]
    fn an_increase_takes_the_greatest_minimum_of_its_holding() {
        let compiled = Compiled::chain();
        let recipe = compiled.recipe().unwrap();
        let increase = recipe.enforced_increase(&[], Index::new(0)).unwrap().unwrap();

        assert_eq!(increase.holding, Holding { owner: address(FROM), mint: address(USDC) });
        assert_eq!(increase.minimum, 7);
    }

    #[test]
    fn an_output_that_no_postcondition_enforces_has_no_minimum() {
        let compiled = Compiled::chain();
        let recipe = compiled.recipe().unwrap();

        for index in 1..4 {
            assert_eq!(recipe.enforced_increase(&[], Index::new(index)), Ok(None), "output {index}");
        }
        assert_eq!(recipe.enforced_increase(&[], Index::new(4)), Err(SpecError::BadIndex.into()));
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
        assert!(amount.iter().all(|limit| limit.owner == address(FROM) && limit.amount == 9));
        assert_eq!(low, []);
        assert!(matches!(high[..], [limit] if limit.owner == address(TO) && limit.amount == 7));
    }
}
