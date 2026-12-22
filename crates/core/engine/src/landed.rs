//! What an intent reports after its transaction lands (`DESIGN.md`, 4.1): each landed output, from
//! the change of a token balance. An output with no value is absent, never zero.

use intents_spec::wire::LandedOutputs;
use intents_spec::{Address, Index, LandedSource, SpecError, ValueRef};

use crate::chained::landed_holding;
use crate::{EngineError, Recipe};

/// One token account's balance before and after the transaction. A created account starts at zero,
/// and a closed one ends at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenBalance {
    pub owner: Address,
    pub mint: Address,
    pub before: u64,
    pub after: u64,
}

/// What one intent's landed transaction shows.
#[derive(Clone, Copy, Debug)]
pub struct Landing<'l> {
    /// Every token balance of the transaction.
    pub balances: &'l [TokenBalance],
    /// The transaction holds other intents too, so a balance change is not this intent's alone.
    pub shared: bool,
}

/// A landed output's value, or why it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    Value(u128),
    Absent(Absence),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absence {
    /// The implementation binds nothing to the output.
    Unbound,
    /// No token account of the owner and the mint is in the transaction.
    NoBalance,
    /// The balance moved the other way.
    Opposite,
    /// Other intents share the transaction, so its balance change is not the intent's.
    Shared,
}

/// A holding's total over its token accounts, before and after the transaction.
struct HoldingTotals {
    before: u128,
    after: u128,
}

impl Recipe<'_> {
    /// Landed output `index` of the interface. `outputs` holds the plan's outputs in borsh, which a
    /// balance can name.
    pub fn landed_output(
        &self,
        outputs: &[u8],
        landing: &Landing<'_>,
        index: Index<LandedOutputs>,
    ) -> Result<Landed, EngineError> {
        let output = self.interface().landed_outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let binding = self.implementation().landed()?.iter().find(|binding| binding.output == index);
        let Some(binding) = binding else { return Ok(Landed::Absent(Absence::Unbound)) };

        if landing.shared {
            return Ok(Landed::Absent(Absence::Shared));
        }

        let source = binding.source()?;
        let (owner, mint) = match source {
            LandedSource::Increase { owner, mint, .. } | LandedSource::Decrease { owner, mint, .. } => (owner, mint),
        };
        let Some(HoldingTotals { before, after }) = self.holding_totals(outputs, landing, owner, mint)? else {
            return Ok(Landed::Absent(Absence::NoBalance));
        };

        let change = match source {
            LandedSource::Increase { .. } => after.checked_sub(before),
            LandedSource::Decrease { .. } => before.checked_sub(after),
        };

        let width = output.value_type()?.base.integer_len().ok_or(EngineError::BadCondition)?;

        match change {
            Some(change) if fits(change, width) => Ok(Landed::Value(change)),
            Some(_) => Err(EngineError::LandedOverflow),
            None => Ok(Landed::Absent(Absence::Opposite)),
        }
    }

    /// `None` when the transaction holds no token account of the owner and the mint.
    fn holding_totals(
        &self,
        outputs: &[u8],
        landing: &Landing<'_>,
        owner: ValueRef,
        mint: ValueRef,
    ) -> Result<Option<HoldingTotals>, EngineError> {
        let holding = landed_holding(&self.condition_context(outputs), owner, mint)?;
        let accounts =
            landing.balances.iter().filter(|balance| balance.owner == holding.owner && balance.mint == holding.mint);

        Ok(accounts.fold(None, |totals: Option<HoldingTotals>, account| {
            let earlier = totals.unwrap_or(HoldingTotals { before: 0, after: 0 });

            Some(HoldingTotals {
                before: earlier.before.saturating_add(u128::from(account.before)),
                after: earlier.after.saturating_add(u128::from(account.after)),
            })
        }))
    }
}

fn fits(value: u128, width: usize) -> bool {
    value.to_le_bytes().iter().skip(width).all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{address, Compiled, FROM, TO, USDC};

    fn balance(before: u64, after: u64) -> TokenBalance {
        TokenBalance { owner: address(FROM), mint: address(USDC), before, after }
    }

    fn landed(compiled: &Compiled, output: u8, landing: &Landing<'_>) -> Landed {
        compiled.recipe().unwrap().landed_output(&[], landing, Index::new(output)).unwrap()
    }

    #[test]
    fn a_balance_change_adds_up_the_owners_accounts_of_the_mint() {
        let compiled = Compiled::chain();
        let others = [
            TokenBalance { owner: address(TO), ..balance(0, 500) },
            TokenBalance { mint: address(TO), ..balance(0, 500) },
        ];
        let grew = [&others[..], &[balance(40, 100), balance(7, 0)]].concat();
        let shrank = [&others[..], &[balance(100, 40), balance(0, 7)]].concat();

        assert_eq!(landed(&compiled, 0, &Landing { balances: &grew, shared: false }), Landed::Value(53));
        assert_eq!(landed(&compiled, 1, &Landing { balances: &shrank, shared: false }), Landed::Value(53));
    }

    #[test]
    fn an_output_without_a_value_is_absent() {
        let compiled = Compiled::chain();
        let absence =
            |output, balances: &[TokenBalance], shared| landed(&compiled, output, &Landing { balances, shared });

        assert_eq!(absence(0, &[balance(100, 40)], false), Landed::Absent(Absence::Opposite));
        assert_eq!(absence(1, &[balance(40, 100)], false), Landed::Absent(Absence::Opposite));
        assert_eq!(absence(0, &[], false), Landed::Absent(Absence::NoBalance));
        assert_eq!(absence(0, &[balance(40, 100)], true), Landed::Absent(Absence::Shared));
        assert_eq!(absence(3, &[balance(40, 100)], false), Landed::Absent(Absence::Unbound));
    }

    #[test]
    fn a_value_fits_the_width_of_its_type() {
        assert!(fits(u128::from(u64::MAX), 8));
        assert!(!fits(u128::from(u64::MAX) + 1, 8));
        assert!(fits(u128::MAX, 16));
    }
}
