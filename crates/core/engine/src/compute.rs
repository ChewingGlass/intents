//! Evaluates a static read's computed outputs (`DESIGN.md`, 4.20). Each node runs once, in order,
//! and keeps its value or its error. A `Select` never fails on the branch that it does not take.
//! A field of an account that does not exist fails, so a read that allows a missing account
//! guards the field with a `Select` over an `Exists`.
//!
//! Offchain only: the table of values exceeds the SBF stack frame, and no program reads a quote.

use intents_spec::layout::{Accounts, ComputeNodes, ImplementationAddresses};
use intents_spec::limits::COMPUTE_NODES;
use intents_spec::wire::ComputeNodeV1;
use intents_spec::{Address, BaseType, BinaryNode, BinaryOp, ComputeNode, Index, SpecError, ValueRef, ValueType};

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
        let node = entry.node()?;

        if let Some(BinaryNode { op, left, right }) = node.as_binary() {
            return match op {
                BinaryOp::Equals => Ok(Computed::Integer(u128::from(earlier(left)? == earlier(right)?))),
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::And | BinaryOp::Or => {
                    binary(op, integer(left)?, integer(right)?).map(Computed::Integer)
                }
            };
        }

        match node {
            ComputeNode::Value { value, .. } => self.computed_value(value),
            ComputeNode::Field { account, owner, offset, value_type } => {
                self.field(account, owner, offset.get(), value_type)
            }
            ComputeNode::Exists { account, .. } => {
                self.held_account(account).map(|found| Computed::Integer(u128::from(found.lamports != 0)))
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
                0 => Err(EngineError::EnsureFailed { condition: u8::from(condition) }),
                _ => earlier(value),
            },
            ComputeNode::Add { .. }
            | ComputeNode::Sub { .. }
            | ComputeNode::Equals { .. }
            | ComputeNode::And { .. }
            | ComputeNode::Or { .. } => Err(EngineError::Compute),
        }
    }

    fn computed_value(&self, value: ValueRef) -> Result<Computed, EngineError> {
        match value {
            ValueRef::Input(_) | ValueRef::ImplementationInput(_) => {
                let input = self.documents.input(value)?;

                scalar(input.declaration.value_type()?, input.present().ok_or(EngineError::Compute)?)
            }
            ValueRef::ImplementationLiteral(literal) => {
                let literal = self.documents.implementation.entry(literal)?;

                scalar(literal.value_type()?, self.documents.implementation.text(literal.bytes)?)
            }
            ValueRef::Address(_) | ValueRef::ImplementationAddress(_) | ValueRef::Account(_) => {
                self.address(value).map(|address| Computed::Key(*address))
            }
            ValueRef::None(_)
            | ValueRef::Literal(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::StatedBuild(_) => Err(EngineError::Compute),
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
            return Err(EngineError::AbsentAccount { account: u8::from(account) });
        }

        let short = EngineError::ShortData { account: u8::from(account) };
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
        let index = u8::from(sysvar);
        let address = self.addresses.get(index).ok_or(EngineError::Unresolved { account: index })?;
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

fn binary(op: BinaryOp, left: u128, right: u128) -> Result<u128, EngineError> {
    let result = match op {
        BinaryOp::Add => left.checked_add(right),
        BinaryOp::Sub => left.checked_sub(right),
        BinaryOp::Equals => Some(u128::from(left == right)),
        BinaryOp::And => Some(u128::from(left != 0 && right != 0)),
        BinaryOp::Or => Some(u128::from(left != 0 || right != 0)),
    };

    result.ok_or(EngineError::Compute)
}

/// `a * b / divisor`, rounded down, through a 256-bit product, so that a price in Q64.64 squared
/// does not overflow. The quotient must fit 128 bits.
pub(crate) fn mul_div(a: u128, b: u128, divisor: u128) -> Result<u128, EngineError> {
    if divisor == 0 {
        return Err(EngineError::Compute);
    }

    let (high, low) = wide_mul(a, b);

    if high >= divisor {
        return Err(EngineError::Compute);
    }

    let (mut remainder, mut quotient) = (high, 0u128);

    for bit in (0..128u32).rev() {
        let next = low.checked_shr(bit).unwrap_or(0) & 1;
        let carry = remainder.checked_shr(127).unwrap_or(0);
        remainder = remainder.wrapping_shl(1) | next;

        if carry == 1 || remainder >= divisor {
            remainder = remainder.wrapping_sub(divisor);
            quotient |= 1u128.checked_shl(bit).unwrap_or(0);
        }
    }

    Ok(quotient)
}

/// The 256-bit product as its high and low halves. Each partial product of two 64-bit halves fits
/// 128 bits, and no sum overflows, so the wrapping operations never wrap.
fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    const LOW: u128 = 0xFFFF_FFFF_FFFF_FFFF;

    let (a_high, a_low) = (a >> 64, a & LOW);
    let (b_high, b_low) = (b >> 64, b & LOW);
    let low_low = a_low.wrapping_mul(b_low);
    let high_low = a_high.wrapping_mul(b_low);
    let low_high = a_low.wrapping_mul(b_high);
    let high_high = a_high.wrapping_mul(b_high);

    let middle = (low_low >> 64).wrapping_add(high_low & LOW).wrapping_add(low_high & LOW);
    let low = (middle << 64) | (low_low & LOW);
    let high = high_high.wrapping_add(high_low >> 64).wrapping_add(low_high >> 64).wrapping_add(middle >> 64);

    (high, low)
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
