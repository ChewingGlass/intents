//! A static read's computed outputs as the expressions that JSON writes (`DESIGN.md`, 4.20). A node
//! that several nodes share is written at each place, and the compiler shares it again.

use intents_spec::wire::ComputeNodes;
use intents_spec::Index;
use intents_spec::{BaseType, BinaryNode, BinaryOp, ComputeNode, Implementation, Interface, SpecError, ValueRef};
use serde_json::Value;

use super::implementation::{account_names, Document};
use super::json::object;
use super::names::{AddressTable, Names};
use super::{DecompileError, Organizations};
use crate::encoding::ADDRESS_TEXT_LENGTHS;
use crate::implementation::BINARY_OPS;
use crate::reader::name_of;

/// The deepest expression that JSON writes. A node names only earlier nodes, so a tree is never
/// deeper than the nodes.
const MAX_DEPTH: usize = 64;

/// Computed node `node` of an implementation as the JSON that compiles to it, such as the condition
/// of an `ensure` that failed.
pub fn decompile_expression(
    implementation: &[u8],
    interface: &[u8],
    node: Index<ComputeNodes>,
) -> Result<Value, DecompileError> {
    let view = Implementation::parse(implementation)?;
    let interface = Interface::parse(interface)?;
    let names =
        Names::new(&interface, account_names(&view)?, AddressTable::Implementation(view.implementation_addresses()?))?
            .with_implementation(&view)?;
    let organizations = Organizations::new();

    Document { view, names: &names, organizations: &organizations }.expression(node)
}

impl Document<'_, '_> {
    pub(super) fn expression(&self, node: Index<ComputeNodes>) -> Result<Value, DecompileError> {
        self.expression_at(node, 0)
    }

    fn expression_at(&self, node: Index<ComputeNodes>, depth: usize) -> Result<Value, DecompileError> {
        if depth > MAX_DEPTH {
            return Err(SpecError::BadIndex.into());
        }

        let entry = self.view.compute_nodes()?.get(usize::from(node)).ok_or(SpecError::BadIndex)?.node()?;
        let next = depth.saturating_add(1);
        let operands = |nodes: &[Index<ComputeNodes>]| -> Result<Value, DecompileError> {
            nodes.iter().map(|node| self.expression_at(*node, next)).collect::<Result<Vec<_>, _>>().map(Value::Array)
        };

        if let Some(BinaryNode { op, left, right }) = entry.as_binary() {
            return Ok(match op {
                BinaryOp::Add | BinaryOp::And | BinaryOp::Or => {
                    object([(binary_key(op)?, operands(&self.chain_operands(op, left, right)?)?)])
                }
                BinaryOp::Sub | BinaryOp::Equals => object([(binary_key(op)?, operands(&[left, right])?)]),
            });
        }

        Ok(match entry {
            ComputeNode::Value { value, .. } => match value {
                ValueRef::ImplementationLiteral(literal) => self.integer_literal(literal)?,
                ValueRef::ImplementationAddress(address) => Value::from(self.names.address(address)?),
                ValueRef::None(_)
                | ValueRef::Literal(_)
                | ValueRef::Address(_)
                | ValueRef::Input(_)
                | ValueRef::Output(_)
                | ValueRef::Payer(_)
                | ValueRef::Account(_)
                | ValueRef::Bumps(_)
                | ValueRef::ImplementationInput(_)
                | ValueRef::NestedCall(_) => Value::from(self.names.reference(value)?),
            },
            ComputeNode::Field { account, owner, offset, value_type } => object([(
                field_key(value_type.base)?,
                object([
                    ("account", Value::from(self.names.account_reference(account)?)),
                    ("owner", Value::from(self.names.address(owner)?)),
                    ("offset", Value::from(offset.get().to_string())),
                ]),
            )]),
            ComputeNode::Exists { account, .. } => {
                object([("exists", Value::from(self.names.account_reference(account)?))])
            }
            ComputeNode::Lamports { account, .. } => {
                object([("lamports", Value::from(self.names.account_reference(account)?))])
            }
            ComputeNode::Len { value, .. } => object([("len", self.expression_at(value, next)?)]),
            ComputeNode::Rent { bytes, sysvar, .. } => object([(
                "rent",
                object([
                    ("bytes", self.expression_at(bytes, next)?),
                    ("sysvar", Value::from(self.names.account_reference(sysvar)?)),
                ]),
            )]),
            ComputeNode::MulDiv { a, b, divisor, .. } => object([("mulDiv", operands(&[a, b, divisor])?)]),
            ComputeNode::Select { condition, then, otherwise, .. } => {
                object([("select", operands(&[condition, then, otherwise])?)])
            }
            ComputeNode::Ensure { condition, value, .. } => object([("ensure", operands(&[condition, value])?)]),
            ComputeNode::Add { .. }
            | ComputeNode::Sub { .. }
            | ComputeNode::Equals { .. }
            | ComputeNode::And { .. }
            | ComputeNode::Or { .. } => return Err(SpecError::BadCode.into()),
        })
    }

    /// The operands of a sum, an `and` or an `or`, with a left operand of the same
    /// operation spread into them, as `{ "add": [a, b, c] }` writes `a + b + c`.
    fn chain_operands(
        &self,
        op: BinaryOp,
        left: Index<ComputeNodes>,
        right: Index<ComputeNodes>,
    ) -> Result<Vec<Index<ComputeNodes>>, DecompileError> {
        let nodes = self.view.compute_nodes()?;
        let mut operands = vec![right];
        let mut next = left;

        while operands.len() <= MAX_DEPTH {
            let node = nodes.get(usize::from(next)).ok_or(SpecError::BadIndex)?.node()?;

            match node.as_binary() {
                Some(inner) if inner.op == op => {
                    operands.push(inner.right);
                    next = inner.left;
                }
                Some(_) | None => break,
            }
        }

        operands.push(next);
        operands.reverse();

        Ok(operands)
    }

    fn integer_literal(
        &self,
        index: intents_spec::Index<intents_spec::wire::ImplementationLiterals>,
    ) -> Result<Value, DecompileError> {
        let literal = self.view.entry(index)?;
        let bytes: [u8; 16] = self.view.text(literal.bytes)?.try_into().map_err(|_| SpecError::BadCode)?;

        let text = u128::from_le_bytes(bytes).to_string();

        if ADDRESS_TEXT_LENGTHS.contains(&text.len()) {
            return Err(DecompileError::Unrepresentable("an integer literal of an address's length"));
        }

        Ok(Value::from(text))
    }
}

fn field_key(base: BaseType) -> Result<&'static str, DecompileError> {
    crate::value_type::field_types()
        .find(|(_, known)| *known == base)
        .map(|(name, _)| name)
        .ok_or(DecompileError::Unrepresentable("a field of this type"))
}

fn binary_key(op: BinaryOp) -> Result<&'static str, DecompileError> {
    name_of(&BINARY_OPS, &op).ok_or(DecompileError::Unrepresentable("an operation that has no name"))
}
