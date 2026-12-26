//! The account table, and the address sources that its entries use.

use intents_spec::wire::{Accounts, ImplementationAddresses};
use intents_spec::{AccountRole, AccountV1, Encoding, Segment, SegmentV1};
use intents_spec::{AddressSource, BaseType, Index, ValueRef};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::envelope::reported;
use crate::reader::{Node, Sink};
use crate::reference::{parse_value, Reference, Scope, ValueText};
use crate::scope::{Allowed, Names};

/// Whether the table is a builder's accounts. A builder's accounts are readonly, never sign, and
/// never name a payer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Table {
    Static,
    Builder,
}

/// The former key of the account-bytes address source. The reader refuses it and names `read`.
const RENAMED_READ_KEY: &str = "hasOne";

fn renamed_read_key(address_pointer: &str) -> Diagnostic {
    Diagnostic::new(
        Code::UnknownKey,
        &format!("{address_pointer}/{RENAMED_READ_KEY}"),
        format!("the address source `{RENAMED_READ_KEY}` is now `read`"),
    )
    .at_key()
    .help(format!("rename `{RENAMED_READ_KEY}` to `read`. The fields `account`, `owner`, and `offset` stay."))
}

impl Build<'_, '_> {
    pub(super) fn read_accounts(&mut self, node: &Node<'_>, table: Table) {
        let Some(nodes) = node.array(self.sink) else {
            return;
        };

        nodes.iter().for_each(|account| self.read_account(account, table));
    }

    /// The accounts of a static recipe, the derived ones last. A derived address can then read
    /// each argument from an earlier account, which [`Self::prefer_account_refs`] arranges. The
    /// accounts keep their order within each group, so an account that names an earlier account
    /// still finds it earlier.
    pub(super) fn read_accounts_derived_last(&mut self, node: &Node<'_>) {
        let Some(nodes) = node.array(self.sink) else {
            return;
        };

        let (derived, constant): (Vec<_>, Vec<_>) = nodes.iter().partition(|account| derives(account));
        constant.into_iter().chain(derived).for_each(|account| self.read_account(account, Table::Static));
    }

    /// Names an earlier account in place of each argument of a derived address that the earlier
    /// account holds. A resolve then reads the argument from its table of addresses, with no
    /// lookup of an input or a constant.
    pub(super) fn prefer_account_refs(&mut self) {
        for position in 0..self.accounts.len() {
            let earlier = self.accounts.get(..position).unwrap_or_default();
            let held = |value| held_by(earlier, value);

            let address = match self.accounts.get(position).map(AccountV1::address) {
                Some(Ok(AddressSource::Ata { owner, mint, token_program })) => {
                    AddressSource::Ata { owner: held(owner), mint: held(mint), token_program: held(token_program) }
                }
                Some(Ok(AddressSource::Pda { program, seeds, .. })) => {
                    let first = usize::from(seeds.first());
                    let run = first..first.saturating_add(usize::from(seeds.count()));
                    let rewritten: Vec<_> = self
                        .seeds
                        .get(run.clone())
                        .unwrap_or_default()
                        .iter()
                        .map(|seed| held_seed(earlier, seed))
                        .collect();
                    self.seeds.splice(run, rewritten);

                    AddressSource::pda(held(program), seeds)
                }
                Some(
                    Ok(AddressSource::Value { .. } | AddressSource::Static { .. } | AddressSource::AccountBytes { .. })
                    | Err(_),
                )
                | None => continue,
            };

            if let Some(account) = self.accounts.get_mut(position) {
                account.address = address.into();
            }
        }
    }

    /// A failed entry still takes its place in the table, so that later indexes stay right.
    fn read_account(&mut self, node: &Node<'_>, table: Table) {
        let Some(mut object) = node.object(self.sink) else {
            self.push_account(String::new(), AccountV1::default());
            return;
        };

        let name_node = object.required("name", self.sink);
        let name = name_node.as_ref().and_then(|name| name.str(self.sink)).unwrap_or_default().to_owned();
        let result = object.field("result").is_some_and(|node| self.read_result(&node, table));
        // The result account is the one account of a builder's call that the builder writes.
        let writable_table = if result { Table::Static } else { table };
        let writable = self.read_flag(object.field("writable"), writable_table, Code::BuilderAccountWritable);
        let signer = self.read_flag(object.field("signer"), table, Code::BuilderAccountSigner);
        let stated_payer = object.field("statedPayer").is_some_and(|node| self.read_stated_payer(&node, table));
        let address = object.required("address", self.sink).and_then(|address| self.read_address(&address, table));
        let pointer = object.pointer().to_owned();
        object.finish(self.sink);

        if result && !writable {
            self.sink.push(
                Diagnostic::new(Code::ResultAccount, &pointer, "the result account is not `writable`")
                    .help("the builder writes its result into the account, so mark it `writable`"),
            );
        }

        if let Some(name_node) = name_node.filter(|_| self.account_names.contains(&name)) {
            self.sink.push(Diagnostic::new(
                Code::DuplicateName,
                &name_node.pointer,
                format!("the account `{name}` is already in the table"),
            ));
        }

        let account = address
            .map(|address| AccountV1::new(self.pool.add(name.as_bytes()), AccountRole::new(writable, signer), address));
        let account = account.map(|account| if stated_payer { account.with_stated_payer() } else { account });
        let account = account.map(|account| if result { account.with_result() } else { account });
        self.push_account(name, account.unwrap_or_default());
    }

    pub(super) fn push_account(&mut self, name: String, account: AccountV1) {
        self.accounts.push(account);
        self.account_names.push(name);
    }

    fn read_flag(&mut self, node: Option<Node<'_>>, table: Table, builder_code: Code) -> bool {
        let Some(node) = node else {
            return false;
        };
        let value = node.bool(self.sink).unwrap_or(false);

        if value && table == Table::Builder {
            let flag = node.pointer.rsplit('/').next().unwrap_or_default().to_owned();

            self.sink.push(
                Diagnostic::new(builder_code, &node.pointer, format!("a builder account cannot be `{flag}`")).help(
                    "a builder only reads accounts. Name the account in the instructions that the builder returns.",
                ),
            );
        }

        value
    }

    /// Only a builder's call names the account that pays for the stated intent, and only one does.
    fn read_stated_payer(&mut self, node: &Node<'_>, table: Table) -> bool {
        let value = node.bool(self.sink).unwrap_or(false);
        let earlier = self.accounts.iter().any(AccountV1::stated_payer);

        if value && (table != Table::Builder || earlier) {
            self.sink.push(
                Diagnostic::new(
                    Code::StatedPayer,
                    &node.pointer,
                    "only one account of a builder's call can be `statedPayer`",
                )
                .help("the stated payer is the account that pays for the stated intent, such as a multisig's vault."),
            );
        }

        value
    }

    /// Only a builder's call names the account that the builder writes its result into, and only one
    /// does.
    fn read_result(&mut self, node: &Node<'_>, table: Table) -> bool {
        let value = node.bool(self.sink).unwrap_or(false);
        let earlier = self.accounts.iter().any(AccountV1::result);

        if value && (table != Table::Builder || earlier) {
            self.sink.push(
                Diagnostic::new(
                    Code::ResultAccount,
                    &node.pointer,
                    "only one account of a builder's call can be `result`",
                )
                .help("the result account is the PDA `[\"result\", {payers.rent}]` of the builder program"),
            );
        }

        value
    }

    pub(super) fn read_address(&mut self, node: &Node<'_>, table: Table) -> Option<AddressSource> {
        let visible = self.accounts.len();

        if !node.is_object() {
            return match self.read_value(node, visible, table)? {
                ValueRef::ImplementationAddress(address) => Some(AddressSource::static_address(address)),
                value @ (ValueRef::None(_)
                | ValueRef::Address(_)
                | ValueRef::Input(_)
                | ValueRef::Output(_)
                | ValueRef::Payer(_)
                | ValueRef::Account(_)
                | ValueRef::Literal(_)
                | ValueRef::ImplementationLiteral(_)
                | ValueRef::Bumps(_)
                | ValueRef::ImplementationInput(_)
                | ValueRef::NestedCall(_)) => Some(AddressSource::value(value)),
            };
        }

        let mut object = node.object(self.sink)?;
        let Some(kind) = object.only_key_except("") else {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "an address object names its source")
                    .help("the sources are `pda`, `ata`, and `read`"),
            );
            return None;
        };

        let source = match kind {
            "pda" => object.required("pda", self.sink).and_then(|pda| self.read_pda(&pda, visible, table)),
            "ata" => object.required("ata", self.sink).and_then(|ata| self.read_ata(&ata, visible, table)),
            "read" => {
                object.required("read", self.sink).and_then(|read| self.read_account_bytes_address(&read, visible))
            }
            RENAMED_READ_KEY => {
                object.required(RENAMED_READ_KEY, self.sink);
                self.sink.push(renamed_read_key(&node.pointer));
                None
            }
            _ => None,
        };
        object.finish(self.sink);

        source
    }

    pub(super) fn read_pda(&mut self, node: &Node<'_>, visible: usize, table: Table) -> Option<AddressSource> {
        let mut object = node.object(self.sink)?;
        let program =
            object.required("program", self.sink).and_then(|program| self.read_value(&program, visible, table));
        let seeds = object.required("seeds", self.sink).and_then(|seeds| seeds.array(self.sink));
        object.finish(self.sink);

        let first = self.seeds.len();
        let seeds: Vec<_> = seeds?.iter().filter_map(|seed| self.read_segment(seed, visible, false)).collect();
        self.seeds.extend(seeds);

        let range = self.range(first, self.seeds.len(), &node.pointer, "seeds")?;

        Some(AddressSource::pda(program?, range))
    }

    fn read_ata(&mut self, node: &Node<'_>, visible: usize, table: Table) -> Option<AddressSource> {
        let mut object = node.object(self.sink)?;
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_value(&owner, visible, table));
        let mint = object.required("mint", self.sink).and_then(|mint| self.read_value(&mint, visible, table));
        let token_program =
            object.required("tokenProgram", self.sink).and_then(|program| self.read_value(&program, visible, table));
        object.finish(self.sink);

        Some(AddressSource::Ata { owner: owner?, mint: mint?, token_program: token_program? })
    }

    /// `{ "account": "{accounts.vault}", "owner": "…", "offset": "8" }`.
    fn read_account_bytes_address(&mut self, node: &Node<'_>, visible: usize) -> Option<AddressSource> {
        let mut object = node.object(self.sink)?;
        let account =
            object.required("account", self.sink).and_then(|account| self.read_account_index(&account, visible));
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_literal_address(&owner));
        let offset = object.required("offset", self.sink).and_then(|offset| read_integer(&offset, self.sink));
        object.finish(self.sink);

        Some(AddressSource::account_bytes(account?, owner?, offset?))
    }

    /// A reference to an address, or a literal address, which goes in the addresses table.
    pub(super) fn read_value(&mut self, node: &Node<'_>, visible: usize, table: Table) -> Option<ValueRef> {
        let text = node.str(self.sink)?;

        match reported(parse_value(text), node, self.sink)? {
            ValueText::Literal(literal) => {
                let bytes = reported(address(&literal), node, self.sink)?;

                Some(ValueRef::ImplementationAddress(Index::new(self.addresses.index(bytes.into()))))
            }
            ValueText::Reference(reference) => self.resolve_address(reference, node, visible, table),
        }
    }

    fn resolve_address(
        &mut self,
        reference: Reference<'_>,
        node: &Node<'_>,
        visible: usize,
        table: Table,
    ) -> Option<ValueRef> {
        if reference.scope == Scope::Payers && table == Table::Builder {
            self.sink.push(
                Diagnostic::new(Code::BuilderAccountPayer, &node.pointer, "a builder account cannot be a payer")
                    .help("the builder names the rent payer in its instructions with `Payer::Rent`"),
            );

            return None;
        }

        let names = Names::new(self.schema, self.account_names.get(..visible).unwrap_or_default(), Allowed::RECIPE);
        let resolved = names.resolve(reference, &node.pointer, self.sink)?;

        if !matches!(resolved.shape.value_type.base, BaseType::Address | BaseType::Mint)
            || resolved.shape.value_type.array
        {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("`{{{}.{}}}` is not an address", reference.scope.as_str(), reference.name),
            ));

            return None;
        }

        Some(resolved.value)
    }

    pub(super) fn read_account_index(&mut self, node: &Node<'_>, visible: usize) -> Option<Index<Accounts>> {
        let text = node.str(self.sink)?;

        let reference = match reported(parse_value(text), node, self.sink)? {
            ValueText::Reference(reference) if reference.scope == Scope::Accounts => reference,
            ValueText::Reference(_) | ValueText::Literal(_) => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, &node.pointer, "this must name an account")
                        .help("name an earlier account, such as `{accounts.vault}`"),
                );
                return None;
            }
        };

        let names = Names::new(self.schema, self.account_names.get(..visible).unwrap_or_default(), Allowed::ACCOUNTS);

        names.resolve(reference, &node.pointer, self.sink).and_then(|resolved| resolved.value.account())
    }

    pub(super) fn read_literal_address(&mut self, node: &Node<'_>) -> Option<Index<ImplementationAddresses>> {
        let text = node.str(self.sink)?;
        let bytes = reported(address(text), node, self.sink)?;

        Some(Index::new(self.addresses.index(bytes.into())))
    }
}

/// Reads an integer that JSON writes as a string, such as `"44"`.
pub(super) fn read_integer<T: TryFrom<u64>>(node: &Node<'_>, sink: &mut Sink) -> Option<T> {
    if node.value.is_number() {
        sink.push(
            Diagnostic::new(Code::WrongType, &node.pointer, "write integers as strings")
                .help(format!("write \"{}\"", node.value)),
        );
        return None;
    }

    let text = node.str(sink)?;
    let value = text.parse::<u64>().ok().and_then(|value| T::try_from(value).ok());

    if value.is_none() {
        sink.push(Diagnostic::new(
            Code::InvalidValue,
            &node.pointer,
            format!("`{text}` is not an integer that fits here"),
        ));
    }

    value
}

/// Whether an account's address derives from other accounts, so that it reads them first.
fn derives(account: &Node<'_>) -> bool {
    let address = account.value.get("address");
    let names_account = |text: &str| ["{accounts.", "{outputs."].iter().any(|scope| text.starts_with(scope));

    address.is_some_and(|address| address.is_object() || address.as_str().is_some_and(names_account))
}

/// `value`, or the first of `accounts` whose address is `value`.
fn held_by(accounts: &[AccountV1], value: ValueRef) -> ValueRef {
    let holds = |account: &AccountV1| match (account.address(), value) {
        (Ok(AddressSource::Value { value: held, .. }), _) => held == value,
        (Ok(AddressSource::Static { address, .. }), ValueRef::ImplementationAddress(constant)) => address == constant,
        _ => false,
    };
    let position = accounts.iter().position(holds).and_then(|position| u8::try_from(position).ok());

    position.map_or(value, |position| ValueRef::Account(Index::new(position)))
}

/// A seed that reads an address, from an earlier account that holds it.
fn held_seed(accounts: &[AccountV1], seed: &SegmentV1) -> SegmentV1 {
    match seed.decode() {
        Ok(Segment::Reference { value, encoding: Encoding::Address, .. }) => {
            SegmentV1::new(Segment::reference(held_by(accounts, value), Encoding::Address))
        }
        _ => *seed,
    }
}
