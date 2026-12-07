use sdp_intents_compiler::{
    bound_outputs, decimal_mints, mint_decimals, with_base_units, with_zero_amounts, BoundMint, Catalog, MintAccount,
    MintDecimals,
};
use sdp_intents_engine::Payers;
use sdp_intents_planner::{BoundOutputSearch, BoundOutputStep};
use sdp_intents_spec::Address;
use serde_json::Value;

use crate::owner_review::ReviewState;
use crate::request_documents::{error, intent_source};

pub(crate) enum AmountReview {
    Fetch(Vec<Address>),
    Request(Value),
}

pub(crate) fn base_unit_request(
    state: &ReviewState<'_>,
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
            for (address, account) in &state.input.accounts {
                search.insert_fetched(&[*address], vec![account.clone()]);
            }

            match search.step().map_err(error)? {
                BoundOutputStep::Found(mint) => bound.push(BoundMint { bound: output, mint }),
                BoundOutputStep::Missing(addresses) => return Ok(AmountReview::Fetch(state.missing(addresses))),
            }
        }
    }

    let mints = decimal_mints(expected, catalog, &bound);
    let missing = state.missing(mints.iter().copied());
    if !missing.is_empty() {
        return Ok(AmountReview::Fetch(missing));
    }

    let decimals = mints
        .iter()
        .map(|mint| {
            let account = state
                .input
                .account(mint)
                .flatten()
                .map(|account| MintAccount { owner: &account.owner, data: &account.data });
            let decimals = mint_decimals(mint, account).ok_or("the command's amount refers to an invalid mint")?;

            Ok(MintDecimals { mint: *mint, decimals })
        })
        .collect::<Result<Vec<_>, String>>()?;

    with_base_units(expected, catalog, &bound, &decimals)
        .map(AmountReview::Request)
        .map_err(|report| report.render("the requested command", &expected.to_string()))
}
