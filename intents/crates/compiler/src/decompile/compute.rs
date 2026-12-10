//! A static read's computed outputs as the expressions that JSON writes (`DESIGN.md`, 4.20). A node
//! that several nodes share is written at each place, and the compiler shares it again.

use serde_json::Value;

use sdp_intents_spec::{BaseType, BinaryOp, ComputeNode, Implementation, Interface, SpecError, ValueSource};

use super::implementation::{account_names, Document};
use super::json::object;
use super::names::Names;
use super::{DecompileError, Organizations};
use crate::encoding::ADDRESS_TEXT_LENGTHS;

/// The deepest expression that JSON writes. A node names only earlier nodes, so a tree is never
/// deeper than the nodes.
const MAX_DEPTH: usize = 64;

/// Computed node `node` of an implementation as the JSON that compiles to it, such as the condition
/// of an `ensure` that failed.
pub fn decompile_expression(implementation: &[u8], interface: &[u8], node: u8) -> Result<Value, DecompileError> {
    let view = Implementation::parse(implementation)?;
    let interface = Interface::parse(interface)?;
    let names = Names::new(&interface, account_names(&view)?, view.addresses()?)?.with_implementation(&view)?;
    let organizations = Organizations::new();

    Document { view, names: &names, organizations: &organizations }.expression(node)
}

impl Document<'_, '_> {
    pub(super) fn expression(&self, node: u8) -> Result<Value, DecompileError> {
        self.expression_at(node, 0)
    }

    fn expression_at(&self, node: u8, depth: usize) -> Result<Value, DecompileError> {
        if depth > MAX_DEPTH {
            return Err(SpecError::BadIndex.into());
        }

        let entry = self.view.compute_nodes()?.get(usize::from(node)).ok_or(SpecError::BadIndex)?.node()?;
        let next = depth.saturating_add(1);
        let operands = |nodes: &[u8]| -> Result<Value, DecompileError> {
            nodes.iter().map(|node| self.expression_at(*node, next)).collect::<Result<Vec<_>, _>>().map(Value::Array)
        };

        Ok(match entry {
            ComputeNode::Value(value) => match value.source {
                ValueSource::Literal => self.integer_literal(value.index)?,
                ValueSource::Address => Value::from(self.names.address(value.index)?),
                ValueSource::None
                | ValueSource::Input
                | ValueSource::Output
                | ValueSource::Payer
                | ValueSource::Account
                | ValueSource::Bumps
                | ValueSource::IntentInterface
                | ValueSource::IntentImplementation
                | ValueSource::ImplementationInput
                | ValueSource::StatedBuild => Value::from(self.names.reference(value)?),
            },
            ComputeNode::Field { account, owner, offset, value_type } => object([(
                field_key(value_type.base)?,
                object([
                    ("account", Value::from(self.names.account_reference(account)?)),
                    ("owner", Value::from(self.names.address(owner)?)),
                    ("offset", Value::from(offset.to_string())),
                ]),
            )]),
            ComputeNode::Exists(account) => object([("exists", Value::from(self.names.account_reference(account)?))]),
            ComputeNode::Len(value) => object([("len", self.expression_at(value, next)?)]),
            ComputeNode::Rent { bytes, sysvar } => object([(
                "rent",
                object([
                    ("bytes", self.expression_at(bytes, next)?),
                    ("sysvar", Value::from(self.names.account_reference(sysvar)?)),
                ]),
            )]),
            ComputeNode::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Mul | BinaryOp::And | BinaryOp::Or),
                left,
                right,
            } => object([(binary_key(op), operands(&self.chain_operands(op, left, right)?)?)]),
            ComputeNode::Binary { op, left, right } => object([(binary_key(op), operands(&[left, right])?)]),
            ComputeNode::MulDiv { a, b, divisor } => object([("mulDiv", operands(&[a, b, divisor])?)]),
            ComputeNode::Select { condition, then, otherwise } => {
                object([("select", operands(&[condition, then, otherwise])?)])
            }
            ComputeNode::Ensure { condition, value } => object([("ensure", operands(&[condition, value])?)]),
        })
    }

    /// The operands of a sum, a product, an `and` or an `or`, with a left operand of the same
    /// operation spread into them, as `{ "add": [a, b, c] }` writes `a + b + c`.
    fn chain_operands(&self, op: BinaryOp, left: u8, right: u8) -> Result<Vec<u8>, DecompileError> {
        let nodes = self.view.compute_nodes()?;
        let mut operands = vec![right];
        let mut next = left;

        while operands.len() <= MAX_DEPTH {
            match nodes.get(usize::from(next)).ok_or(SpecError::BadIndex)?.node()? {
                ComputeNode::Binary { op: inner, left, right } if inner == op => {
                    operands.push(right);
                    next = left;
                }
                ComputeNode::Value(_)
                | ComputeNode::Field { .. }
                | ComputeNode::Exists(_)
                | ComputeNode::Len(_)
                | ComputeNode::Rent { .. }
                | ComputeNode::Binary { .. }
                | ComputeNode::MulDiv { .. }
                | ComputeNode::Select { .. }
                | ComputeNode::Ensure { .. } => break,
            }
        }

        operands.push(next);
        operands.reverse();

        Ok(operands)
    }

    fn integer_literal(&self, index: u8) -> Result<Value, DecompileError> {
        let literal = self.view.literals()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let bytes: [u8; 16] = self.view.text(literal.bytes)?.try_into().map_err(|_| SpecError::BadCode)?;

        let text = u128::from_le_bytes(bytes).to_string();

        if ADDRESS_TEXT_LENGTHS.contains(&text.len()) {
            return Err(DecompileError::Unrepresentable("an integer literal of an address's length"));
        }

        Ok(Value::from(text))
    }
}

fn field_key(base: BaseType) -> Result<&'static str, DecompileError> {
    Ok(match base {
        BaseType::U8 => "u8",
        BaseType::U16 => "u16",
        BaseType::U32 => "u32",
        BaseType::U64 => "u64",
        BaseType::U128 => "u128",
        BaseType::Address => "address",
        BaseType::I8
        | BaseType::I16
        | BaseType::I32
        | BaseType::I64
        | BaseType::I128
        | BaseType::Bool
        | BaseType::Mint
        | BaseType::String
        | BaseType::Bytes
        | BaseType::Intent
        | BaseType::StatedIntent => return Err(DecompileError::Unrepresentable("a field of this type")),
    })
}

fn binary_key(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "add",
        BinaryOp::Sub => "sub",
        BinaryOp::Mul => "mul",
        BinaryOp::Div => "div",
        BinaryOp::Equals => "equals",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
    }
}
