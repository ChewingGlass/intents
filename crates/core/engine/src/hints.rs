//! Checks the account hints of `applies`: the account that a hint names is owned by the program it
//! names, and its data starts with the discriminator, or holds or lacks a Token-2022 extension. A
//! hint selects the implementation, and an intent that breaks it is refused before any simulation.

use intents_spec::chain::token::holds_extension;
use intents_spec::wire::{AppliesChecks, ImplementationAddresses};
use intents_spec::Discriminator;
use intents_spec::{Address, Applies, Index, ValueRef};

use crate::documents::Documents;
use crate::resolve::Addresses;
use crate::value::Context;
use crate::{Chain, EngineError};

const MAX_HINTS: usize = intents_spec::limits::APPLIES;

const _: () = assert!(MAX_HINTS <= 8, "an `AccountChecks` holds one bit for each check in a u8");

/// The indexes of the account checks of `applies_checks`, which `Documents::bind` records so that
/// `check_hints` decodes no input check.
#[derive(Clone, Copy, Default)]
pub(crate) struct AccountChecks(u8);

impl AccountChecks {
    pub(crate) fn record(&mut self, applies: Applies, index: Index<AppliesChecks>) {
        if AccountCheck::of(applies).is_some() {
            self.0 |= 1u8.checked_shl(u32::from(u8::from(index))).unwrap_or(0);
        }
    }

    fn iter(self) -> impl Iterator<Item = Index<AppliesChecks>> {
        let bits_from = move |index: &u8| self.0.checked_shr(u32::from(*index)).unwrap_or(0);

        (0u8..8)
            .take_while(move |index| bits_from(index) != 0)
            .filter(move |index| bits_from(index) & 1 == 1)
            .map(Index::new)
    }
}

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
    pub(crate) fn check_hints<C: Chain>(
        &self,
        account_checks: AccountChecks,
        addresses: &Addresses,
        chain: &C,
    ) -> Result<HintAccounts, EngineError> {
        let context = Context::new(self, addresses, chain);
        let mut missing = HintAccounts::default();

        for index in account_checks.iter() {
            let stored = self
                .implementation
                .applies_checks()?
                .get(usize::from(index))
                .ok_or(EngineError::AppliesFailed { applies: index })?;
            let Some(check) = AccountCheck::of(stored.applies()?) else { continue };

            let address = match context.address(check.account) {
                Ok(address) => address,
                Err(EngineError::Unresolved { .. }) => continue,
                Err(error) => return Err(error),
            };

            match chain.account(address) {
                Some(account) if check.holds(&context, account.owner, account.data)? => {}
                Some(_) => return Err(EngineError::AppliesFailed { applies: index }),
                None => missing.push(address),
            }
        }

        Ok(missing)
    }
}

/// An account hint: the account that `owner` must own, and what its data must show.
#[derive(Clone, Copy)]
struct AccountCheck {
    account: ValueRef,
    owner: Index<ImplementationAddresses>,
    data: DataCheck,
}

#[derive(Clone, Copy)]
enum DataCheck {
    Discriminator(Discriminator),
    HasExtension(u16),
    LacksExtension(u16),
}

impl AccountCheck {
    fn of(applies: Applies) -> Option<Self> {
        let check = |account, owner, data| Some(Self { account, owner, data });

        match applies {
            Applies::Owner { value, owner, discriminator } => {
                check(value, owner, DataCheck::Discriminator(discriminator))
            }
            Applies::HasExtension { value, owner, extension, .. } => {
                check(value, owner, DataCheck::HasExtension(extension.get()))
            }
            Applies::LacksExtension { value, owner, extension, .. } => {
                check(value, owner, DataCheck::LacksExtension(extension.get()))
            }
            Applies::InputPresent { .. }
            | Applies::InputAbsent { .. }
            | Applies::InputEquals { .. }
            | Applies::InputNotEquals { .. }
            | Applies::InputAtLeast { .. } => None,
        }
    }

    /// A Token-2022 account that does not parse holds no extension and lacks none.
    fn holds<C: Chain>(self, context: &Context<'_, C>, owner: &Address, data: &[u8]) -> Result<bool, EngineError> {
        if owner != context.static_address(self.owner)? {
            return Ok(false);
        }

        Ok(match self.data {
            DataCheck::Discriminator(discriminator) => data.starts_with(discriminator.prefix()?),
            DataCheck::HasExtension(extension) => holds_extension(owner, data, extension) == Some(true),
            DataCheck::LacksExtension(extension) => holds_extension(owner, data, extension) == Some(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use crate::{EngineError, Resolution};
    use intents_spec::Address;

    const VECTOR_WITHDRAW: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/vector/account/withdraw.json");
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

        assert!(recipe
            .resolve(&chain)
            .is_err_and(|error| error == EngineError::AppliesFailed { applies: intents_spec::Index::new(0) }));
    }

    #[test]
    fn a_landed_call_resolves_after_an_account_of_a_hint_changes_its_owner() {
        let documents = Compiled::compile(SPL_TOKEN_TRANSFER, INTENT_SPL_TRANSFER);
        let mut chain = MapChain::default();
        chain.insert(address(USDC), address(TOKEN_PROGRAM), mint_data(6));

        let mut built = documents.recipe().unwrap();
        built.resolve(&chain).unwrap();
        let landed: Vec<Address> = built.resolved_addresses().copied().collect();

        chain.insert(address(USDC), address(SYSTEM_PROGRAM), Vec::new());
        assert!(documents.recipe().unwrap().resolve(&chain).is_err());

        let mut read_back = documents.recipe().unwrap();
        read_back.state_table_accounts(landed.iter().copied()).unwrap();
        assert!(matches!(read_back.resolve(&chain), Ok(Resolution::Complete)));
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
        assert_eq!(failed, Some(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) }));
    }
}
