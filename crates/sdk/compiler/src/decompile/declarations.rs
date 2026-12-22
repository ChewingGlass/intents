//! An implementation's funder slots and account kinds, as `funderSlots` and `accountKinds`,
//! its stated signers, as `statedSigners`, and its stored message, as `storedMessage`.

use intents_spec::AddressSource;
use intents_spec::{AccountKindV1, FunderSlotV1};
use serde_json::Value;

use super::implementation::Document;
use super::json::{hex, non_empty, object, sparse_object, utf8};
use super::DecompileError;

impl Document<'_, '_> {
    pub(super) fn funder_slots(&self) -> Result<Option<Value>, DecompileError> {
        let slots = self.view.funder_slots()?.iter().map(|slot| self.funder_slot(slot));

        Ok(non_empty(slots.collect::<Result<_, _>>()?))
    }

    pub(super) fn account_kinds(&self) -> Result<Option<Value>, DecompileError> {
        let kinds = self.view.account_kinds()?.iter().map(|kind| self.account_kind(kind));

        Ok(non_empty(kinds.collect::<Result<_, _>>()?))
    }

    pub(super) fn stated_signers(&self) -> Result<Option<Value>, DecompileError> {
        let Some(signers) = self.view.stated_signers()? else { return Ok(None) };
        let pda = self.address_source(AddressSource::pda(signers.program, signers.seeds))?;
        let pda = pda.get("pda").cloned().unwrap_or(Value::Null);

        Ok(Some(object([("pda", pda), ("first", Value::from(signers.first_signer_seed.to_string()))])))
    }

    pub(super) fn stored_message(&self) -> Result<Option<Value>, DecompileError> {
        let Some(message) = self.view.stored_message()? else { return Ok(None) };

        Ok(Some(object([
            ("program", Value::from(self.names.value(message.program)?)),
            ("dataPrefix", Value::from(hex(message.data_prefix))),
            ("offset", Value::from(message.offset.to_string())),
        ])))
    }

    fn funder_slot(&self, slot: &FunderSlotV1) -> Result<Value, DecompileError> {
        let data_prefix = self.view.text(slot.data_prefix)?;

        Ok(sparse_object([
            ("program", Some(Value::from(self.names.value(slot.program.get()?)?))),
            ("dataPrefix", (!data_prefix.is_empty()).then(|| Value::from(hex(data_prefix)))),
            ("account", Some(Value::from(u8::from(slot.account).to_string()))),
            ("prefund", prefund(slot.prefund_lamports.get())),
        ]))
    }

    fn account_kind(&self, kind: &AccountKindV1) -> Result<Value, DecompileError> {
        let discriminator = self.view.text(kind.discriminator)?;
        let data_len = kind.data_len.get();
        let authorities = self.view.kind_authorities(kind)?.iter().map(|authority| {
            let tag = self.view.text(authority.tag)?;

            Ok(sparse_object([
                ("offset", Some(Value::from(authority.offset.get().to_string()))),
                ("tag", (!tag.is_empty()).then(|| Value::from(hex(tag)))),
            ]))
        });

        Ok(sparse_object([
            ("name", Some(Value::from(utf8(self.view.text(kind.name)?)?))),
            ("owner", Some(Value::from(self.names.value(kind.owner.get()?)?))),
            ("discriminator", (!discriminator.is_empty()).then(|| Value::from(hex(discriminator)))),
            ("dataLength", (data_len != 0).then(|| Value::from(data_len.to_string()))),
            ("authorities", Some(Value::Array(authorities.collect::<Result<_, DecompileError>>()?))),
        ]))
    }
}

fn prefund(max_lamports: u64) -> Option<Value> {
    (max_lamports > 0).then(|| object([("maxLamports", Value::from(max_lamports.to_string()))]))
}
