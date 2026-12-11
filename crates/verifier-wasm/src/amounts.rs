use sdp_intents_compiler::{
    bound_outputs, decimal_mints, mint_decimals, with_base_units, with_zero_amounts, BoundMint, Catalog, IdRange,
    MintAccount, MintDecimals,
};
use sdp_intents_engine::Payers;
use sdp_intents_planner::{json::base58, BoundOutputSearch, BoundOutputStep};
use sdp_intents_registry_client::organization_address;
use sdp_intents_spec::{
    wire::{DocumentIdV1, DocumentKind},
    Address,
};
use serde_json::{json, Value};

use crate::owner_review::{address, text};
use crate::request_documents::{error, intent_source, VersionAddresses};
use crate::Input;

pub(crate) fn intent_amounts_json(bytes: &[u8]) -> Value {
    match Input::parse(bytes).map_err(error).and_then(|input| intent_amounts(&input)) {
        Ok(AmountReview::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(AmountReview::Request(intent)) => json!({ "inputs": intent.get("inputs") }),
        Err(message) => json!({ "error": { "code": "intentAmounts", "message": message } }),
    }
}

fn intent_amounts(input: &Input) -> Result<AmountReview, String> {
    let request: Value = serde_json::from_slice(&input.message).map_err(error)?;
    let payer = address(&request, "payer")?;
    let intent = request.get("intent").ok_or("the request has no intent")?;
    let interface = AmountVersion::of(intent, "interface", DocumentKind::Interface)?;
    let implementation = AmountVersion::of(intent, "implementation", DocumentKind::Implementation)?;
    let versions = VersionAddresses { interface: interface.address, implementation: implementation.address };
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(AmountReview::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let mut catalog = Catalog::default()
        .with_publisher(&interface.organization, interface.id.publisher)
        .with_publisher(&implementation.organization, implementation.id.publisher);
    let loaded_interface =
        catalog.insert_interface(&interface.organization, documents.interface.to_vec()).map_err(error)?;
    if loaded_interface.document_id != interface.id {
        return Err("the registry account contains a different interface version".to_owned());
    }

    let loaded_implementation = catalog
        .insert_implementation(&implementation.organization, documents.implementation.to_vec())
        .map_err(error)?;
    if loaded_implementation.document_id != implementation.id {
        return Err("the registry account contains a different implementation version".to_owned());
    }

    base_unit_request(input, &catalog, intent, Payers { fee: &payer, rent: &payer })
}

struct AmountVersion {
    organization: String,
    id: DocumentIdV1,
    address: Address,
}

impl AmountVersion {
    fn of(intent: &Value, key: &str, kind: DocumentKind) -> Result<Self, String> {
        let reference = text(intent, key)?;
        let range = IdRange::parse(reference)?;
        if !range.exact || format!("{}@{}", range.id, range.lowest) != reference {
            return Err(format!("the {key} reference must name an exact version"));
        }

        let publisher = organization_address(&range.id.organization).map_err(error)?;
        let id = range.id.document_id(publisher, range.lowest);
        let address = sdp_intents_engine::version_address(kind, &id).ok_or("the version address is invalid")?;

        Ok(Self { organization: range.id.organization, id, address })
    }
}

pub(crate) enum AmountReview {
    Fetch(Vec<Address>),
    Request(Value),
}

pub(crate) fn base_unit_request(
    input: &Input,
    catalog: &Catalog,
    expected: &Value,
    payers: Payers<'_>,
) -> Result<AmountReview, String> {
    let outputs = bound_outputs(expected, catalog);
    let mut bound = Vec::new();

    if !outputs.is_empty() {
        let source = intent_source(&with_zero_amounts(expected, catalog))?.to_string();
        let zero = catalog.compile_intent(&source).map_err(|report| report.render("the requested command", &source))?;
        let documents = [zero.interface.bytes.as_slice(), zero.implementation.bytes.as_slice(), zero.bytes.as_slice()];

        for output in outputs {
            let mut search = BoundOutputSearch::new(documents, payers, output.output).map_err(error)?;
            for (address, account) in &input.accounts {
                search.insert_fetched(&[*address], vec![account.clone()]);
            }

            match search.step().map_err(error)? {
                BoundOutputStep::Found(mint) => bound.push(BoundMint { bound: output, mint }),
                BoundOutputStep::Missing(addresses) => return Ok(AmountReview::Fetch(input.missing(addresses))),
            }
        }
    }

    let mints = decimal_mints(expected, catalog, &bound);
    let missing = input.missing(mints.iter().copied());
    if !missing.is_empty() {
        return Ok(AmountReview::Fetch(missing));
    }

    let decimals = mints
        .iter()
        .map(|mint| {
            let account =
                input.account(mint).flatten().map(|account| MintAccount { owner: &account.owner, data: &account.data });
            let decimals = mint_decimals(mint, account).ok_or("the command's amount refers to an invalid mint")?;

            Ok(MintDecimals { mint: *mint, decimals })
        })
        .collect::<Result<Vec<_>, String>>()?;

    with_base_units(expected, catalog, &bound, &decimals)
        .map(AmountReview::Request)
        .map_err(|report| report.render("the requested command", &expected.to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test fixture must compile and resolve")]
mod tests {
    use super::*;
    use sdp_intents_planner::{json::from_base58, Account, TOKEN_PROGRAM};
    use sdp_intents_registry_client::{IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET};
    use sdp_intents_spec::REGISTRY_PROGRAM;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
    const INTERFACE: &str = include_str!("../../../definitions/chewing.glass/interfaces/vault/deposit.json");
    const IMPLEMENTATION: &str =
        include_str!("../../../definitions/chewing.glass/implementations/kamino/lend/vault/deposit.json");
    const RESERVE: &str = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
    const KAMINO: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
    const ASSET: &str = "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k";
    const SHARES: Address = Address([13; 32]);
    const PAYER: Address = Address([3; 32]);

    fn version_account(discriminator: &[u8; 8], document: &[u8]) -> Account {
        let data = [discriminator, &[0; VERSION_DOCUMENT_OFFSET - 8][..], document].concat();

        Account { owner: REGISTRY_PROGRAM, lamports: 1, data }
    }

    fn deposit() -> Input {
        let payer = base58(&PAYER);
        let intent = json!({
            "interface": "chewing.glass/vault.deposit@1.3.0",
            "implementation": "chewing.glass/kamino.lend.vault.deposit@1.3.2",
            "inputs": { "owner": payer, "vault": RESERVE, "asset": ASSET,
                "amount": "1000000", "minShares": { "decimal": "0.95" } },
        });
        let interface = AmountVersion::of(&intent, "interface", DocumentKind::Interface).unwrap();
        let implementation = AmountVersion::of(&intent, "implementation", DocumentKind::Implementation).unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", interface.id.publisher)
            .compile_read_interfaces(&std::path::Path::new(DEFINITIONS).join("interfaces"))
            .compile_read_implementations(&std::path::Path::new(DEFINITIONS).join("implementations"));
        let interface_bytes = catalog.compile_interface(INTERFACE).unwrap().bytes.clone();
        let implementation_bytes = catalog.compile_implementation(IMPLEMENTATION).unwrap().bytes.clone();
        let accounts = vec![
            (interface.address, Some(version_account(&INTERFACE_DISCRIMINATOR, &interface_bytes))),
            (implementation.address, Some(version_account(&IMPLEMENTATION_DISCRIMINATOR, &implementation_bytes))),
        ];

        Input {
            message: json!({ "intent": intent, "payer": payer }).to_string().into_bytes(),
            accounts,
            intents: Vec::new(),
            book: None,
        }
    }

    #[test]
    fn a_deposit_minimum_uses_the_reserves_share_mint() {
        let mut input = deposit();
        let reserve = from_base58(RESERVE).unwrap();
        assert!(matches!(intent_amounts(&input).unwrap(), AmountReview::Fetch(addresses) if addresses == [reserve]));

        let mut data = vec![0; 2592];
        data.splice(0..8, [0x2b, 0xf2, 0xcc, 0xca, 0x1a, 0xf7, 0x3b, 0x7f]);
        data.splice(128..160, from_base58(ASSET).unwrap().0);
        data.splice(408..440, TOKEN_PROGRAM.0);
        data.splice(2560..2592, SHARES.0);
        input.accounts.push((reserve, Some(Account { owner: from_base58(KAMINO).unwrap(), lamports: 1, data })));
        assert!(matches!(intent_amounts(&input).unwrap(), AmountReview::Fetch(addresses) if addresses == [SHARES]));

        let data = [&[0; 44][..], &[8, 1], &[0; 36]].concat();
        input.accounts.push((SHARES, Some(Account { owner: PAYER, lamports: 1, data: data.clone() })));
        assert!(intent_amounts(&input).is_err());
        input.accounts.pop();

        input.accounts.push((SHARES, Some(Account { owner: TOKEN_PROGRAM, lamports: 1, data })));
        assert!(matches!(intent_amounts(&input).unwrap(), AmountReview::Request(intent)
            if intent.pointer("/inputs/minShares") == Some(&json!("95000000"))));
    }
}
