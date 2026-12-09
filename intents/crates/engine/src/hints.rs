//! Checks the account hints of `applies`: the account that a hint names is owned by the program it
//! names, and its data starts with the discriminator, holds or lacks a Token-2022 extension, or
//! holds a set `COption` address that equals an input. A hint selects the implementation, and an
//! intent that breaks it is refused before any simulation.

use sdp_intents_spec::wire::AppliesV1;
use sdp_intents_spec::{Address, AppliesKind, ValueRef, COPTION_SOME};

use crate::documents::Documents;
use crate::resolve::Addresses;
use crate::value::Context;
use crate::{Chain, EngineError};

const MAX_HINTS: usize = sdp_intents_spec::limits::APPLIES;
const KEY_LEN: usize = 32;
const OPTION_LEN: usize = COPTION_SOME.len() + KEY_LEN;

/// The hint accounts whose data the chain does not hold yet.
#[derive(Default)]
pub(crate) struct HintAccounts {
    slots: [Address; MAX_HINTS],
    len: usize,
}

impl HintAccounts {
    pub(crate) fn as_slice(&self) -> &[Address] {
        self.slots.get(..self.len).unwrap_or_default()
    }

    fn push(&mut self, address: &Address) {
        if self.as_slice().contains(address) {
            return;
        }

        if let Some(slot) = self.slots.get_mut(self.len) {
            *slot = *address;
            self.len = self.len.saturating_add(1);
        }
    }
}

impl Documents<'_> {
    /// Checks each owner hint whose account the chain holds, and returns the hint accounts that it
    /// does not hold. A hint on an account that is not resolved yet waits for a later pass.
    pub(crate) fn check_hints<C: Chain>(&self, addresses: &Addresses, chain: &C) -> Result<HintAccounts, EngineError> {
        let context = Context { documents: *self, addresses, chain, stated_build: &[] };
        let mut missing = HintAccounts::default();

        for (applies, index) in self.implementation.applies()?.iter().zip(0u8..) {
            let Some(check) = AccountCheck::of(AppliesKind::try_from(applies.kind)?) else { continue };

            let address = match context.address(ValueRef::try_from(applies.value)?) {
                Ok(address) => address,
                Err(EngineError::Unresolved { .. }) => continue,
                Err(error) => return Err(error),
            };

            match chain.account(address) {
                Some(account) if check.holds(&context, applies, account.owner, account.data)? => {}
                Some(_) => return Err(EngineError::AppliesFailed { applies: index }),
                None => missing.push(address),
            }
        }

        Ok(missing)
    }
}

/// What an account hint checks in the account's data.
#[derive(Clone, Copy)]
enum AccountCheck {
    Discriminator,
    HasExtension,
    LacksExtension,
    OptionEquals,
}

impl AccountCheck {
    fn of(kind: AppliesKind) -> Option<Self> {
        match kind {
            AppliesKind::Owner => Some(Self::Discriminator),
            AppliesKind::HasExtension => Some(Self::HasExtension),
            AppliesKind::LacksExtension => Some(Self::LacksExtension),
            AppliesKind::OptionEquals => Some(Self::OptionEquals),
            AppliesKind::InputPresent
            | AppliesKind::InputAbsent
            | AppliesKind::InputEquals
            | AppliesKind::InputNotEquals
            | AppliesKind::InputAtLeast
            | AppliesKind::InputAtMost => None,
        }
    }

    /// A Token-2022 account that does not parse holds no extension and lacks none.
    fn holds<C: Chain>(
        self,
        context: &Context<'_, C>,
        applies: &AppliesV1,
        owner: &Address,
        data: &[u8],
    ) -> Result<bool, EngineError> {
        if owner != context.static_address(applies.owner)? {
            return Ok(false);
        }

        let extension = || sdp_intents_spec::token::holds_extension(owner, data, applies.extension());

        Ok(match self {
            Self::Discriminator => {
                let length = usize::from(applies.discriminator_len);
                data.starts_with(applies.discriminator.get(..length).unwrap_or_default())
            }
            Self::HasExtension => extension() == Some(true),
            Self::LacksExtension => extension() == Some(false),
            Self::OptionEquals => option_equals(context, applies, data)?,
        })
    }
}

/// The tag is 1 and the address equals the input. An unset `COption` holds 32 zero bytes, which
/// are the System program's address, so the tag decides. An absent input equals no address.
fn option_equals<C: Chain>(context: &Context<'_, C>, applies: &AppliesV1, data: &[u8]) -> Result<bool, EngineError> {
    let check = applies.option_equals()?;
    let expected = match context.address(check.input) {
        Ok(address) => address,
        Err(EngineError::BadEncoding) => return Ok(false),
        Err(error) => return Err(error),
    };
    let start = usize::try_from(check.offset).map_err(|_| EngineError::BadEncoding)?;
    let held = start.checked_add(OPTION_LEN).and_then(|end| data.get(start..end));

    Ok(held.is_some_and(|held| held.split_at(COPTION_SOME.len()) == (&COPTION_SOME[..], &expected.0[..])))
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use crate::EngineError;

    #[test]
    fn a_mint_of_another_program_breaks_the_owner_hint() {
        let documents = Compiled::compile(SPL_TOKEN_TRANSFER, INTENT_SPL_TRANSFER);
        let mut recipe = documents.recipe().unwrap();
        let mut chain = MapChain::default();
        chain.insert(address(USDC), address(TOKEN_2022_PROGRAM), mint_data(6));

        assert!(recipe.resolve(&chain).is_err_and(|error| error == EngineError::AppliesFailed { applies: 0 }));
    }

    #[test]
    fn a_discriminator_must_start_the_data() {
        let hint = format!(r#"{{ "account": "{{inputs.mint}}", "owner": "{TOKEN_PROGRAM}" }}"#);
        let implementation = SPL_TOKEN_TRANSFER.replacen(
            &format!("\"owner\": \"{TOKEN_PROGRAM}\","),
            &format!("\"owner\": \"{TOKEN_PROGRAM}\", \"discriminator\": \"0a0b\","),
            1,
        );
        assert_ne!(implementation, SPL_TOKEN_TRANSFER, "the hint {hint} is in the implementation");

        let documents = Compiled::compile(&implementation, INTENT_SPL_TRANSFER);
        let mut chain = MapChain::default();
        chain.insert(address(USDC), address(TOKEN_PROGRAM), [&[0x0a, 0x0b][..], &mint_data(6)].concat());
        assert!(documents.recipe().unwrap().resolve(&chain).is_ok());

        chain.insert(address(USDC), address(TOKEN_PROGRAM), mint_data(6));
        let failed = documents.recipe().unwrap().resolve(&chain).err();
        assert_eq!(failed, Some(EngineError::AppliesFailed { applies: 0 }));
    }

    /// The SPL transfer, with a hint that the mint's authority, a `COption` at byte 0, is `to`.
    fn authority_documents(to: &str) -> Compiled {
        let owner = format!("\"owner\": \"{TOKEN_PROGRAM}\",\n      \"message\"");
        let hinted = format!(
            "\"owner\": \"{TOKEN_PROGRAM}\", \"offset\": \"0\", \"optionEquals\": \"{{inputs.to}}\",\n      \"message\""
        );
        let implementation = replace_once(&replace_once(SPL_TOKEN_TRANSFER, &owner, &hinted), "@1.8", "@1.14");
        let intent = match to == TO {
            true => INTENT_SPL_TRANSFER.to_owned(),
            false => replace_once(INTENT_SPL_TRANSFER, TO, to),
        };

        Compiled::compile(&implementation, &intent)
    }

    /// Replaces the one occurrence of `from`, so that a test never runs on an edit that did not happen.
    fn replace_once(text: &str, from: &str, to: &str) -> String {
        assert_eq!(text.matches(from).count(), 1, "`{from}` must occur once");

        text.replacen(from, to, 1)
    }

    fn mint_with_authority(tag: u8, authority: [u8; 32]) -> Vec<u8> {
        let mut data = mint_data(6);
        data[..4].copy_from_slice(&[tag, 0, 0, 0]);
        data[4..36].copy_from_slice(&authority);

        data
    }

    fn authority_holds(documents: &Compiled, owner: &str, data: Vec<u8>) -> bool {
        let mut chain = MapChain::default();
        chain.insert(address(USDC), address(owner), data);

        match documents.recipe().unwrap().resolve(&chain) {
            Ok(_) => true,
            Err(error) => {
                assert_eq!(error, EngineError::AppliesFailed { applies: 0 });
                false
            }
        }
    }

    #[test]
    fn an_option_hint_holds_only_for_a_set_option_of_the_input() {
        let documents = authority_documents(TO);
        assert!(authority_holds(&documents, TOKEN_PROGRAM, mint_with_authority(1, address(TO).0)));
        assert!(!authority_holds(&documents, TOKEN_PROGRAM, mint_with_authority(1, address(FROM).0)));
        assert!(!authority_holds(&documents, TOKEN_2022_PROGRAM, mint_with_authority(1, address(TO).0)));
        assert!(!authority_holds(&documents, TOKEN_PROGRAM, mint_with_authority(1, address(TO).0)[..20].to_vec()));
    }

    /// An unset authority holds 32 zero bytes, which are the System program's address. The tag is 0,
    /// so the hint does not hold for an input of that address.
    #[test]
    fn an_unset_option_never_equals_the_zero_address() {
        let documents = authority_documents("11111111111111111111111111111111");

        assert!(!authority_holds(&documents, TOKEN_PROGRAM, mint_with_authority(0, [0; 32])));
        assert!(authority_holds(&documents, TOKEN_PROGRAM, mint_with_authority(1, [0; 32])));
    }
}
