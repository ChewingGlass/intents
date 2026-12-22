//! What the implementation declares about the programs that its span calls (`DESIGN.md`
//! 4.5). Each funder slot is `{ "program", "dataPrefix", "account", "prefund": { "maxLamports" } }`,
//! and each account kind is `{ "name", "owner", "discriminator", "dataLength", "authorities": [{
//! "offset", "tag" }] }`. A program or an owner is an address or `{accounts.<name>}`. Bytes are hex,
//! and integers are strings.
//!
//! `statedSigners` is `{ "pda": { "program", "seeds" }, "first": "0" }`. Each signer input
//! of the stated intent other than the stated payer is the program address of the seeds and one more
//! byte, `first` plus the input's place among those inputs.
//!
//! `storedMessage` is `{ "program", "dataPrefix", "offset" }`. Each instruction of the program with
//! the prefix stores a message, whose `u32` length is at the offset in the data.

use intents_spec::wire::{PodU16, PodU64};
use intents_spec::{
    key_fits_after_tag, kind_name_fits, AddressSource, BaseType, Interface, Place, ValueRef, MAX_KIND_NAME_BYTES,
    MAX_MATCH_BYTES, MAX_TAG_BYTES,
};
use intents_spec::{
    AccountKindV1, AccountPosition, AccountV1, AuthorityV1, FunderSlotV1, StatedSignersV1, StoredMessageV1,
};

use super::accounts::{read_integer, Table};
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::hex;
use crate::envelope::reported;
use crate::reader::Node;

impl Build<'_, '_> {
    /// Reads the funder slots after the recipe, so that a program can name any account.
    pub(super) fn read_funder_slots(&mut self, node: &Node<'_>) {
        let Some(nodes) = node.array(self.sink) else { return };

        nodes.iter().for_each(|slot| self.read_funder_slot(slot));
    }

    pub(super) fn read_account_kinds(&mut self, node: &Node<'_>) {
        let Some(nodes) = node.array(self.sink) else { return };

        nodes.iter().for_each(|kind| self.read_account_kind(kind));
    }

    /// Whether the implementation declares anything.
    pub(super) fn declares(&self) -> bool {
        !(self.funder_slots.is_empty() && self.account_kinds.is_empty())
    }

    /// A read and remote outputs build no instructions, so they declare nothing.
    pub(super) fn check_declarations_build(&mut self, recipe: Option<&super::recipe::Recipe>, pointer: &str) {
        let builds_nothing = recipe.is_some_and(|recipe| !recipe.kind.builds_instructions());

        if builds_nothing && self.declares() {
            self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    pointer,
                    "this recipe builds no instructions, so it declares nothing",
                )
                .help("declare `funderSlots` and `accountKinds` in the implementation of the step that builds"),
            );
        }
    }

    /// Reads the stated signers after the recipe, so that a seed can name any account. The interface
    /// states an intent input, and an account of the recipe pays for it.
    pub(super) fn read_stated_signers(&mut self, node: &Node<'_>, interface: &[u8]) {
        let Some(mut object) = node.object(self.sink) else { return };
        let pda = object.required("pda", self.sink);
        let first = object.required("first", self.sink).and_then(|first| read_integer::<u8>(&first, self.sink));
        object.finish(self.sink);

        let visible = self.accounts.len();
        let source = pda.as_ref().and_then(|pda| self.read_pda(pda, visible, Table::Static));
        let states = Interface::parse(interface).is_ok_and(|interface| {
            interface.inputs().is_ok_and(|inputs| {
                inputs.iter().any(|input| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent))
            })
        });

        let finding = match (states, self.accounts.iter().any(AccountV1::stated_payer)) {
            (false, _) => Some("the interface states no `intent` input, so the implementation has no stated signers"),
            (true, false) => Some("no account of the recipe is the `statedPayer`, which the stated signers leave out"),
            (true, true) => None,
        };

        if let Some(finding) = finding {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
            return;
        }

        let Some(AddressSource::Pda { program, seeds, .. }) = source else { return };

        if !Place::Program.allows(program) {
            let pointer = pda.map_or_else(|| node.pointer.clone(), |pda| pda.pointer);
            self.sink.push(Diagnostic::new(Code::InvalidValue, &pointer, "a program is an address or an account"));
            return;
        }

        if let Some(first) = first {
            self.stated_signers = Some(StatedSignersV1 { program: program.into(), seeds, first_signer_seed: first });
        }
    }

    pub(super) fn read_stored_message(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };
        let program = object.required("program", self.sink).and_then(|program| self.read_declared_program(&program));
        let data_prefix =
            object.required("dataPrefix", self.sink).and_then(|prefix| self.read_match_bytes(&prefix, MAX_MATCH_BYTES));
        let offset = object.required("offset", self.sink).and_then(|offset| read_integer::<u8>(&offset, self.sink));
        object.finish(self.sink);

        if let (Some(program), Some(data_prefix), Some(offset)) = (program, data_prefix, offset) {
            let data_prefix = self.pool.add(&data_prefix);
            self.stored_message = Some(StoredMessageV1 { program: program.into(), data_prefix, offset });
        }
    }

    fn read_funder_slot(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };

        let program = object.required("program", self.sink).and_then(|program| self.read_declared_program(&program));
        let data_prefix = object.field("dataPrefix").map(|prefix| self.read_match_bytes(&prefix, MAX_MATCH_BYTES));
        let account = object
            .required("account", self.sink)
            .and_then(|account| read_integer::<u8>(&account, self.sink).map(AccountPosition::new));
        let prefund = object.field("prefund").map(|prefund| self.read_prefund(&prefund));
        object.finish(self.sink);

        let data_prefix = match data_prefix {
            Some(prefix) => prefix,
            None => Some(Vec::new()),
        };

        if let (Some(program), Some(data_prefix), Some(account), Some(prefund_lamports)) =
            (program, data_prefix, account, prefund.unwrap_or(Some(0)))
        {
            let data_prefix = self.pool.add(&data_prefix);
            let prefund_lamports = PodU64::new(prefund_lamports);
            self.funder_slots.push(FunderSlotV1 { program: program.into(), account, data_prefix, prefund_lamports });
        }
    }

    /// `{ "maxLamports" }`: the most lamports that the slot's instruction puts above the rent-exempt
    /// minimums of the accounts that it funds.
    fn read_prefund(&mut self, node: &Node<'_>) -> Option<u64> {
        let mut object = node.object(self.sink)?;
        let max = object.required("maxLamports", self.sink).and_then(|max| read_integer::<u64>(&max, self.sink));
        object.finish(self.sink);

        max
    }

    fn read_account_kind(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };

        let name = object.required("name", self.sink).and_then(|name| self.read_kind_name(&name));
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_declared_program(&owner));
        let discriminator = object.field("discriminator").map(|bytes| self.read_match_bytes(&bytes, MAX_MATCH_BYTES));
        let data_len = object.field("dataLength").map(|length| read_integer::<u16>(&length, self.sink));
        let first = self.authorities.len();
        object.required("authorities", self.sink).and_then(|nodes| nodes.array(self.sink)).inspect(|nodes| {
            nodes.iter().for_each(|authority| self.read_authority(authority));
        });
        let authorities_node = object.pointer().to_owned();
        object.finish(self.sink);

        let discriminator = discriminator.unwrap_or(Some(Vec::new()));
        let data_len = data_len.unwrap_or(Some(0));
        let authorities = self.range(first, self.authorities.len(), "authorities");

        if authorities.is_some_and(|range| range.count() == 0) {
            self.sink.push(
                Diagnostic::new(
                    Code::MissingKey,
                    &format!("{authorities_node}/authorities"),
                    "a kind names an authority",
                )
                .help("name each key that rule 3 keeps, such as `{ \"offset\": \"40\" }`"),
            );
        }

        if let (Some(name), Some(owner), Some(discriminator), Some(data_len), Some(authorities)) =
            (name, owner, discriminator, data_len, authorities)
        {
            let name = self.pool.add(name.as_bytes());
            let discriminator = self.pool.add(&discriminator);
            let data_len = PodU16::new(data_len);
            self.account_kinds.push(AccountKindV1 { name, owner: owner.into(), discriminator, data_len, authorities });
        }
    }

    fn read_authority(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };

        let offset = object.required("offset", self.sink).and_then(|offset| read_integer::<u16>(&offset, self.sink));
        let tag = object.field("tag").map(|tag| self.read_match_bytes(&tag, MAX_TAG_BYTES));
        object.finish(self.sink);

        let tag = tag.unwrap_or(Some(Vec::new()));
        let (Some(offset), Some(tag)) = (offset, tag) else { return };
        if !key_fits_after_tag(offset, tag.len()) {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "the key does not fit after its tag")
                    .help("the tag ends at the key's offset, and the key's 32 bytes end before byte 65,536"),
            );
            return;
        }

        let tag = self.pool.add(&tag);
        self.authorities.push(AuthorityV1 { offset: PodU16::new(offset), tag });
    }

    /// An address, or an account of the implementation.
    fn read_declared_program(&mut self, node: &Node<'_>) -> Option<ValueRef> {
        let value = self.read_value(node, self.accounts.len(), Table::Static)?;

        if !Place::Program.allows(value) {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "a program is an address or an account")
                    .help("write the program's address, or name an account, such as `{accounts.program}`"),
            );
            return None;
        }

        Some(value)
    }

    fn read_match_bytes(&mut self, node: &Node<'_>, max: usize) -> Option<Vec<u8>> {
        let text = node.str(self.sink)?;
        let bytes = reported(hex(text), node, self.sink)?;

        if bytes.len() > max {
            self.sink.push(Diagnostic::new(
                Code::LimitExceeded,
                &node.pointer,
                format!("this holds {} bytes, and the limit is {max}", bytes.len()),
            ));
            return None;
        }

        Some(bytes)
    }

    /// A signer reads the name in a guarantee, so it is a short literal.
    fn read_kind_name<'n>(&mut self, node: &Node<'n>) -> Option<&'n str> {
        let name = node.str(self.sink)?;

        if !kind_name_fits(name.as_bytes()) {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "a kind's name is printable text")
                    .help(format!("write at most {MAX_KIND_NAME_BYTES} characters with no `|`, `{{` or `}}`")),
            );
            return None;
        }

        Some(name)
    }
}
