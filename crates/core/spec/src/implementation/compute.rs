//! A static read's computed outputs (`DESIGN.md`, 4.20): each output is the value of a node of a
//! small expression over inputs, literals, account fields, account existence, account balances,
//! string lengths and rent. A client uses one to quote a bound, such as a swap's minimum output,
//! before it plans. Nothing onchain runs it.
//!
//! A node names only nodes before it, so one pass in order evaluates every node. `And`, `Or` and
//! `Ensure` let a read refuse inputs that it cannot price.

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::view::Implementation;
use crate::wire::PodU32;
use crate::wire::{Accounts, Checked, ComputeNodes, ImplementationAddresses, Index, Zero5, Zero6, Zero7};
#[cfg(not(target_os = "solana"))]
use crate::{
    values::counts::{check_index, Counts},
    wire::code::wire_code,
    SpecError,
};
use crate::{ValueRef, ValueType};

/// A node of a read's expression, as a node stores it. Each `Index<ComputeNodes>` names an earlier
/// node. `Sub` fails rather than wrap. `Equals`, `And` and `Or` are `1` or `0`, and `And` and `Or`
/// take a value that is not zero as true.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum ComputeNode {
    /// An input, a literal, an address, or an account's address.
    Value {
        value: ValueRef,
        zero: Zero6,
    } = 1,
    /// The bytes at `offset` of account `account`, which program `owner` owns, as `value_type`.
    Field {
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: PodU32,
        value_type: ValueType,
    } = 2,
    /// `1` when account `account` exists, else `0`.
    Exists {
        account: Index<Accounts>,
        zero: Zero7,
    } = 3,
    /// The length in bytes of a string or bytes value.
    Len {
        value: Index<ComputeNodes>,
        zero: Zero7,
    } = 4,
    /// The rent-exempt minimum of an account of `bytes` bytes, from the Rent sysvar at account `sysvar`.
    Rent {
        bytes: Index<ComputeNodes>,
        sysvar: Index<Accounts>,
        zero: Zero6,
    } = 5,
    Add {
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
        zero: Zero6,
    } = 6,
    Sub {
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
        zero: Zero6,
    } = 7,
    /// `a * b / divisor`, rounded down, with a 256-bit product.
    MulDiv {
        a: Index<ComputeNodes>,
        b: Index<ComputeNodes>,
        divisor: Index<ComputeNodes>,
        zero: Zero5,
    } = 8,
    Equals {
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
        zero: Zero6,
    } = 9,
    /// `then` when `condition` is not zero, else `otherwise`.
    Select {
        condition: Index<ComputeNodes>,
        then: Index<ComputeNodes>,
        otherwise: Index<ComputeNodes>,
        zero: Zero5,
    } = 10,
    And {
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
        zero: Zero6,
    } = 11,
    Or {
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
        zero: Zero6,
    } = 12,
    /// `value` when `condition` is not zero. Otherwise the node fails.
    Ensure {
        condition: Index<ComputeNodes>,
        value: Index<ComputeNodes>,
        zero: Zero6,
    } = 13,
    /// The lamports of account `account`, or `0` when it does not exist.
    Lamports {
        account: Index<Accounts>,
        zero: Zero7,
    } = 14,
}

const _: () = assert!(core::mem::size_of::<ComputeNode>() == 9);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ComputeNodeV1 {
    pub node: Checked<ComputeNode, 9>,
}

#[cfg(not(target_os = "solana"))]
wire_code! {
    /// A node that takes two earlier nodes.
    pub enum BinaryOp {
        Add = 6,
        Sub = 7,
        Equals = 9,
        And = 11,
        Or = 12,
    }
}

/// A node of a [`BinaryOp`].
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinaryNode {
    pub op: BinaryOp,
    pub left: Index<ComputeNodes>,
    pub right: Index<ComputeNodes>,
}

#[cfg(not(target_os = "solana"))]
impl ComputeNodeV1 {
    pub fn new(node: ComputeNode) -> Self {
        Self { node: Checked::new(node) }
    }

    pub fn node(&self) -> Result<ComputeNode, SpecError> {
        self.node.get()
    }
}

#[cfg(not(target_os = "solana"))]
impl ComputeNode {
    pub fn value(value: ValueRef) -> Self {
        Self::Value { value, zero: Zero6::default() }
    }

    pub fn field(
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: u32,
        value_type: ValueType,
    ) -> Self {
        Self::Field { account, owner, offset: PodU32::new(offset), value_type }
    }

    pub fn exists(account: Index<Accounts>) -> Self {
        Self::Exists { account, zero: Zero7::default() }
    }

    pub fn lamports(account: Index<Accounts>) -> Self {
        Self::Lamports { account, zero: Zero7::default() }
    }

    pub fn len(value: Index<ComputeNodes>) -> Self {
        Self::Len { value, zero: Zero7::default() }
    }

    pub fn rent(bytes: Index<ComputeNodes>, sysvar: Index<Accounts>) -> Self {
        Self::Rent { bytes, sysvar, zero: Zero6::default() }
    }

    pub fn binary(node: BinaryNode) -> Self {
        let BinaryNode { op, left, right } = node;
        let zero = Zero6::default();

        match op {
            BinaryOp::Add => Self::Add { left, right, zero },
            BinaryOp::Sub => Self::Sub { left, right, zero },
            BinaryOp::Equals => Self::Equals { left, right, zero },
            BinaryOp::And => Self::And { left, right, zero },
            BinaryOp::Or => Self::Or { left, right, zero },
        }
    }

    pub fn mul_div(a: Index<ComputeNodes>, b: Index<ComputeNodes>, divisor: Index<ComputeNodes>) -> Self {
        Self::MulDiv { a, b, divisor, zero: Zero5::default() }
    }

    pub fn select(condition: Index<ComputeNodes>, then: Index<ComputeNodes>, otherwise: Index<ComputeNodes>) -> Self {
        Self::Select { condition, then, otherwise, zero: Zero5::default() }
    }

    pub fn ensure(condition: Index<ComputeNodes>, value: Index<ComputeNodes>) -> Self {
        Self::Ensure { condition, value, zero: Zero6::default() }
    }

    /// The operation and operands of a node that takes two nodes.
    pub fn as_binary(&self) -> Option<BinaryNode> {
        let (op, left, right) = match *self {
            Self::Add { left, right, .. } => (BinaryOp::Add, left, right),
            Self::Sub { left, right, .. } => (BinaryOp::Sub, left, right),
            Self::Equals { left, right, .. } => (BinaryOp::Equals, left, right),
            Self::And { left, right, .. } => (BinaryOp::And, left, right),
            Self::Or { left, right, .. } => (BinaryOp::Or, left, right),
            Self::Value { .. }
            | Self::Field { .. }
            | Self::Exists { .. }
            | Self::Lamports { .. }
            | Self::Len { .. }
            | Self::Rent { .. }
            | Self::MulDiv { .. }
            | Self::Select { .. }
            | Self::Ensure { .. } => return None,
        };

        Some(BinaryNode { op, left, right })
    }

    /// The account whose data or lamports this node reads.
    pub fn read_account(&self) -> Option<Index<Accounts>> {
        match *self {
            Self::Field { account, .. }
            | Self::Exists { account, .. }
            | Self::Lamports { account, .. }
            | Self::Rent { sysvar: account, .. } => Some(account),
            Self::Value { .. }
            | Self::Len { .. }
            | Self::Add { .. }
            | Self::Sub { .. }
            | Self::Equals { .. }
            | Self::And { .. }
            | Self::Or { .. }
            | Self::MulDiv { .. }
            | Self::Select { .. }
            | Self::Ensure { .. } => None,
        }
    }

    /// The nodes that this node reads.
    pub fn children(&self) -> [Option<Index<ComputeNodes>>; 3] {
        match *self {
            Self::Value { .. } | Self::Field { .. } | Self::Exists { .. } | Self::Lamports { .. } => [None; 3],
            Self::Len { value, .. } => [Some(value), None, None],
            Self::Rent { bytes, .. } => [Some(bytes), None, None],
            Self::Add { left, right, .. }
            | Self::Sub { left, right, .. }
            | Self::Equals { left, right, .. }
            | Self::And { left, right, .. }
            | Self::Or { left, right, .. } => [Some(left), Some(right), None],
            Self::MulDiv { a, b, divisor, .. } => [Some(a), Some(b), Some(divisor)],
            Self::Select { condition, then, otherwise, .. } => [Some(condition), Some(then), Some(otherwise)],
            Self::Ensure { condition, value, .. } => [Some(condition), Some(value), None],
        }
    }
}

impl<'a> Implementation<'a> {
    /// Only a read computes, and a read computes each output. Each node names earlier nodes and
    /// entries that exist, and a field has a fixed size.
    #[cfg(not(target_os = "solana"))]
    pub(super) fn validate_compute(&self, counts: Counts) -> Result<(), SpecError> {
        let nodes = self.compute_nodes()?;
        let outputs = self.computed_outputs()?;

        let fits = match self.recipe()?.parts().compute {
            true => !outputs.is_empty(),
            false => nodes.is_empty() && outputs.is_empty(),
        };

        if !fits {
            return Err(SpecError::BadRecipe);
        }

        nodes.iter().enumerate().try_for_each(|(position, node)| check_node(counts, position, &node.node()?))?;
        outputs.iter().try_for_each(|node| check_index(*node, nodes.len()))
    }
}

#[cfg(not(target_os = "solana"))]
fn check_node(counts: Counts, position: usize, node: &ComputeNode) -> Result<(), SpecError> {
    node.children().into_iter().flatten().try_for_each(|child| check_index(child, position))?;

    match *node {
        ComputeNode::Value { value, .. } => match value.compute_source() {
            Some(_) => counts.check_value(value),
            None => Err(SpecError::BadIndex),
        },
        ComputeNode::Field { account, owner, value_type, .. } => {
            check_index(account, counts.accounts)?;
            check_index(owner, counts.implementation_addresses)?;

            match value_type.is_unsigned_or_key() {
                true => Ok(()),
                false => Err(SpecError::BadCode),
            }
        }
        ComputeNode::Exists { account, .. }
        | ComputeNode::Lamports { account, .. }
        | ComputeNode::Rent { sysvar: account, .. } => check_index(account, counts.accounts),
        ComputeNode::Len { .. }
        | ComputeNode::Add { .. }
        | ComputeNode::Sub { .. }
        | ComputeNode::Equals { .. }
        | ComputeNode::And { .. }
        | ComputeNode::Or { .. }
        | ComputeNode::MulDiv { .. }
        | ComputeNode::Select { .. }
        | ComputeNode::Ensure { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BaseType;

    fn node(index: u8) -> Index<ComputeNodes> {
        Index::new(index)
    }

    #[test]
    fn each_node_round_trips() {
        let binary = |op| ComputeNode::binary(BinaryNode { op, left: node(1), right: node(2) });
        let nodes = [
            ComputeNode::value(ValueRef::ImplementationLiteral(Index::new(3))),
            ComputeNode::field(Index::new(1), Index::new(2), 70_000, ValueType { base: BaseType::U128, array: false }),
            ComputeNode::exists(Index::new(1)),
            ComputeNode::lamports(Index::new(1)),
            ComputeNode::len(node(4)),
            ComputeNode::rent(node(5), Index::new(0)),
            binary(BinaryOp::Equals),
            ComputeNode::mul_div(node(1), node(2), node(3)),
            ComputeNode::select(node(1), node(2), node(3)),
            binary(BinaryOp::And),
            binary(BinaryOp::Or),
            ComputeNode::ensure(node(1), node(2)),
        ];

        for node in nodes {
            assert_eq!(ComputeNodeV1::new(node).node(), Ok(node));
        }
    }

    #[test]
    fn a_node_names_only_earlier_nodes() {
        let counts = Counts {
            inputs: 0,
            implementation_inputs: 0,
            outputs: 0,
            accounts: 1,
            addresses: 1,
            literals: 0,
            implementation_addresses: 0,
            implementation_literals: 0,
            bumps: false,
        };
        let add = ComputeNode::binary(BinaryNode { op: BinaryOp::Add, left: node(0), right: node(2) });

        assert_eq!(check_node(counts, 2, &add), Err(SpecError::BadIndex));
        assert_eq!(check_node(counts, 3, &add), Ok(()));
    }

    #[test]
    fn binary_codes_are_the_node_codes() {
        for op in [BinaryOp::Add, BinaryOp::Sub, BinaryOp::Equals, BinaryOp::And, BinaryOp::Or] {
            let stored = ComputeNodeV1::new(ComputeNode::binary(BinaryNode { op, left: node(0), right: node(0) }));

            assert_eq!(stored.node.to_bytes()[0], u8::from(op));
        }
    }

    #[test]
    fn refuses_a_stray_padding_byte() {
        let stored = ComputeNodeV1 { node: Checked::from_bytes([4, 0, 1, 0, 0, 0, 0, 0, 0]) };

        assert_eq!(stored.node(), Err(SpecError::BadCode));
    }
}
