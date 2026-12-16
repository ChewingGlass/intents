//! The message of an intent's stated intent input, from the documents in the registry's version
//! accounts, the outputs of its build, and the mints that its amounts name. `begin_intent` checks
//! that its implementation is approved (`programs/core/registry/src/verify/nested.rs`).

use intents_engine::{Chain, Payers, Recipe};
use intents_render::{stated_intent_display, stated_intent_message_in, Column, Name, Publisher, StatedIntent, Values};
use intents_spec::builder::StatedBuild;
use intents_spec::Address;

use crate::plan::organization;
use crate::registry::read_version;
use crate::PlanError;

/// The accounts that the message still needs, or the message, which is `None` when the intent
/// states no intent.
pub(crate) enum StatedMessage {
    Missing(Vec<Address>),
    Rendered(Option<StatedText>),
}

/// The stated intent's text, and the publishers that its ids name, which the message accounts hold.
pub(crate) struct StatedText {
    pub(crate) text: String,
    pub(crate) publishers: Vec<Address>,
}

impl StatedMessage {
    fn rendered(text: String, publishers: Vec<Address>) -> Self {
        Self::Rendered(Some(StatedText { text, publishers }))
    }

    /// The text alone, or `None` when the intent states no intent.
    pub(crate) fn text(stated: Option<StatedText>) -> Option<String> {
        stated.map(|stated| stated.text)
    }
}

/// `stated_build` is the build that the recipe's builder takes, as a borsh `Vec<u8>`, or `None`
/// when the recipe takes none. `names` are the outer message's. `column` picks the stated intent's
/// message, or its display for a title.
pub(crate) fn stated_message<C: Chain>(
    recipe: &Recipe<'_>,
    stated_build: Option<&[u8]>,
    chain: &C,
    names: &[Name],
    column: Column,
) -> Result<StatedMessage, PlanError> {
    let Some(stated) = recipe.stated_intent()? else { return Ok(StatedMessage::Rendered(None)) };
    let versions = [stated.versions.interface, stated.versions.implementation];
    let build = stated_build.map(|build| build.get(4..).ok_or(PlanError::StatedRecipe)).transpose()?;

    let own_documents = match documents(chain, &versions)? {
        Documents::Missing(missing) => return Ok(StatedMessage::Missing(missing)),
        Documents::Read(documents) => documents,
    };
    let [interface, implementation] = own_documents.as_slice() else { return Err(PlanError::StatedRecipe) };
    let [interface, implementation] = [*interface, *implementation];
    let outputs = match build {
        Some(build) => StatedBuild::read(build)?.outputs,
        None => &[],
    };
    let own = StatedIntent { interface, implementation, intent: stated.document, outputs };
    let mints = amount_mints(&own, chain)?;

    if !mints.is_empty() {
        return Ok(StatedMessage::Missing(mints));
    }

    if column == Column::Display {
        return Ok(StatedMessage::rendered(stated_intent_display(&own, chain, names)?, Vec::new()));
    }

    let publisher = intents_spec::Implementation::parse_published(implementation)?.id().publisher;

    if chain.account(&publisher).is_none() {
        return Ok(StatedMessage::Missing(vec![publisher]));
    }

    let publishers = [Publisher { address: publisher, name: organization(chain, &publisher)? }];
    let message = stated_intent_message_in(&own, chain, names, &publishers, column)?;

    Ok(StatedMessage::rendered(message, vec![publisher]))
}

enum Documents<'c> {
    Missing(Vec<Address>),
    Read(Vec<&'c [u8]>),
}

/// The document in each version account, in order.
fn documents<'c, C: Chain>(chain: &'c C, versions: &[Address]) -> Result<Documents<'c>, PlanError> {
    let missing: Vec<Address> = versions.iter().filter(|address| chain.account(address).is_none()).copied().collect();

    if !missing.is_empty() {
        return Ok(Documents::Missing(missing));
    }

    versions.iter().map(|address| read_version(chain, address)).collect::<Result<_, _>>().map(Documents::Read)
}

/// The mints that the intent's amounts name and the chain does not hold yet. Once the build gives
/// the outputs, an amount can name an output's mint, such as the share mint of a deposit.
fn amount_mints<C: Chain>(intent: &StatedIntent<'_>, chain: &C) -> Result<Vec<Address>, PlanError> {
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(intent.interface, intent.implementation, intent.intent, payers)?;
    let values = Values { outputs: intent.outputs, ..Values::new(&recipe, chain) };
    let mints = match intent.outputs.is_empty() {
        true => values.input_mints()?,
        false => values.amount_mints()?,
    };

    Ok(mints.into_iter().filter(|mint| chain.account(mint).is_none()).collect())
}

/// What a stored intent's display still needs.
pub enum StoredDisplay {
    /// The mints whose decimals its amounts take.
    Fetch(Vec<Address>),
    Rendered(String),
}

/// The interface display of a stated intent that a read returns, such as the intent that a
/// multisig's transaction stores, for a title that people read. It renders with no names, and with
/// no outputs, because the read returns none.
pub fn stored_display<C: Chain>(
    interface: &[u8],
    implementation: &[u8],
    intent: &[u8],
    chain: &C,
) -> Result<StoredDisplay, PlanError> {
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(interface, implementation, intent, payers)?;
    let values = Values::new(&recipe, chain);
    let missing: Vec<Address> =
        values.input_mints()?.into_iter().filter(|mint| chain.account(mint).is_none()).collect();

    if !missing.is_empty() {
        return Ok(StoredDisplay::Fetch(missing));
    }

    let own = StatedIntent { interface, implementation, intent, outputs: &[] };

    Ok(StoredDisplay::Rendered(stated_intent_display(&own, chain, &[])?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use intents_compiler::Catalog;

    use super::*;
    use crate::test_support::{account, organization_address};
    use crate::{Account, AccountMap, TOKEN_PROGRAM};

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass");
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";

    /// A mint of 6 decimals: its supply, then its decimals at byte 44, then initialized.
    fn usdc_mint() -> Account {
        let data = [&[0u8; 44][..], &[6, 1], &[0; 36]].concat();

        Account { owner: TOKEN_PROGRAM, lamports: 1, data }
    }

    /// A deposit's minimum shares display in the share mint, which is an output. A stored intent has
    /// no outputs, and its display names only inputs, so it reads only the mints that inputs name.
    #[test]
    fn a_stored_deposit_displays_without_its_outputs() {
        let read = |path: &str| std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", organization_address())
            .compile_read_interfaces(&std::path::Path::new(DEFINITIONS).join("interfaces"))
            .compile_read_implementations(&std::path::Path::new(DEFINITIONS).join("implementations"));
        let interface = catalog.compile_interface(&read("interfaces/vault/deposit")).unwrap().bytes.clone();
        let implementation =
            catalog.compile_implementation(&read("implementations/kamino/lend/vault/deposit")).unwrap().bytes.clone();
        let intent = json!({
            "spec": "intents@1", "kind": "intent",
            "interface": "chewing.glass/vault.deposit@^1", "implementation": "chewing.glass/kamino.lend.vault.deposit@^1",
            "inputs": { "owner": bs58::encode([3; 32]).into_string(), "vault": RESERVE, "asset": USDC,
                        "amount": "1500000", "minShares": "1" },
        });
        let intent = catalog.compile_intent(&intent.to_string()).unwrap().bytes;
        let mut chain = AccountMap::default();

        let fetch = stored_display(&interface, &implementation, &intent, &chain).unwrap();
        assert!(matches!(&fetch, StoredDisplay::Fetch(mints) if mints == &[account(USDC)]));

        chain.insert_fetched(&[account(USDC)], vec![Some(usdc_mint())]);
        let rendered = stored_display(&interface, &implementation, &intent, &chain).unwrap();
        assert!(matches!(&rendered, StoredDisplay::Rendered(display) if display.starts_with("Deposit 1.5 ")));
    }
}
