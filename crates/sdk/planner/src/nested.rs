//! The nested call of a step (`intents_spec::invocation::nested_call`): the stored `execute` that
//! a multisig proposal makes, or that a vote approves. The planner reads its documents from the
//! registry's version accounts. `execute` checks that they are approved
//! (`programs/core/registry/src/verify/nested.rs`).

use intents_engine::{Chain, Payers, Recipe, StoredCall};
use intents_render::{
    intent_outputs, nested_intent_display, nested_intent_text_in, unchecked_message_text, Column, Name, NestedIntent,
    Publisher, Values,
};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::{NestedCallView, StoredExecute};
use intents_spec::{Address, Implementation, Intent};

use crate::plan::organization;
use crate::registry::{document_accounts, intent_versions, read_version};
use crate::{AccountMeta, PlanError};

#[derive(Clone, Debug)]
pub(crate) struct NestedCall {
    /// The instruction data of the stored `execute`.
    pub(crate) data: Vec<u8>,
    /// The accounts of the stored `execute`, which only a step that stores a new one states.
    pub(crate) accounts: Vec<AccountMeta>,
}

impl NestedCall {
    /// The call that a stored transaction already holds.
    pub(crate) fn stored(data: &[u8]) -> Self {
        Self { data: data.to_vec(), accounts: Vec::new() }
    }

    /// [`Self::bytes`] as a borsh `Vec<u8>`, which a builder takes as `{builder.nestedCall}`.
    pub(crate) fn as_borsh(&self) -> Result<Vec<u8>, PlanError> {
        let bytes = self.bytes()?;
        let len = u32::try_from(bytes.len()).map_err(|_| PlanError::too_long(bytes.len()))?;

        Ok([&len.to_le_bytes()[..], &bytes].concat())
    }

    pub(crate) fn bytes(&self) -> Result<Vec<u8>, PlanError> {
        let accounts: Vec<AccountMetaV1> =
            self.accounts.iter().map(|meta| AccountMetaV1 { address: meta.address, role: meta.role.into() }).collect();

        Ok(NestedCallView { data: &self.data, accounts: &accounts }.bytes()?)
    }

    /// The two indexes and the two versions of the stored step, which end the accounts of the
    /// outer step.
    pub(crate) fn documents(&self) -> Result<[Address; 4], PlanError> {
        let stored = StoredExecute::parse(&self.data)?;
        let intent = Intent::parse(stored.step().intent)?;

        document_accounts(intent.interface(), intent.implementation())
    }
}

/// The nested text of a step, or the accounts that it still needs.
pub(crate) enum NestedText {
    Missing(Vec<Address>),
    Rendered(RenderedNested),
}

/// The nested text, which is `None` when the recipe names no nested call, and the mints and the
/// organization that it reads.
#[derive(Default)]
pub(crate) struct RenderedNested {
    pub(crate) text: Option<String>,
    pub(crate) accounts: Vec<Address>,
}

/// What names the nested call of a step.
#[derive(Clone, Copy)]
pub(crate) struct NestingStep<'n, 'a> {
    pub(crate) recipe: &'n Recipe<'a>,
    pub(crate) outputs: &'n [u8],
    /// The instruction data of the stored `execute`. A step with an intent output and no call
    /// names a stored message of another form.
    pub(crate) call: Option<&'n [u8]>,
}

impl<'n> NestingStep<'n, '_> {
    /// `names` are the outer message's. [`Column::Display`] renders the nested intent's display.
    pub(crate) fn text<C: Chain>(&self, chain: &C, names: &[Name], column: Column) -> Result<NestedText, PlanError> {
        let hashes = intent_outputs(self.recipe, self.outputs)?;
        let stated = self.recipe.stated_intent()?;
        let Some(call) = self.call else {
            let unchecked = hashes.first().map(|hash| unchecked_text(hash, column));

            return match stated {
                Some(_) => Err(PlanError::NoNestedCall),
                None => Ok(NestedText::Rendered(RenderedNested { text: unchecked, accounts: Vec::new() })),
            };
        };
        let stored = StoredExecute::parse(call)?;
        let hash = StoredCall::Execute(call).output();
        let named = stated.is_some() || !hashes.is_empty();
        let holds_the_stated = stated.is_none_or(|stated| stated == stored.step().intent);

        if !named || !holds_the_stated || hashes.iter().any(|output| *output != hash) {
            return Err(PlanError::NestedCallDiffers);
        }

        stored_text(&stored, chain, names, column)
    }
}

/// A title takes only the line that names the message.
fn unchecked_text(output: &[u8; 32], column: Column) -> String {
    let text = unchecked_message_text(output);

    match column {
        Column::Display => text.lines().next().unwrap_or_default().to_owned(),
        Column::Message | Column::BareMessage | Column::LegacyMessage => text,
    }
}

fn stored_text<C: Chain>(
    stored: &StoredExecute<'_>,
    chain: &C,
    names: &[Name],
    column: Column,
) -> Result<NestedText, PlanError> {
    let step = stored.step();
    let versions = intent_versions(&Intent::parse(step.intent)?)?;
    let missing = absent(chain, versions);

    if !missing.is_empty() {
        return Ok(NestedText::Missing(missing));
    }

    let [interface, implementation] = versions;
    let nested = NestedIntent {
        interface: read_version(chain, &interface)?,
        implementation: read_version(chain, &implementation)?,
        intent: step.intent,
        outputs: step.outputs,
    };
    let publisher = Implementation::parse_published(nested.implementation)?.id().publisher;
    let accounts: Vec<Address> = amount_mints(&nested, chain)?.into_iter().chain([publisher]).collect();
    let missing = absent(chain, accounts.iter().copied());

    if !missing.is_empty() {
        return Ok(NestedText::Missing(missing));
    }

    let text = match column {
        Column::Display => nested_intent_display(&nested, chain, names)?,
        Column::Message | Column::BareMessage | Column::LegacyMessage => {
            let publishers = [Publisher { address: publisher, name: organization(chain, &publisher)? }];

            nested_intent_text_in(&nested, chain, names, &publishers, column)?
        }
    };

    Ok(NestedText::Rendered(RenderedNested { text: Some(text), accounts }))
}

pub(crate) fn absent<C: Chain>(chain: &C, addresses: impl IntoIterator<Item = Address>) -> Vec<Address> {
    addresses.into_iter().filter(|address| chain.account(address).is_none()).collect()
}

/// The mints whose decimals the amounts take. With outputs, an amount can name an output's mint,
/// such as the share mint of a deposit.
fn amount_mints<C: Chain>(nested: &NestedIntent<'_>, chain: &C) -> Result<Vec<Address>, PlanError> {
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(nested.interface, nested.implementation, nested.intent, payers)?;
    let values = Values { outputs: nested.outputs, ..Values::new(&recipe, chain) };

    Ok(match nested.outputs.is_empty() {
        true => values.input_mints()?,
        false => values.amount_mints()?,
    })
}

/// What a stored intent's display still needs.
pub enum StoredDisplay {
    /// The mints whose decimals its amounts take.
    Fetch(Vec<Address>),
    Rendered(String),
}

/// The interface display of an intent that a read returns, such as the intent that a multisig's
/// transaction stores, for a title that people read. It renders with no names, and with no outputs,
/// because the read returns none.
pub fn stored_display<C: Chain>(
    interface: &[u8],
    implementation: &[u8],
    intent: &[u8],
    chain: &C,
) -> Result<StoredDisplay, PlanError> {
    let nested = NestedIntent { interface, implementation, intent, outputs: &[] };
    let missing = absent(chain, amount_mints(&nested, chain)?);

    if !missing.is_empty() {
        return Ok(StoredDisplay::Fetch(missing));
    }

    Ok(StoredDisplay::Rendered(nested_intent_display(&nested, chain, &[])?))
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
