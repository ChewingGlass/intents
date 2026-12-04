//! Evaluates a static read's computed outputs (`DESIGN.md`, 4.20). Each node runs once, in order,
//! and keeps its value or its error. A node fails only when it uses a failed node, so a `Select`
//! never fails on the branch that it does not take.
//!
//! Offchain only: the table of values exceeds the SBF stack frame, and no program reads a quote.

use sdp_intents_spec::wire::ComputeNodeV1;
use sdp_intents_spec::{Address, BaseType, BinaryOp, ComputeNode, SpecError, ValueRef, ValueSource, ValueType};

use crate::borsh::LENGTH_PREFIX;
use crate::value::Context;
use crate::{Chain, EngineError};

/// `sdp_intents_spec::limits::COMPUTE_NODES`.
const MAX_NODES: usize = 64;
/// Solana's rent sysvar, `SysvarRent111111111111111111111111111111111`.
pub(crate) const RENT_SYSVAR: Address = Address([
    6, 167, 213, 23, 25, 44, 92, 81, 33, 140, 201, 76, 61, 74, 241, 127, 88, 218, 238, 8, 155, 161, 253, 68, 227, 219,
    217, 138, 0, 0, 0, 0,
]);
/// Each account pays rent for 128 bytes more than it holds.
const ACCOUNT_STORAGE_OVERHEAD: u128 = 128;
/// The Rent sysvar's `exemption_threshold` as `f64::to_le_bytes`: 2.0, and 1.0 after SIMD-0194.
const THRESHOLD_TWO: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 64];
const THRESHOLD_ONE: [u8; 8] = [0, 0, 0, 0, 0, 0, 240, 63];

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

        if nodes.len() > MAX_NODES {
            return Err(SpecError::BadIndex.into());
        }

        let mut values = [Err(EngineError::Compute); MAX_NODES];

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
        let earlier = |index: u8| *values.get(usize::from(index)).unwrap_or(&Err(EngineError::Compute));
        let integer = |index: u8| earlier(index)?.integer();

        match entry.node()? {
            ComputeNode::Value(value) => self.computed_value(value),
            ComputeNode::Field { account, owner, offset, value_type } => self.field(account, owner, offset, value_type),
            ComputeNode::Len(value) => self.length(value),
            ComputeNode::Rent { bytes, sysvar } => self.rent(integer(bytes)?, sysvar).map(Computed::Integer),
            ComputeNode::Binary { op: BinaryOp::Equals, left, right } => {
                Ok(Computed::Integer(u128::from(earlier(left)? == earlier(right)?)))
            }
            ComputeNode::Binary { op, left, right } => {
                binary(op, integer(left)?, integer(right)?).map(Computed::Integer)
            }
            ComputeNode::MulDiv { a, b, divisor } => {
                mul_div(integer(a)?, integer(b)?, integer(divisor)?).map(Computed::Integer)
            }
            ComputeNode::Select { condition, then, otherwise } => {
                earlier(if integer(condition)? != 0 { then } else { otherwise })
            }
        }
    }

    fn computed_value(&self, value: ValueRef) -> Result<Computed, EngineError> {
        match value.source {
            ValueSource::Input => {
                let input =
                    self.documents.interface.inputs()?.get(usize::from(value.index)).ok_or(SpecError::BadIndex)?;
                let bytes = present(self.documents.intent.input(value.index)?, input.optional())?;

                scalar(input.value_type()?, bytes)
            }
            ValueSource::Literal => {
                let literals = self.documents.implementation.literals()?;
                let literal = literals.get(usize::from(value.index)).ok_or(SpecError::BadIndex)?;

                scalar(ValueType::try_from(literal.value_type)?, self.documents.implementation.text(literal.bytes)?)
            }
            ValueSource::Address | ValueSource::Account => self.address(value).map(|address| Computed::Key(*address)),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => Err(EngineError::Compute),
        }
    }

    fn field(&self, account: u8, owner: u8, offset: u32, value_type: ValueType) -> Result<Computed, EngineError> {
        let short = EngineError::ShortData { account };
        let len = value_type.fixed_len().ok_or(EngineError::Compute)?;
        let start = usize::try_from(offset).map_err(|_| short)?;
        let end = start.checked_add(len).ok_or(short)?;
        let bytes = self.account_data(account, owner)?.get(start..end).ok_or(short)?;

        scalar(value_type, bytes)
    }

    /// The length of a string or bytes input, which borsh prefixes with a `u32`.
    fn length(&self, value: u8) -> Result<Computed, EngineError> {
        let nodes = self.documents.implementation.compute_nodes()?;
        let ComputeNode::Value(reference) = nodes.get(usize::from(value)).ok_or(SpecError::BadIndex)?.node()? else {
            return Err(EngineError::Compute);
        };

        let bytes = match reference.source {
            ValueSource::Input => {
                let input =
                    self.documents.interface.inputs()?.get(usize::from(reference.index)).ok_or(SpecError::BadIndex)?;
                let value_type = input.value_type()?;

                if value_type.array || !matches!(value_type.base, BaseType::String | BaseType::Bytes) {
                    return Err(EngineError::Compute);
                }

                present(self.documents.intent.input(reference.index)?, input.optional())?
            }
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => return Err(EngineError::Compute),
        };

        let len = bytes.len().checked_sub(LENGTH_PREFIX).ok_or(EngineError::Compute)?;

        Ok(Computed::Integer(u128::try_from(len).map_err(|_| EngineError::Compute)?))
    }

    /// `Rent::try_minimum_balance` of `solana-rent` 4.5: the bytes and the overhead, at the rate,
    /// doubled while the threshold is the old 2.0.
    fn rent(&self, bytes: u128, sysvar: u8) -> Result<u128, EngineError> {
        let address = self.addresses.get(sysvar).ok_or(EngineError::Unresolved { account: sysvar })?;
        let account = self.chain.account(address).ok_or(EngineError::MissingData { account: sysvar })?;

        if *address != RENT_SYSVAR {
            return Err(EngineError::Compute);
        }

        let data = account.data;
        let rate = data.get(..8).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes);
        let threshold: Option<[u8; 8]> = data.get(8..16).and_then(|bytes| bytes.try_into().ok());
        let factor = match threshold {
            Some(THRESHOLD_TWO) => 2,
            Some(THRESHOLD_ONE) => 1,
            _ => return Err(EngineError::Compute),
        };
        let rate = u128::from(rate.ok_or(EngineError::ShortData { account: sysvar })?);

        bytes
            .checked_add(ACCOUNT_STORAGE_OVERHEAD)
            .and_then(|total| total.checked_mul(rate))
            .and_then(|total| total.checked_mul(factor))
            .ok_or(EngineError::Compute)
    }
}

/// The value of a present input: an optional one drops its tag, and an absent one fails.
fn present(bytes: &[u8], optional: bool) -> Result<&[u8], EngineError> {
    match (optional, bytes.split_first()) {
        (false, _) => Ok(bytes),
        (true, Some((1, value))) => Ok(value),
        (true, _) => Err(EngineError::Compute),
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
        BinaryOp::Mul => left.checked_mul(right),
        BinaryOp::Div => left.checked_div(right),
        BinaryOp::Min => Some(left.min(right)),
        BinaryOp::Equals => Some(u128::from(left == right)),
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
            assert_eq!(mul_div(a, b, divisor), Ok(a * b / divisor));
        }
    }

    #[test]
    fn the_rent_sysvar_address_is_pinned() {
        assert_eq!(RENT_SYSVAR, crate::test_support::address("SysvarRent111111111111111111111111111111111"));
    }
}
