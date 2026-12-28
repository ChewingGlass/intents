//! An implementation's account kinds, as `accountKinds`, and its stated signers, as
//! `statedSigners`.

use intents_spec::AccountKindV1;
use intents_spec::AddressSource;
use serde_json::Value;

use super::implementation::Document;
use super::json::{non_empty, object, sparse_object, utf8};
use super::DecompileError;
use crate::encoding::to_hex;

impl Document<'_, '_> {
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

    fn account_kind(&self, kind: &AccountKindV1) -> Result<Value, DecompileError> {
        let discriminator = self.view.text(kind.discriminator)?;
        let data_len = kind.data_len.get();
        let authorities = self.view.kind_authorities(kind)?.iter().map(|authority| {
            let tag = self.view.text(authority.tag)?;

            Ok(sparse_object([
                ("offset", Some(Value::from(authority.offset.get().to_string()))),
                ("tag", (!tag.is_empty()).then(|| Value::from(to_hex(tag)))),
            ]))
        });

        Ok(sparse_object([
            ("name", Some(Value::from(utf8(self.view.text(kind.name)?)?))),
            ("owner", Some(Value::from(self.names.value(kind.owner.get()?)?))),
            ("discriminator", (!discriminator.is_empty()).then(|| Value::from(to_hex(discriminator)))),
            ("dataLength", (data_len != 0).then(|| Value::from(data_len.to_string()))),
            ("authorities", Some(Value::Array(authorities.collect::<Result<_, DecompileError>>()?))),
        ]))
    }
}
