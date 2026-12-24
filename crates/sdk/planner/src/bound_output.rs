//! The address of an output that an implementation binds to an account, before anything builds. A
//! decimal amount whose display names the output takes the decimals of that account's mint.

use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_spec::wire::Outputs;
use intents_spec::{Address, Index};

use crate::{Account, AccountMap, PlanError};

/// The recipe of one intent, resolved until the account of `output` has an address.
pub struct BoundOutputSearch<'d> {
    recipe: Recipe<'d>,
    output: Index<Outputs>,
    accounts: AccountMap,
}

/// What the search needs next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundOutputStep {
    Found(Address),
    /// The caller fetches these accounts with one call, and passes them to `insert_fetched`.
    Missing(Vec<Address>),
}

impl<'d> BoundOutputSearch<'d> {
    /// `documents` are the interface, the implementation, and the intent.
    pub fn new(documents: [&'d [u8]; 3], payers: Payers<'d>, output: u8) -> Result<Self, PlanError> {
        let [interface, implementation, intent] = documents;
        let recipe = Recipe::parse_unbounded(interface, implementation, intent, payers)?;

        Ok(Self { recipe, output: Index::new(output), accounts: AccountMap::default() })
    }

    pub fn step(&mut self) -> Result<BoundOutputStep, PlanError> {
        output_step(&mut self.recipe, self.output, &self.accounts)
    }

    pub fn insert_fetched(&mut self, addresses: &[Address], accounts: Vec<Option<Account>>) {
        self.accounts.insert_fetched(addresses, accounts);
    }
}

/// One step of a search over `chain`, which holds every account fetched so far. An account names
/// only the accounts before it, so one resolve over them goes as far as they allow.
pub(crate) fn bound_output_step(
    documents: [&[u8]; 3],
    payers: Payers<'_>,
    output: u8,
    chain: &impl Chain,
) -> Result<BoundOutputStep, PlanError> {
    let [interface, implementation, intent] = documents;
    let mut recipe = Recipe::parse_unbounded(interface, implementation, intent, payers)?;

    output_step(&mut recipe, Index::new(output), chain)
}

/// The output's address as soon as its account resolves, which can be before the whole recipe
/// resolves.
fn output_step(
    recipe: &mut Recipe<'_>,
    output: Index<Outputs>,
    chain: &impl Chain,
) -> Result<BoundOutputStep, PlanError> {
    if let Ok(address) = recipe.output_address(output) {
        return Ok(BoundOutputStep::Found(*address));
    }

    let missing: Vec<Address> = match recipe.resolve(chain)? {
        Resolution::Complete => Vec::new(),
        Resolution::Missing(missing) => missing.addresses().copied().collect(),
    };

    match (recipe.output_address(output), missing.is_empty()) {
        (Ok(address), _) => Ok(BoundOutputStep::Found(*address)),
        (Err(_), false) => Ok(BoundOutputStep::Missing(missing)),
        (Err(error), true) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use intents_compiler::Catalog;
    use intents_engine::EngineError;

    use super::*;
    use crate::test_support::account;

    const WITHDRAW: &str = include_str!("../../../../definitions/chewing.glass/interfaces/vault/withdraw.json");
    const KAMINO_WITHDRAW: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/kamino/vault/withdraw.json");
    const KVAULT: &str = "KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd";
    const VAULT: &str = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
    const OWNER: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
    const SHARE_MINT: &str = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";

    /// The documents of a Kamino withdrawal, which binds `shareMint` to the vault's share mint.
    fn documents() -> [Vec<u8>; 3] {
        let mut catalog = Catalog::default().with_publisher("chewing.glass", Address([7; 32])).compile_read_interfaces(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass/interfaces")),
        );
        let interface = catalog.compile_interface(WITHDRAW).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(KAMINO_WITHDRAW).unwrap().bytes.clone();
        let intent = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/vault.withdraw@^1",
                 "implementation": "chewing.glass/kamino.vault.withdraw@^1",
                 "inputs": {{ "owner": "{OWNER}", "vault": "{VAULT}", "asset": "{USDC}", "shares": "0", "minAmount": "0" }} }}"#
        );
        let intent = catalog.compile_intent(&intent).unwrap().bytes;

        [interface, implementation, intent]
    }

    /// A vault that names its token program at 152 and its share mint at 184.
    fn vault() -> Account {
        let mut data = vec![0; 256];
        data[..8].copy_from_slice(&[0xe4, 0xc4, 0x52, 0xa5, 0x62, 0xd2, 0xeb, 0x98]);
        data[152..184].copy_from_slice(&account(TOKEN_PROGRAM).0);
        data[184..216].copy_from_slice(&account(SHARE_MINT).0);

        Account { owner: account(KVAULT), lamports: 1, data }
    }

    #[test]
    fn finds_a_bound_share_mint_after_one_read_of_the_vault() {
        let [interface, implementation, intent] = documents();
        let owner = account(OWNER);
        let payers = Payers { fee: &owner, rent: &owner };
        let mut search = BoundOutputSearch::new([&interface, &implementation, &intent], payers, 0).unwrap();

        let BoundOutputStep::Missing(missing) = search.step().unwrap() else {
            panic!("the share mint needs the vault")
        };
        assert_eq!(missing, [account(VAULT)]);

        search.insert_fetched(&missing, vec![Some(vault())]);
        assert_eq!(search.step().unwrap(), BoundOutputStep::Found(account(SHARE_MINT)));
    }

    /// A builder that returns another share mint than the vault's is refused.
    #[test]
    fn refuses_a_builder_output_that_is_not_the_bound_account() {
        let [interface, implementation, intent] = documents();
        let owner = account(OWNER);
        let payers = Payers { fee: &owner, rent: &owner };
        let mut recipe = Recipe::parse(&interface, &implementation, &intent, payers).unwrap();
        let mut accounts = AccountMap::default();
        accounts.insert_fetched(&[account(VAULT)], vec![Some(vault())]);

        while let Resolution::Missing(missing) = recipe.resolve(&accounts).unwrap() {
            let missing: Vec<Address> = missing.addresses().copied().collect();
            let empty = missing.iter().map(|_| None).collect();
            accounts.insert_fetched(&missing, empty);
        }

        assert_eq!(recipe.check_bound_outputs(&account(SHARE_MINT).0), Ok(()));
        assert_eq!(
            recipe.check_bound_outputs(&[9; 32]),
            Err(EngineError::WrongOutput { output: intents_spec::Index::new(0) })
        );
        assert_eq!(
            recipe.check_bound_outputs(&[]),
            Err(EngineError::WrongOutput { output: intents_spec::Index::new(0) })
        );
    }
}
