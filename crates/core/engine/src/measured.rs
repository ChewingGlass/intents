//! What a client measures after the transaction of an intent lands (`DESIGN.md`, 4.1): each measured
//! output, from the change of a token balance. An output with no value is absent, never zero.
//! Transaction metadata holds no account data, so a field is absent after landing.

use intents_spec::wire::MeasuredOutputs;
use intents_spec::{Address, Index, Measurement, SpecError, ValueRef};

use crate::chained::measured_holding;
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

/// A measured output's value, or why it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasuredValue {
    Value(u128),
    Absent(Absence),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absence {
    /// The implementation has no measurement of the output.
    Unbound,
    /// No token account of the owner and the mint is in the transaction.
    NoBalance,
    /// The balance moved the other way.
    Opposite,
    /// Other intents share the transaction, so its balance change is not the intent's.
    Shared,
    /// The output is an account field, and the landed transaction holds no account data.
    NoAccountData,
}

/// A holding's total over its token accounts, before and after the transaction.
struct HoldingTotals {
    before: u128,
    after: u128,
}

impl Recipe<'_> {
    /// MeasuredValue output `index` of the interface. `outputs` holds the plan's outputs in borsh, which a
    /// balance can name.
    pub fn measured_output(
        &self,
        outputs: &[u8],
        landing: &Landing<'_>,
        index: Index<MeasuredOutputs>,
    ) -> Result<MeasuredValue, EngineError> {
        let output = self.interface().measured_outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let measurement = self
            .implementation()
            .implementation_measured_outputs()?
            .iter()
            .find(|measurement| measurement.output == index);
        let Some(measurement) = measurement else { return Ok(MeasuredValue::Absent(Absence::Unbound)) };

        if landing.shared {
            return Ok(MeasuredValue::Absent(Absence::Shared));
        }

        let (owner, mint, grows) = match measurement.source()? {
            Measurement::Increase { owner, mint, .. } => (owner, mint, true),
            Measurement::Decrease { owner, mint, .. } => (owner, mint, false),
            Measurement::Field { .. } => return Ok(MeasuredValue::Absent(Absence::NoAccountData)),
        };
        let Some(HoldingTotals { before, after }) = self.holding_totals(outputs, landing, owner, mint)? else {
            return Ok(MeasuredValue::Absent(Absence::NoBalance));
        };

        let change = match grows {
            true => after.checked_sub(before),
            false => before.checked_sub(after),
        };

        let width = output.value_type()?.base.integer_len().ok_or(EngineError::BadCondition)?;

        match change {
            Some(change) if fits(change, width) => Ok(MeasuredValue::Value(change)),
            Some(_) => Err(EngineError::MeasuredOverflow),
            None => Ok(MeasuredValue::Absent(Absence::Opposite)),
        }
    }

    /// The mint that the `amount` display of measured output `index` names, or `None` without one.
    pub fn measured_output_mint(
        &self,
        outputs: &[u8],
        index: Index<MeasuredOutputs>,
    ) -> Result<Option<Address>, EngineError> {
        let output = self.interface().measured_outputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let mint = output.amount_mint()?;

        match mint.is_none() {
            true => Ok(None),
            false => self.condition_context(outputs).condition_address(mint).copied().map(Some),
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
        let holding = measured_holding(&self.condition_context(outputs), owner, mint)?;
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

    fn measured(compiled: &Compiled, output: u8, landing: &Landing<'_>) -> MeasuredValue {
        compiled.recipe().unwrap().measured_output(&[], landing, Index::new(output)).unwrap()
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

        assert_eq!(measured(&compiled, 0, &Landing { balances: &grew, shared: false }), MeasuredValue::Value(53));
        assert_eq!(measured(&compiled, 1, &Landing { balances: &shrank, shared: false }), MeasuredValue::Value(53));
    }

    #[test]
    fn an_output_without_a_value_is_absent() {
        let compiled = Compiled::chain();
        let absence =
            |output, balances: &[TokenBalance], shared| measured(&compiled, output, &Landing { balances, shared });

        assert_eq!(absence(0, &[balance(100, 40)], false), MeasuredValue::Absent(Absence::Opposite));
        assert_eq!(absence(1, &[balance(40, 100)], false), MeasuredValue::Absent(Absence::Opposite));
        assert_eq!(absence(0, &[], false), MeasuredValue::Absent(Absence::NoBalance));
        assert_eq!(absence(0, &[balance(40, 100)], true), MeasuredValue::Absent(Absence::Shared));
        assert_eq!(absence(3, &[balance(40, 100)], false), MeasuredValue::Absent(Absence::Unbound));
    }

    #[test]
    fn a_field_is_absent_after_landing() {
        let compiled = Compiled::chain_with_field();
        let landing = Landing { balances: &[balance(40, 100)], shared: false };

        assert_eq!(measured(&compiled, 3, &landing), MeasuredValue::Absent(Absence::NoAccountData));
        assert_eq!(measured(&compiled, 0, &landing), MeasuredValue::Value(60));
    }

    #[test]
    fn a_value_fits_the_width_of_its_type() {
        assert!(fits(u128::from(u64::MAX), 8));
        assert!(!fits(u128::from(u64::MAX) + 1, 8));
        assert!(fits(u128::MAX, 16));
    }
}
