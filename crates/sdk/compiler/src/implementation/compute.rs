//! A static read's computed outputs (`DESIGN.md`, 4.20). Each expression compiles to nodes in post
//! order, and a node that equals an earlier one reuses it, so a decompiled tree compiles to the same
//! bytes.
//!
//! | JSON | Node |
//! | :-- | :-- |
//! | `"{inputs.amount}"`, `"{accounts.pool}"`, `"10000"`, a base58 address | A value |
//! | `{ "u64": { "account", "owner", "offset" } }`, also `u8` to `u128` and `address` | A field |
//! | `{ "exists": "{accounts.tokenAccount}" }` | `1` when the account exists, else `0` |
//! | `{ "lamports": "{accounts.stakeAccount}" }` | The account's lamports, or `0` when it does not exist |
//! | `{ "len": "{inputs.name}" }` | A string's length |
//! | `{ "rent": { "bytes": e, "sysvar": "{accounts.rent}" } }` | A rent-exempt minimum |
//! | `{ "add": [e, …] }` | A sum, left to right |
//! | `{ "and": [e, …] }`, `{ "or": [e, …] }` | `1` or `0`, left to right |
//! | `{ "sub" \| "equals": [a, b] }` | One operation |
//! | `{ "mulDiv": [a, b, c] }` | `a * b / c`, rounded down |
//! | `{ "select": [condition, then, otherwise] }` | `then` when the condition is not zero |
//! | `{ "ensure": [condition, value] }` | `value` when the condition is not zero, else the read fails |
//!
//! A product is `{ "mulDiv": [a, b, "1"] }`, and a quotient is `{ "mulDiv": [a, "1", b] }`. A field
//! of an account that does not exist fails the read, unless a `select` over `exists` skips it.
//!
//! A literal of 32 to 44 characters is an address, also when every character is a digit, such as
//! the System program. A shorter literal is a decimal integer.

use intents_spec::{ComputeNodeV1, LiteralV1};

use intents_spec::wire::ComputeNodes;
use intents_spec::{BaseType, BinaryNode, BinaryOp, ComputeNode, Index, ValueRef, ValueType};

use super::accounts::read_integer;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::{address, ADDRESS_TEXT_LENGTHS};
use crate::reader::Node;
use crate::reference::{parse_value, ValueText};
use crate::scope::{Allowed, Names};

const U128: ValueType = ValueType { base: BaseType::U128, array: false };

/// What a literal in an expression is. An integer keeps its text, which `integer_literal` reads.
enum ExpressionLiteral {
    Integer,
    Address([u8; 32]),
}

fn expression_literal(text: &str, pointer: &str) -> Result<ExpressionLiteral, Diagnostic> {
    if ADDRESS_TEXT_LENGTHS.contains(&text.len()) {
        return address(text).map(ExpressionLiteral::Address).map_err(|reason| {
            Diagnostic::new(
                Code::InvalidValue,
                pointer,
                format!("{reason}. A literal of 32 to 44 characters is an address"),
            )
            .help("write the address in base58, or an integer of at most 31 digits")
        });
    }

    match text.parse::<u128>() {
        Ok(_) => Ok(ExpressionLiteral::Integer),
        Err(_) => Err(Diagnostic::new(
            Code::InvalidValue,
            pointer,
            format!("`{text}` is not a u128, and an address has 32 to 44 characters"),
        )),
    }
}

impl Build<'_, '_> {
    /// The node of one computed output.
    pub(super) fn read_expression(&mut self, node: &Node<'_>) -> Option<Index<ComputeNodes>> {
        if let Some(text) = node.value.as_str() {
            return self.expression_value(node, text);
        }

        if node.value.is_number() {
            let text = node.value.to_string();
            return self.integer_literal(node, &text);
        }

        let mut object = node.object(self.sink)?;
        let Some(key) = object.only_key_except("") else {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "an expression names one operation"));
            return None;
        };
        let operand = object.field(key)?;
        object.finish(self.sink);

        self.expression(key, &operand, &node.pointer)
    }

    fn expression(&mut self, key: &str, operand: &Node<'_>, pointer: &str) -> Option<Index<ComputeNodes>> {
        if let Some((_, base)) = crate::value_type::field_types().find(|(name, _)| *name == key) {
            return self.field(operand, ValueType { base, array: false });
        }

        let binary = |op| {
            move |operands: &[Index<ComputeNodes>]| match operands {
                [left, right] => Some(ComputeNode::binary(BinaryNode { op, left: *left, right: *right })),
                _ => None,
            }
        };

        match key {
            "exists" => {
                let account = self.read_account_index(operand, self.accounts.len())?;
                self.node(ComputeNode::exists(account), pointer)
            }
            "lamports" => {
                let account = self.read_account_index(operand, self.accounts.len())?;
                self.node(ComputeNode::lamports(account), pointer)
            }
            "len" => {
                let value = self.read_expression(operand)?;
                self.node(ComputeNode::len(value), pointer)
            }
            "rent" => self.rent(operand, pointer),
            "add" => self.chain(operand, BinaryOp::Add, pointer),
            "and" => self.chain(operand, BinaryOp::And, pointer),
            "or" => self.chain(operand, BinaryOp::Or, pointer),
            "sub" => self.operation(operand, 2, binary(BinaryOp::Sub), pointer),
            "equals" => self.operation(operand, 2, binary(BinaryOp::Equals), pointer),
            "mulDiv" => self.operation(
                operand,
                3,
                |operands| match operands {
                    [a, b, divisor] => Some(ComputeNode::mul_div(*a, *b, *divisor)),
                    _ => None,
                },
                pointer,
            ),
            "select" => self.operation(
                operand,
                3,
                |operands| match operands {
                    [condition, then, otherwise] => Some(ComputeNode::select(*condition, *then, *otherwise)),
                    _ => None,
                },
                pointer,
            ),
            "ensure" => self.operation(
                operand,
                2,
                |operands| match operands {
                    [condition, value] => Some(ComputeNode::ensure(*condition, *value)),
                    _ => None,
                },
                pointer,
            ),
            other => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, pointer, format!("`{other}` is not an operation")).help(
                        "the operations are u8 to u128, address, exists, lamports, len, rent, add, sub, \
                             mulDiv, equals, and, or, select and ensure",
                    ),
                );
                None
            }
        }
    }

    /// An operation of exactly `count` operands.
    fn operation(
        &mut self,
        operand: &Node<'_>,
        count: usize,
        make: impl Fn(&[Index<ComputeNodes>]) -> Option<ComputeNode>,
        pointer: &str,
    ) -> Option<Index<ComputeNodes>> {
        let operands = self.operands(operand)?;
        let Some(node) = make(&operands) else {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                pointer,
                format!("the operation takes {count} operands"),
            ));
            return None;
        };

        self.node(node, pointer)
    }

    /// A sum, an `and` or an `or` of two or more operands, left to right.
    fn chain(&mut self, operand: &Node<'_>, op: BinaryOp, pointer: &str) -> Option<Index<ComputeNodes>> {
        let operands = self.operands(operand)?;
        let [first, rest @ ..] = operands.as_slice() else { return None };

        if rest.is_empty() {
            self.sink.push(Diagnostic::new(Code::InvalidValue, pointer, "the operation takes two or more operands"));
            return None;
        }

        rest.iter().try_fold(*first, |left, right| {
            self.node(ComputeNode::binary(BinaryNode { op, left, right: *right }), pointer)
        })
    }

    fn operands(&mut self, operand: &Node<'_>) -> Option<Vec<Index<ComputeNodes>>> {
        let items = operand.array(self.sink)?;
        let compiled: Vec<Option<Index<ComputeNodes>>> = items.iter().map(|item| self.read_expression(item)).collect();

        compiled.into_iter().collect()
    }

    /// `{ "account": "{accounts.pool}", "owner": "…", "offset": "65" }`.
    fn field(&mut self, operand: &Node<'_>, value_type: ValueType) -> Option<Index<ComputeNodes>> {
        let mut object = operand.object(self.sink)?;
        let visible = self.accounts.len();
        let account = object.required("account", self.sink).and_then(|node| self.read_account_index(&node, visible));
        let owner = object.required("owner", self.sink).and_then(|node| self.read_literal_address(&node));
        let offset = object.required("offset", self.sink).and_then(|node| read_integer::<u32>(&node, self.sink));
        object.finish(self.sink);

        let node = ComputeNode::field(account?, owner?, offset?, value_type);
        self.node(node, &operand.pointer)
    }

    /// `{ "bytes": e, "sysvar": "{accounts.rent}" }`.
    fn rent(&mut self, operand: &Node<'_>, pointer: &str) -> Option<Index<ComputeNodes>> {
        let mut object = operand.object(self.sink)?;
        let visible = self.accounts.len();
        let bytes = object.required("bytes", self.sink).and_then(|node| self.read_expression(&node));
        let sysvar = object.required("sysvar", self.sink).and_then(|node| self.read_account_index(&node, visible));
        object.finish(self.sink);

        self.node(ComputeNode::rent(bytes?, sysvar?), pointer)
    }

    /// An input or an account by reference, an integer literal, or a literal address.
    fn expression_value(&mut self, node: &Node<'_>, text: &str) -> Option<Index<ComputeNodes>> {
        let value = match parse_value(text) {
            Ok(ValueText::Reference(reference)) => {
                let names = Names::new(
                    self.schema,
                    self.account_names.get(..self.accounts.len()).unwrap_or_default(),
                    Allowed { payers: false, accounts: true, builder: false },
                );

                names.resolve(reference, &node.pointer, self.sink)?.value
            }
            Ok(ValueText::Literal(_)) => match expression_literal(text, &node.pointer) {
                Ok(ExpressionLiteral::Integer) => return self.integer_literal(node, text),
                Ok(ExpressionLiteral::Address(bytes)) => {
                    ValueRef::ImplementationAddress(Index::new(self.addresses.index(bytes.into())))
                }
                Err(diagnostic) => {
                    self.sink.push(diagnostic);
                    return None;
                }
            },
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                return None;
            }
        };

        if value.output().is_some() {
            self.sink.push(Diagnostic::new(Code::ReferenceNotAllowed, &node.pointer, "an expression reads no output"));
            return None;
        }

        self.node(ComputeNode::value(value), &node.pointer)
    }

    /// A decimal integer, as a `u128` literal. An equal literal keeps its index.
    fn integer_literal(&mut self, node: &Node<'_>, text: &str) -> Option<Index<ComputeNodes>> {
        let Ok(value) = text.parse::<u128>() else {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{text}` is not a u128")));
            return None;
        };

        let bytes = value.to_le_bytes();
        let held = self.literal_values.iter().position(|literal| *literal == Some(value));
        let index = match held {
            Some(index) => index,
            None => {
                self.literals.push(LiteralV1 { value_type: U128.into(), bytes: self.pool.add(&bytes) });
                self.literal_values.push(Some(value));
                self.literals.len().saturating_sub(1)
            }
        };
        let index = self.fit(index, "literals")?;

        self.node(ComputeNode::value(ValueRef::ImplementationLiteral(Index::new(index))), &node.pointer)
    }

    /// The node's index. A node that equals an earlier one reuses its index.
    fn node(&mut self, node: ComputeNode, pointer: &str) -> Option<Index<ComputeNodes>> {
        let entry = ComputeNodeV1::new(node);
        let index = match self.compute_nodes.iter().position(|held| *held == entry) {
            Some(index) => index,
            None => {
                self.compute_nodes.push(entry);
                self.compute_nodes.len().saturating_sub(1)
            }
        };

        let fitted = self.fit(index, "compute nodes").map(Index::new);

        if fitted.is_none() {
            self.sink.push(Diagnostic::new(Code::LimitExceeded, pointer, "the expressions hold more than 255 nodes"));
        }

        fitted
    }
}
