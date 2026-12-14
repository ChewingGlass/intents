//! Checks the account hints of `applies`: the account that a hint names is owned by the program it
//! names, and its data starts with the discriminator, or holds or lacks a Token-2022 extension. A
//! hint selects the implementation, and an intent that breaks it is refused before any simulation.

use sdp_intents_spec::wire::AppliesV1;
use sdp_intents_spec::{Address, AppliesKind, ValueRef};

use crate::documents::Documents;
use crate::resolve::Addresses;
use crate::value::Context;
use crate::{Chain, EngineError};

const MAX_HINTS: usize = sdp_intents_spec::limits::APPLIES;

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
        let context = Context::new(*self, addresses, chain);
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
}

impl AccountCheck {
    fn of(kind: AppliesKind) -> Option<Self> {
        match kind {
            AppliesKind::Owner => Some(Self::Discriminator),
            AppliesKind::HasExtension => Some(Self::HasExtension),
            AppliesKind::LacksExtension => Some(Self::LacksExtension),
            AppliesKind::InputPresent
            | AppliesKind::InputAbsent
            | AppliesKind::InputEquals
            | AppliesKind::InputNotEquals
            | AppliesKind::InputAtLeast => None,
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
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use crate::EngineError;

    const VECTOR_WITHDRAW: &str =
        include_str!("../../../definitions/chewing.glass/implementations/vector/account/withdraw.json");
    const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
    const VECTOR_PROGRAM: &str = "vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV";

    /// The ids of the SOL transfer implementations that apply to a send from an account of `owner`.
    fn sol_send_implementations(owner: &str) -> Vec<&'static str> {
        let mut chain = MapChain::default();
        chain.insert(address(FROM), address(owner), Vec::new());

        [
            ("chewing.glass/system.token.transfer", SYSTEM_TRANSFER, INTENT_SYSTEM_TRANSFER.to_owned()),
            (
                "chewing.glass/vector.account.withdraw",
                VECTOR_WITHDRAW,
                INTENT_SYSTEM_TRANSFER.replace("system.token.transfer@", "vector.account.withdraw@"),
            ),
        ]
        .into_iter()
        .filter(|(_, implementation, intent)| {
            let documents = Compiled::compile(implementation, intent);

            documents.recipe().unwrap().resolve(&chain).is_ok()
        })
        .map(|(id, _, _)| id)
        .collect()
    }

    #[test]
    fn a_sol_send_from_a_system_wallet_applies_to_the_system_transfer_only() {
        assert_eq!(sol_send_implementations(SYSTEM_PROGRAM), ["chewing.glass/system.token.transfer"]);
    }

    #[test]
    fn a_sol_send_from_a_vector_account_applies_to_the_withdrawal() {
        let applying = sol_send_implementations(VECTOR_PROGRAM);

        assert!(applying.contains(&"chewing.glass/vector.account.withdraw"), "{applying:?}");
    }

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
}
