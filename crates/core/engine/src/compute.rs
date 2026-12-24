//! Evaluates a static read's computed outputs (`DESIGN.md`, 4.20). Each node runs once, in order,
//! and keeps its value or its error. A `Select` never fails on the branch that it does not take.
//! A field of an account that does not exist fails, so a read that allows a missing account
//! guards the field with a `Select` over an `Exists`.
//!
//! Offchain only: the table of values exceeds the SBF stack frame, and no program reads a quote.

use ethnum::U256;
use intents_spec::limits::COMPUTE_NODES;
use intents_spec::wire::{Accounts, ComputeNodes, ImplementationAddresses};
use intents_spec::ComputeNodeV1;
use intents_spec::{Address, BaseType, ComputeNode, ComputeSource, Index, SpecError, ValueRef, ValueType};

use crate::borsh::LENGTH_PREFIX;
use crate::rent::{rent_exempt_minimum, RENT_SYSVAR};
use crate::value::Context;
use crate::{Chain, EngineError};

/// A node's value: an unsigned integer, or a key to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Computed {
    Integer(u128),
    Key(Address),
}

impl Computed {
    fn integer(self) -> Result<u128, EngineError> {
        match self {
            Self::Integer(value) => Ok(value),
            Self::Key(_) => Err(EngineError::Compute),
        }
    }
}

impl<'r, C: Chain> Context<'r, C> {
    /// The value of output `output`, which a computed node holds.
    pub(crate) fn computed_output(&self, output: u8) -> Result<Computed, EngineError> {
        let implementation = self.documents.implementation;
        let node = *implementation.computed_outputs()?.get(usize::from(output)).ok_or(SpecError::BadIndex)?;
        let nodes = implementation.compute_nodes()?;

        if nodes.len() > COMPUTE_NODES {
            return Err(SpecError::BadIndex.into());
        }

        let mut values = [Err(EngineError::Compute); COMPUTE_NODES];

        for (position, entry) in nodes.iter().enumerate() {
            let value = self.evaluate(entry, &values);
            *values.get_mut(position).ok_or(EngineError::Compute)? = value;
        }

        *values.get(usize::from(node)).ok_or(SpecError::BadIndex)?
    }

    fn evaluate(
        &self,
        entry: &ComputeNodeV1,
        values: &[Result<Computed, EngineError>],
    ) -> Result<Computed, EngineError> {
        let earlier =
            |index: Index<ComputeNodes>| *values.get(usize::from(index)).unwrap_or(&Err(EngineError::Compute));
        let integer = |index: Index<ComputeNodes>| earlier(index)?.integer();
        let flag = |value: bool| Ok(Computed::Integer(u128::from(value)));

        match entry.node()? {
            ComputeNode::Value { value, .. } => self.computed_value(value),
            ComputeNode::Field { account, owner, offset, value_type } => {
                self.field(account, owner, offset.get(), value_type)
            }
            ComputeNode::Exists { account, .. } => {
                self.held_account(account).map(|found| Computed::Integer(u128::from(found.lamports != 0)))
            }
            ComputeNode::Lamports { account, .. } => {
                self.held_account(account).map(|found| Computed::Integer(u128::from(found.lamports)))
            }
            ComputeNode::Len { value, .. } => self.length(value),
            ComputeNode::Rent { bytes, sysvar, .. } => self.rent(integer(bytes)?, sysvar).map(Computed::Integer),
            ComputeNode::MulDiv { a, b, divisor, .. } => {
                mul_div(integer(a)?, integer(b)?, integer(divisor)?).map(Computed::Integer)
            }
            ComputeNode::Select { condition, then, otherwise, .. } => {
                earlier(if integer(condition)? != 0 { then } else { otherwise })
            }
            ComputeNode::Ensure { condition, value, .. } => match integer(condition)? {
                0 => Err(EngineError::EnsureFailed { condition }),
                _ => earlier(value),
            },
            ComputeNode::Add { left, right, .. } => {
                integer(left)?.checked_add(integer(right)?).map(Computed::Integer).ok_or(EngineError::Compute)
            }
            ComputeNode::Sub { left, right, .. } => {
                integer(left)?.checked_sub(integer(right)?).map(Computed::Integer).ok_or(EngineError::Compute)
            }
            ComputeNode::Equals { left, right, .. } => flag(earlier(left)? == earlier(right)?),
            ComputeNode::And { left, right, .. } => flag(integer(left)? != 0 && integer(right)? != 0),
            ComputeNode::Or { left, right, .. } => flag(integer(left)? != 0 || integer(right)? != 0),
        }
    }

    fn computed_value(&self, value: ValueRef) -> Result<Computed, EngineError> {
        match value.compute_source().ok_or(EngineError::Compute)? {
            ComputeSource::Input(input) => {
                let input = self.documents.input(input.into())?;

                scalar(input.declaration.value_type()?, input.present().ok_or(EngineError::Compute)?)
            }
            ComputeSource::Literal(literal) => {
                let literal = self.documents.implementation.entry(literal)?;

                scalar(literal.value_type()?, self.documents.implementation.text(literal.bytes)?)
            }
            ComputeSource::Key(key) => self.address_of(key).map(|address| Computed::Key(*address)),
        }
    }

    fn field(
        &self,
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: u32,
        value_type: ValueType,
    ) -> Result<Computed, EngineError> {
        if self.held_account(account)?.lamports == 0 {
            return Err(EngineError::AbsentAccount { account });
        }

        let short = EngineError::ShortData { account };
        let len = value_type.fixed_len().ok_or(EngineError::Compute)?;
        let start = usize::try_from(offset).map_err(|_| short)?;
        let end = start.checked_add(len).ok_or(short)?;
        let bytes = self.account_data(account, owner)?.get(start..end).ok_or(short)?;

        scalar(value_type, bytes)
    }

    /// The length of a string or bytes input, which borsh prefixes with a `u32`.
    fn length(&self, value: Index<ComputeNodes>) -> Result<Computed, EngineError> {
        let nodes = self.documents.implementation.compute_nodes()?;
        let ComputeNode::Value { value: reference, .. } =
            nodes.get(usize::from(value)).ok_or(SpecError::BadIndex)?.node()?
        else {
            return Err(EngineError::Compute);
        };

        if reference.input_table().is_none() {
            return Err(EngineError::Compute);
        }

        let input = self.documents.input(reference)?;
        let value_type = input.declaration.value_type()?;

        if value_type.array || !matches!(value_type.base, BaseType::String | BaseType::Bytes) {
            return Err(EngineError::Compute);
        }

        let bytes = input.present().ok_or(EngineError::Compute)?;
        let len = bytes.len().checked_sub(LENGTH_PREFIX).ok_or(EngineError::Compute)?;

        Ok(Computed::Integer(u128::try_from(len).map_err(|_| EngineError::Compute)?))
    }

    fn rent(&self, bytes: u128, sysvar: Index<Accounts>) -> Result<u128, EngineError> {
        let address = self.addresses.get(sysvar).ok_or(EngineError::Unresolved { account: sysvar })?;
        let account = self.held_account(sysvar)?;

        if *address != RENT_SYSVAR {
            return Err(EngineError::Compute);
        }

        let len = u64::try_from(bytes).map_err(|_| EngineError::Compute)?;

        Ok(u128::from(rent_exempt_minimum(account.data, len)?))
    }
}

/// An unsigned integer, little-endian, or a key.
fn scalar(value_type: ValueType, bytes: &[u8]) -> Result<Computed, EngineError> {
    if value_type.array {
        return Err(EngineError::Compute);
    }

    if matches!(value_type.base, BaseType::Address | BaseType::Mint) {
        let key: [u8; 32] = bytes.try_into().map_err(|_| EngineError::Compute)?;

        return Ok(Computed::Key(Address(key)));
    }

    let len = value_type.base.integer_len().filter(|_| value_type.base.is_unsigned()).ok_or(EngineError::Compute)?;
    let mut wide = [0u8; 16];
    wide.get_mut(..len).ok_or(EngineError::Compute)?.copy_from_slice(bytes.get(..len).ok_or(EngineError::Compute)?);

    Ok(Computed::Integer(u128::from_le_bytes(wide)))
}

/// `a * b / divisor`, rounded down, through a 256-bit product, so that a price in Q64.64 squared
/// does not overflow. The quotient must fit 128 bits.
pub(crate) fn mul_div(a: u128, b: u128, divisor: u128) -> Result<u128, EngineError> {
    let product = U256::from(a).checked_mul(U256::from(b));
    let quotient = product.and_then(|product| product.checked_div(U256::from(divisor)));

    quotient.and_then(|quotient| u128::try_from(quotient).ok()).ok_or(EngineError::Compute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_div_keeps_the_full_product() {
        assert_eq!(mul_div(u128::MAX, u128::MAX, u128::MAX), Ok(u128::MAX));
        assert_eq!(mul_div(1 << 100, 1 << 100, 1 << 127), Ok(1 << 73));
        assert_eq!(mul_div(7, 3, 2), Ok(10));
        assert_eq!(mul_div(u128::MAX, 2, 1), Err(EngineError::Compute));
        assert_eq!(mul_div(1, 1, 0), Err(EngineError::Compute));
    }

    #[test]
    fn mul_div_matches_u128_where_it_fits() {
        let cases = [(123_456_789u128, 987_654_321u128, 1_000u128), (u64::MAX.into(), 3, 7), (0, 5, 3)];

        for (a, b, divisor) in cases {
            assert_eq!(mul_div(a, b, divisor), Ok((a * b).div_euclid(divisor)));
        }
    }

    #[test]
    fn the_rent_sysvar_address_is_pinned() {
        assert_eq!(RENT_SYSVAR, crate::test_support::address("SysvarRent111111111111111111111111111111111"));
    }
}
