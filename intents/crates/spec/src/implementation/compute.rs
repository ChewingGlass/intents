//! A static read's computed outputs (`DESIGN.md`, 4.20): each output is the value of a node of a
//! small expression over inputs, literals, account fields, string lengths and rent. A client uses
//! one to quote a bound, such as a swap's minimum output, before it plans. Nothing onchain runs it.
//!
//! Spec 1.6 adds it. Its fixed part follows the build's fixed part in the extension area. A node
//! names only nodes before it, so one pass in order evaluates every node. Spec 1.12 adds `And`, `Or`
//! and `Ensure`, so a read can refuse inputs that it cannot price.

use bytemuck::{Pod, Zeroable};

use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::view::Implementation;
use super::wire::RecipeKind;
use crate::code::wire_code;
use crate::counts::{check_index, Counts};
use crate::region::Region;
use crate::{
    BaseType, SpecError, TableRefV1, ValueRef, ValueRefV1, ValueSource, ValueType, COMPUTE_MINOR, ENSURE_MINOR,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ComputeDocV1 {
    pub nodes: TableRefV1,
    /// One node index, a `u8`, for each output of the interface, in order. Empty unless the recipe
    /// is a read whose outputs are computed.
    pub outputs: TableRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ComputeNodeV1 {
    pub op: u8,
    /// The type of a field. Zero for every other node.
    pub value_type: u8,
    pub payload: [u8; 6],
}

const _: () = assert!(core::mem::size_of::<ComputeDocV1>() == 6);
const _: () = assert!(core::mem::size_of::<ComputeNodeV1>() == 8);
const _: () = assert!(core::mem::align_of::<ComputeNodeV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ComputeNodeV1, payload) == 2);

wire_code! {
    pub enum ComputeOp {
        Value = 1,
        Field = 2,
        Len = 3,
        Rent = 4,
        Add = 5,
        Sub = 6,
        Mul = 7,
        Div = 8,
        MulDiv = 9,
        Min = 10,
        Equals = 11,
        Select = 12,
        And = 13,
        Or = 14,
        Ensure = 15,
    }
}

/// An operation on two nodes. `Sub` and `Div` fail rather than wrap or divide by zero. `Equals`,
/// `And` and `Or` are `1` or `0`, and `And` and `Or` take a value that is not zero as true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Equals,
    And,
    Or,
}

/// A decoded [`ComputeNodeV1`]. Each `u8` names an earlier node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeNode {
    /// An input, a literal, an address, or an account's address.
    Value(ValueRef),
    /// The bytes at `offset` of account `account`, which program `owner` owns, as `value_type`.
    Field {
        account: u8,
        owner: u8,
        offset: u32,
        value_type: ValueType,
    },
    /// The length in bytes of a string or bytes value.
    Len(u8),
    /// The rent-exempt minimum of an account of `bytes` bytes, from the Rent sysvar at account `sysvar`.
    Rent {
        bytes: u8,
        sysvar: u8,
    },
    Binary {
        op: BinaryOp,
        left: u8,
        right: u8,
    },
    /// `a * b / divisor`, rounded down, with a 256-bit product.
    MulDiv {
        a: u8,
        b: u8,
        divisor: u8,
    },
    /// `then` when `condition` is not zero, else `otherwise`.
    Select {
        condition: u8,
        then: u8,
        otherwise: u8,
    },
    /// `value` when `condition` is not zero. Otherwise the node fails.
    Ensure {
        condition: u8,
        value: u8,
    },
}

impl ComputeNodeV1 {
    pub fn new(node: ComputeNode) -> Self {
        let (op, value_type, payload) = match node {
            ComputeNode::Value(value) => {
                let ValueRefV1 { source, index } = value.into();

                (ComputeOp::Value, 0, [source, index, 0, 0, 0, 0])
            }
            ComputeNode::Field { account, owner, offset, value_type } => {
                let [first, second, third, fourth] = offset.to_le_bytes();

                (ComputeOp::Field, value_type.into(), [account, owner, first, second, third, fourth])
            }
            ComputeNode::Len(value) => (ComputeOp::Len, 0, [value, 0, 0, 0, 0, 0]),
            ComputeNode::Rent { bytes, sysvar } => (ComputeOp::Rent, 0, [bytes, sysvar, 0, 0, 0, 0]),
            ComputeNode::Binary { op, left, right } => (binary_code(op), 0, [left, right, 0, 0, 0, 0]),
            ComputeNode::MulDiv { a, b, divisor } => (ComputeOp::MulDiv, 0, [a, b, divisor, 0, 0, 0]),
            ComputeNode::Select { condition, then, otherwise } => {
                (ComputeOp::Select, 0, [condition, then, otherwise, 0, 0, 0])
            }
            ComputeNode::Ensure { condition, value } => (ComputeOp::Ensure, 0, [condition, value, 0, 0, 0, 0]),
        };

        Self { op: op.into(), value_type, payload }
    }

    pub fn node(&self) -> Result<ComputeNode, SpecError> {
        let [first, second, third, fourth, fifth, sixth] = self.payload;
        let op = ComputeOp::try_from(self.op)?;
        let (node, used) = match op {
            ComputeOp::Value => (ComputeNode::Value(ValueRefV1 { source: first, index: second }.try_into()?), 2),
            ComputeOp::Field => {
                let offset = u32::from_le_bytes([third, fourth, fifth, sixth]);
                let value_type = ValueType::try_from(self.value_type)?;

                return Ok(ComputeNode::Field { account: first, owner: second, offset, value_type });
            }
            ComputeOp::Len => (ComputeNode::Len(first), 1),
            ComputeOp::Rent => (ComputeNode::Rent { bytes: first, sysvar: second }, 2),
            ComputeOp::MulDiv => (ComputeNode::MulDiv { a: first, b: second, divisor: third }, 3),
            ComputeOp::Select => (ComputeNode::Select { condition: first, then: second, otherwise: third }, 3),
            ComputeOp::Ensure => (ComputeNode::Ensure { condition: first, value: second }, 2),
            ComputeOp::Add
            | ComputeOp::Sub
            | ComputeOp::Mul
            | ComputeOp::Div
            | ComputeOp::Min
            | ComputeOp::Equals
            | ComputeOp::And
            | ComputeOp::Or => (ComputeNode::Binary { op: binary_op(op)?, left: first, right: second }, 2),
        };

        let unused = self.payload.get(used..).unwrap_or_default();

        match self.value_type == 0 && unused.iter().all(|byte| *byte == 0) {
            true => Ok(node),
            false => Err(SpecError::BadCode),
        }
    }
}

fn binary_code(op: BinaryOp) -> ComputeOp {
    match op {
        BinaryOp::Add => ComputeOp::Add,
        BinaryOp::Sub => ComputeOp::Sub,
        BinaryOp::Mul => ComputeOp::Mul,
        BinaryOp::Div => ComputeOp::Div,
        BinaryOp::Min => ComputeOp::Min,
        BinaryOp::Equals => ComputeOp::Equals,
        BinaryOp::And => ComputeOp::And,
        BinaryOp::Or => ComputeOp::Or,
    }
}

fn binary_op(op: ComputeOp) -> Result<BinaryOp, SpecError> {
    match op {
        ComputeOp::Add => Ok(BinaryOp::Add),
        ComputeOp::Sub => Ok(BinaryOp::Sub),
        ComputeOp::Mul => Ok(BinaryOp::Mul),
        ComputeOp::Div => Ok(BinaryOp::Div),
        ComputeOp::Min => Ok(BinaryOp::Min),
        ComputeOp::Equals => Ok(BinaryOp::Equals),
        ComputeOp::And => Ok(BinaryOp::And),
        ComputeOp::Or => Ok(BinaryOp::Or),
        ComputeOp::Value
        | ComputeOp::Field
        | ComputeOp::Len
        | ComputeOp::Rent
        | ComputeOp::MulDiv
        | ComputeOp::Select
        | ComputeOp::Ensure => Err(SpecError::BadCode),
    }
}

impl ComputeNode {
    /// The nodes that this node reads.
    pub fn children(&self) -> ([u8; 3], usize) {
        match *self {
            Self::Value(_) | Self::Field { .. } => ([0; 3], 0),
            Self::Len(value) => ([value, 0, 0], 1),
            Self::Rent { bytes, .. } => ([bytes, 0, 0], 1),
            Self::Binary { left, right, .. } => ([left, right, 0], 2),
            Self::MulDiv { a, b, divisor } => ([a, b, divisor], 3),
            Self::Select { condition, then, otherwise } => ([condition, then, otherwise], 3),
            Self::Ensure { condition, value } => ([condition, value, 0], 2),
        }
    }

    /// Whether the node needs spec 1.12.
    pub fn needs_ensure_minor(&self) -> bool {
        matches!(self, Self::Ensure { .. } | Self::Binary { op: BinaryOp::And | BinaryOp::Or, .. })
    }
}

impl<'a> Implementation<'a> {
    /// The computed outputs' fixed part, or none before spec 1.6.
    pub fn compute_doc(&self) -> Result<Option<&'a ComputeDocV1>, SpecError> {
        if self.spec_minor() < COMPUTE_MINOR {
            return Ok(None);
        }

        let offset = self
            .recipe_extension_len()?
            .saturating_add(core::mem::size_of::<NamesDocV1>())
            .saturating_add(core::mem::size_of::<LandedDocV1>());

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    pub fn compute_nodes(&self) -> Result<&'a [ComputeNodeV1], SpecError> {
        match self.compute_doc()? {
            Some(doc) => self.table(doc.nodes),
            None => Ok(&[]),
        }
    }

    /// The node of each computed output, in order, or none when the outputs are bytes of accounts.
    pub fn computed_outputs(&self) -> Result<&'a [u8], SpecError> {
        match self.compute_doc()? {
            Some(doc) => self.table(doc.outputs),
            None => Ok(&[]),
        }
    }

    /// Only a read computes. A read states its outputs as bytes or as nodes, never both. Each node
    /// names earlier nodes and entries that exist, a field has a fixed size, and a node of spec 1.12
    /// needs a document of spec 1.12.
    pub(super) fn validate_compute(&self, counts: Counts) -> Result<(), SpecError> {
        let nodes = self.compute_nodes()?;
        let outputs = self.computed_outputs()?;
        let read = self.recipe()? == RecipeKind::Read;

        let fits = match read {
            true => self.read_outputs()?.is_empty() != outputs.is_empty(),
            false => nodes.is_empty() && outputs.is_empty(),
        };

        if !fits {
            return Err(SpecError::BadRecipe);
        }

        let ensures = self.spec_minor() >= ENSURE_MINOR;

        nodes.iter().enumerate().try_for_each(|(position, node)| {
            let node = node.node()?;

            match node.needs_ensure_minor() && !ensures {
                true => Err(SpecError::BadCode),
                false => check_node(counts, position, &node),
            }
        })?;
        outputs.iter().try_for_each(|node| check_index(*node, nodes.len()))
    }
}

fn check_node(counts: Counts, position: usize, node: &ComputeNode) -> Result<(), SpecError> {
    let (children, count) = node.children();
    children.iter().take(count).try_for_each(|child| check_index(*child, position))?;

    match *node {
        ComputeNode::Value(value) => match value.source {
            ValueSource::Input
            | ValueSource::ImplementationInput
            | ValueSource::Literal
            | ValueSource::Address
            | ValueSource::Account => counts.check_value(value),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        },
        ComputeNode::Field { account, owner, value_type, .. } => {
            check_index(account, counts.accounts)?;
            check_index(owner, counts.addresses)?;

            match value_type.array || !(value_type.base.is_unsigned() || is_key(value_type.base)) {
                true => Err(SpecError::BadCode),
                false => Ok(()),
            }
        }
        ComputeNode::Rent { sysvar, .. } => check_index(sysvar, counts.accounts),
        ComputeNode::Len(_)
        | ComputeNode::Binary { .. }
        | ComputeNode::MulDiv { .. }
        | ComputeNode::Select { .. }
        | ComputeNode::Ensure { .. } => Ok(()),
    }
}

fn is_key(base: BaseType) -> bool {
    matches!(base, BaseType::Address | BaseType::Mint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_node_round_trips() {
        let nodes = [
            ComputeNode::Value(ValueRef { source: ValueSource::Literal, index: 3 }),
            ComputeNode::Field {
                account: 1,
                owner: 2,
                offset: 70_000,
                value_type: ValueType { base: BaseType::U128, array: false },
            },
            ComputeNode::Len(4),
            ComputeNode::Rent { bytes: 5, sysvar: 0 },
            ComputeNode::Binary { op: BinaryOp::Equals, left: 1, right: 2 },
            ComputeNode::MulDiv { a: 1, b: 2, divisor: 3 },
            ComputeNode::Select { condition: 1, then: 2, otherwise: 3 },
            ComputeNode::Binary { op: BinaryOp::And, left: 1, right: 2 },
            ComputeNode::Binary { op: BinaryOp::Or, left: 1, right: 2 },
            ComputeNode::Ensure { condition: 1, value: 2 },
        ];

        for node in nodes {
            assert_eq!(ComputeNodeV1::new(node).node(), Ok(node));
        }
    }

    #[test]
    fn a_node_names_only_earlier_nodes() {
        let counts = Counts {
            inputs: None,
            implementation_inputs: 0,
            outputs: None,
            accounts: 1,
            addresses: 1,
            literals: 0,
            bumps: false,
        };
        let node = ComputeNode::Binary { op: BinaryOp::Add, left: 0, right: 2 };

        assert_eq!(check_node(counts, 2, &node), Err(SpecError::BadIndex));
        assert_eq!(check_node(counts, 3, &node), Ok(()));
    }

    #[test]
    fn refuses_a_stray_payload_byte() {
        let node = ComputeNodeV1 { op: ComputeOp::Len.into(), value_type: 0, payload: [0, 1, 0, 0, 0, 0] };

        assert_eq!(node.node(), Err(SpecError::BadCode));
    }
}
