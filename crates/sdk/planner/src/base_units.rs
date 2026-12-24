//! A request's decimal amounts in base units, with no IO. Each step returns the accounts that it
//! needs, as the planner does, and the caller answers from RPC, its cache or the JavaScript host.
//! The steps are those of `intents_compiler`'s decimal amounts: the mint of each bound output
//! resolves with the amounts at zero, then every mint is read, then the request is rewritten.

use intents_compiler::diagnostic::Report;
use intents_compiler::{
    bound_outputs, decimal_mints, mint_decimals, with_base_units, with_zero_amounts, BoundMint, BoundOutput, Catalog,
    CompiledIntent, MintAccount, MintDecimals,
};
use intents_spec::Address;
use serde_json::Value;

use crate::bound_output::bound_output_step;
use crate::{AccountMap, BoundOutputStep, Payers, PlanError};

/// The most account reads that resolving one bound output takes, one for each `read` address level.
pub const MAX_RESOLVE_ROUNDS: usize = 6;

#[derive(Debug, PartialEq)]
pub enum BaseUnitStep {
    /// The caller fetches these accounts, and passes them to the next call in the map.
    Fetch(Vec<Address>),
    Done(Value),
}

#[derive(Debug)]
pub enum BaseUnitError {
    /// What is wrong with the request. The pointers of `report` name `source`.
    Findings {
        report: Report,
        source: String,
    },
    Plan(PlanError),
    NotAMint(Address),
    /// A request of one intent stated no payers, which a bound output needs.
    NoPayers,
    MissingIntent,
    Unresolved {
        output: u8,
    },
}

impl From<PlanError> for BaseUnitError {
    fn from(error: PlanError) -> Self {
        Self::Plan(error)
    }
}

impl BaseUnitError {
    /// The error as text. A report names the request `label`.
    pub fn render(&self, label: &str) -> String {
        match self {
            Self::Findings { report, source } => report.render(label, source),
            Self::Plan(error) => error.to_string(),
            Self::NotAMint(mint) => {
                format!("{} is not a mint, so an amount of it has no decimals", crate::json::base58(mint))
            }
            Self::NoPayers => "the amount's mint is a bound output, which resolves only in a plan".to_owned(),
            Self::MissingIntent => "a bound output names an intent that the request does not hold".to_owned(),
            Self::Unresolved { output } => {
                format!("the account of output {output} needs more than {MAX_RESOLVE_ROUNDS} reads")
            }
        }
    }
}

/// The rewrite of one request. A caller that keeps it between fetches gets the round limit.
pub struct BaseUnits<'c> {
    catalog: &'c Catalog,
    request: &'c Value,
    payers: Option<Payers<'c>>,
    fetches_by_output: Vec<BoundOutput>,
}

/// The mint of each bound output, or the accounts that the first unresolved one needs.
enum BoundMints {
    Resolved(Vec<BoundMint>),
    Fetch(Vec<Address>),
}

impl<'c> BaseUnits<'c> {
    /// `payers` are the payers of a request that holds one intent. A plan request states its own.
    pub fn new(catalog: &'c Catalog, request: &'c Value, payers: Option<Payers<'c>>) -> Self {
        Self { catalog, request, payers, fetches_by_output: Vec::new() }
    }

    /// The next fetch, or the request in base units. `accounts` holds every account fetched so far.
    pub fn next(&mut self, accounts: &AccountMap) -> Result<BaseUnitStep, BaseUnitError> {
        let bound = match self.bound_mints(accounts)? {
            BoundMints::Resolved(bound) => bound,
            BoundMints::Fetch(addresses) => return Ok(BaseUnitStep::Fetch(addresses)),
        };

        let mints = decimal_mints(self.request, self.catalog, &bound);
        let missing: Vec<Address> = mints.iter().filter(|mint| accounts.get(mint).is_none()).copied().collect();
        if !missing.is_empty() {
            return Ok(BaseUnitStep::Fetch(missing));
        }

        let decimals = mints
            .iter()
            .map(|mint| {
                let account =
                    accounts.get(mint).map(|account| MintAccount { owner: &account.owner, data: &account.data });
                let decimals = mint_decimals(mint, account).ok_or(BaseUnitError::NotAMint(*mint))?;

                Ok(MintDecimals { mint: *mint, decimals })
            })
            .collect::<Result<Vec<_>, BaseUnitError>>()?;

        with_base_units(self.request, self.catalog, &bound, &decimals)
            .map(BaseUnitStep::Done)
            .map_err(|report| BaseUnitError::Findings { report, source: self.request.to_string() })
    }

    fn bound_mints(&mut self, accounts: &AccountMap) -> Result<BoundMints, BaseUnitError> {
        let outputs = bound_outputs(self.request, self.catalog);
        if outputs.is_empty() {
            return Ok(BoundMints::Resolved(Vec::new()));
        }

        let zeroed = with_zero_amounts(self.request, self.catalog).to_string();
        let findings = |report| BaseUnitError::Findings { report, source: zeroed.clone() };
        let (intents, [fee, rent]): (Vec<CompiledIntent<'_>>, [Address; 2]) = match self.request.get("intents") {
            Some(_) => {
                let plan = self.catalog.compile_plan(&zeroed).map_err(findings)?;
                (plan.intents, [plan.payers.fee, plan.payers.rent])
            }
            None => {
                let payers = self.payers.ok_or(BaseUnitError::NoPayers)?;
                (vec![self.catalog.compile_intent(&zeroed).map_err(findings)?], [*payers.fee, *payers.rent])
            }
        };

        let payers = Payers { fee: &fee, rent: &rent };
        let mut mints = Vec::new();

        for bound in outputs {
            let intent = intents.get(bound.intent).ok_or(BaseUnitError::MissingIntent)?;
            let documents =
                [intent.interface.bytes.as_slice(), intent.implementation.bytes.as_slice(), intent.bytes.as_slice()];

            match bound_output_step(documents, payers, bound.output, accounts)? {
                BoundOutputStep::Found(mint) => mints.push(BoundMint { bound, mint }),
                BoundOutputStep::Missing(addresses) => return self.fetch_for(bound, addresses),
            }
        }

        Ok(BoundMints::Resolved(mints))
    }

    fn fetch_for(&mut self, bound: BoundOutput, addresses: Vec<Address>) -> Result<BoundMints, BaseUnitError> {
        self.fetches_by_output.push(bound);

        match self.fetches_by_output.iter().filter(|fetched| **fetched == bound).count() > MAX_RESOLVE_ROUNDS {
            true => Err(BaseUnitError::Unresolved { output: bound.output }),
            false => Ok(BoundMints::Fetch(addresses)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::account;
    use crate::{Account, TOKEN_PROGRAM};

    const WITHDRAW: &str = include_str!("../../../../definitions/chewing.glass/interfaces/vault/withdraw.json");
    const KAMINO_WITHDRAW: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/kamino/vault/withdraw.json");
    const KVAULT: &str = "KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd";
    const VAULT: &str = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
    const OWNER: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const SHARE_MINT: &str = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";

    fn catalog() -> Catalog {
        let interfaces = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass/interfaces");
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", Address([7; 32]))
            .compile_read_interfaces(std::path::Path::new(interfaces));
        catalog.compile_interface(WITHDRAW).unwrap();
        catalog.compile_implementation(KAMINO_WITHDRAW).unwrap();

        catalog
    }

    /// A vault that names its token program at 152 and its share mint at 184.
    fn vault() -> Account {
        let mut data = vec![0; 256];
        data[..8].copy_from_slice(&[0xe4, 0xc4, 0x52, 0xa5, 0x62, 0xd2, 0xeb, 0x98]);
        data[152..184].copy_from_slice(&TOKEN_PROGRAM.0);
        data[184..216].copy_from_slice(&account(SHARE_MINT).0);

        Account { owner: account(KVAULT), lamports: 1, data }
    }

    /// A mint of `decimals`, as the Token program lays it out.
    fn mint(decimals: u8) -> Account {
        Account { owner: TOKEN_PROGRAM, lamports: 1, data: [&[0; 44][..], &[decimals, 1], &[0; 36]].concat() }
    }

    /// A share amount takes the decimals of the share mint, which the recipe reads from the vault.
    #[test]
    fn reads_the_vault_then_the_mints_then_rewrites_the_request() {
        let catalog = catalog();
        let request = serde_json::json!({ "spec": "intents@1", "kind": "plan", "payers": { "fee": OWNER }, "intents": [{
            "interface": "chewing.glass/vault.withdraw@^1",
            "implementation": "chewing.glass/kamino.vault.withdraw@^1",
            "inputs": { "owner": OWNER, "vault": VAULT, "asset": USDC,
                "shares": { "decimal": "0.9" }, "minAmount": { "decimal": "1" } }
        }] });
        let mut rewrite = BaseUnits::new(&catalog, &request, None);
        let mut accounts = AccountMap::default();

        assert_eq!(rewrite.next(&accounts).unwrap(), BaseUnitStep::Fetch(vec![account(VAULT)]));
        accounts.insert_fetched(&[account(VAULT)], vec![Some(vault())]);

        let mints = vec![account(SHARE_MINT), account(USDC)];
        assert_eq!(rewrite.next(&accounts).unwrap(), BaseUnitStep::Fetch(mints.clone()));
        accounts.insert_fetched(&mints, vec![Some(mint(6)), Some(mint(6))]);

        let BaseUnitStep::Done(rewritten) = rewrite.next(&accounts).unwrap() else { panic!("every account is read") };
        assert_eq!(rewritten.pointer("/intents/0/inputs/shares"), Some(&Value::from("900000")));
        assert_eq!(rewritten.pointer("/intents/0/inputs/minAmount"), Some(&Value::from("1000000")));
    }

    #[test]
    fn refuses_an_amount_of_an_account_that_is_not_a_mint() {
        let catalog = catalog();
        let request = serde_json::json!({ "spec": "intents@1", "kind": "plan", "payers": { "fee": OWNER }, "intents": [{
            "interface": "chewing.glass/vault.withdraw@^1",
            "implementation": "chewing.glass/kamino.vault.withdraw@^1",
            "inputs": { "owner": OWNER, "vault": VAULT, "asset": USDC, "shares": "1", "minAmount": { "decimal": "1" } }
        }] });
        let mut accounts = AccountMap::default();
        accounts.insert_fetched(&[account(USDC)], vec![None]);

        let refused = BaseUnits::new(&catalog, &request, None).next(&accounts).unwrap_err();
        assert!(matches!(refused, BaseUnitError::NotAMint(mint) if mint == account(USDC)));
    }
}
