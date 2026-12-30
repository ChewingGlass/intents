//! The nested calls of a step (`intents_spec::invocation::nested_call`): the stored `execute` that
//! a multisig proposal makes, or each one that a vote approves. The planner reads their documents
//! from the registry's version accounts, which each call names beside its data ([`Versioned`]). `execute` checks that they are approved
//! (`programs/core/registry/src/verify/nested.rs`).

use intents_engine::{Chain, Payers, Recipe, StoredCall};
use intents_render::{
    intent_outputs, nested_intent_display, nested_intent_text, unchecked_message_text, Column, Names, NestedIntent,
    OutputValues, Values,
};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::{NestedCallView, StoredExecute};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, IntentVersions, Interface, RecipeKind, Versioned};

use crate::registry::{index_address, read_version};
use crate::{AccountMeta, PlanError};

#[derive(Clone, Debug)]
pub(crate) struct NestedCall {
    /// The instruction data of the stored `execute`.
    pub(crate) data: Vec<u8>,
    /// The version accounts that the stored step names.
    pub(crate) versions: IntentVersions,
    /// The indexes of the two documents. They are `None` until the chain holds the versions.
    pub(crate) indexes: Option<[Address; 2]>,
    /// The accounts of the stored `execute`, which only a step that stores a new one states.
    pub(crate) accounts: Vec<AccountMeta>,
}

impl NestedCall {
    /// The call of a static recipe that states `action`, which holds only the intent
    /// ([`StoredExecute::of_intent`]). No stored `execute` runs it, so it names no accounts.
    pub(crate) fn stated_action(action: Versioned<'_>) -> Result<Self, PlanError> {
        let data = StoredExecute::of_intent(action.bytes)?;

        Ok(Self { data, versions: action.versions, indexes: None, accounts: Vec::new() })
    }

    /// The call that a stored transaction already holds.
    pub(crate) fn stored(call: Versioned<'_>) -> Self {
        Self { data: call.bytes.to_vec(), versions: call.versions, indexes: None, accounts: Vec::new() }
    }

    pub(crate) fn call(&self) -> Versioned<'_> {
        Versioned { versions: self.versions, bytes: &self.data }
    }

    /// Reads the indexes from the version documents, once the chain holds them.
    pub(crate) fn read_indexes<C: Chain>(&mut self, chain: &C) -> Result<(), PlanError> {
        let interface = Interface::parse_published(read_version(chain, &self.versions.interface)?)?;
        let implementation = Implementation::parse_published(read_version(chain, &self.versions.implementation)?)?;
        self.indexes = Some([
            index_address(DocumentKind::Interface, interface.id())?,
            index_address(DocumentKind::Implementation, implementation.id())?,
        ]);

        Ok(())
    }

    fn bytes(&self) -> Result<Vec<u8>, PlanError> {
        let accounts: Vec<AccountMetaV1> =
            self.accounts.iter().map(|meta| AccountMetaV1 { address: meta.address, role: meta.role.into() }).collect();

        Ok(NestedCallView { data: &self.data, accounts: &accounts }.bytes()?)
    }

    /// The two indexes and the two versions of the stored step, which end the accounts of the
    /// outer step.
    pub(crate) fn documents(&self) -> Result<[Address; 4], PlanError> {
        let [interface_index, implementation_index] = self.indexes.ok_or(PlanError::Unresolved)?;

        Ok([interface_index, implementation_index, self.versions.interface, self.versions.implementation])
    }
}

/// The nested calls as a borsh `Vec<u8>`, which a builder takes as `{builder.nestedCall}`. A step
/// with none passes no bytes.
pub(crate) fn as_borsh(nested: &[NestedCall]) -> Result<Vec<u8>, PlanError> {
    if nested.is_empty() {
        return Ok(Vec::new());
    }

    let bytes = bytes(nested)?;
    let len = u32::try_from(bytes.len()).map_err(|_| PlanError::too_long(bytes.len()))?;

    Ok([&len.to_le_bytes()[..], &bytes].concat())
}

/// The nested calls as a step holds them.
pub(crate) fn bytes(nested: &[NestedCall]) -> Result<Vec<u8>, PlanError> {
    Ok(nested.iter().map(NestedCall::bytes).collect::<Result<Vec<_>, _>>()?.concat())
}

/// The nested text of a step, or the accounts that it still needs.
pub(crate) enum NestedText {
    Missing(Vec<Address>),
    Rendered(RenderedNested),
}

/// The joined texts of the nested calls, which are `None` when the recipe names no nested call, and
/// the mints and the organizations that they read.
#[derive(Default)]
pub(crate) struct RenderedNested {
    pub(crate) text: Option<String>,
    pub(crate) accounts: Vec<Address>,
}

/// What names the nested calls of a step.
#[derive(Clone, Copy)]
pub(crate) struct NestingStep<'n, 'a> {
    pub(crate) recipe: &'n Recipe<'a>,
    pub(crate) outputs: &'n [u8],
    /// Each stored `execute` with its version accounts, in the order of the intent outputs. An intent
    /// output with no call names a stored message of another form.
    pub(crate) calls: &'n [Versioned<'n>],
}

enum NamedMessage<'n> {
    Execute(Versioned<'n>),
    Unchecked([u8; 32]),
}

impl<'n> NestingStep<'n, '_> {
    /// `names` are the outer message's. [`Column::Display`] renders each nested intent's display.
    pub(crate) fn text<C: Chain>(&self, chain: &C, names: Names<'_>, column: Column) -> Result<NestedText, PlanError> {
        let texts = self.messages()?.into_iter().map(|message| match message {
            NamedMessage::Execute(call) => self.stored_text(call, chain, names, column),
            NamedMessage::Unchecked(hash) => {
                Ok(NestedText::Rendered(RenderedNested { text: Some(unchecked_text(&hash, column)), accounts: vec![] }))
            }
        });

        texts.collect::<Result<Vec<_>, _>>().map(|texts| joined(texts, column))
    }

    /// The stored messages that the recipe names, in order. Fails when a call is not one of them.
    fn messages(&self) -> Result<Vec<NamedMessage<'n>>, PlanError> {
        let hashes = intent_outputs(self.recipe, self.outputs)?;

        if let Some(stated) = self.recipe.stated_intent()? {
            let states = |call: &Versioned<'_>| -> Result<bool, PlanError> {
                Ok(StoredExecute::parse(call.bytes)?.step().intent == stated.bytes && call.versions == stated.versions)
            };
            let call = match self.calls {
                [] => Err(PlanError::NoNestedCall),
                [call] if states(call)? => Ok(*call),
                _ => Err(PlanError::NestedCallDiffers),
            }?;

            if hashes.is_empty() {
                return Ok(vec![NamedMessage::Execute(call)]);
            }
        }

        let mut calls = self.calls.iter().copied().peekable();
        let messages = hashes
            .into_iter()
            .map(|hash| match calls.next_if(|call| execute_output(call) == hash) {
                Some(call) => NamedMessage::Execute(call),
                None => NamedMessage::Unchecked(hash),
            })
            .collect();

        calls.next().is_none().then_some(messages).ok_or(PlanError::NestedCallDiffers)
    }
}

/// A display is one line, so its texts take a separator that a page keeps.
fn joined(texts: Vec<NestedText>, column: Column) -> NestedText {
    let separator = match column {
        Column::Display => "; ",
        Column::Message => "\n",
    };

    let (mut missing, mut rendered, mut accounts) = (Vec::new(), Vec::new(), Vec::new());

    for text in texts {
        match text {
            NestedText::Missing(addresses) => missing.extend(addresses),
            NestedText::Rendered(nested) => {
                rendered.extend(nested.text);
                accounts.extend(nested.accounts);
            }
        }
    }

    match missing.is_empty() {
        true => NestedText::Rendered(RenderedNested {
            text: (!rendered.is_empty()).then(|| rendered.join(separator)),
            accounts,
        }),
        false => NestedText::Missing(missing),
    }
}

/// A title takes only the line that names the message.
fn unchecked_text(output: &[u8; 32], column: Column) -> String {
    let text = unchecked_message_text(output);

    match column {
        Column::Display => text.lines().next().unwrap_or_default().to_owned(),
        Column::Message => text,
    }
}

/// The intent output of a vote on `call`.
fn execute_output(call: &Versioned<'_>) -> [u8; 32] {
    StoredCall::Execute { data: call.bytes, versions: &call.versions }.output()
}

impl NestingStep<'_, '_> {
    fn stored_text<C: Chain>(
        &self,
        call: Versioned<'_>,
        chain: &C,
        names: Names<'_>,
        column: Column,
    ) -> Result<NestedText, PlanError> {
        let stored = StoredExecute::parse(call.bytes)?;
        let missing = absent(chain, [call.versions.interface, call.versions.implementation]);

        if !missing.is_empty() {
            return Ok(NestedText::Missing(missing));
        }

        let nested = NestedIntent {
            interface: read_version(chain, &call.versions.interface)?,
            implementation: read_version(chain, &call.versions.implementation)?,
            intent: stored.step().intent,
            outputs: self.outputs_of(&stored)?,
        };

        rendered(&nested, chain, names, column)
    }

    /// A static recipe that states an intent stores no `execute`, so nothing checks the outputs of
    /// its call later. The call states none, and its text prints them as unmeasured.
    fn outputs_of<'s>(&self, stored: &StoredExecute<'s>) -> Result<OutputValues<'s>, PlanError> {
        let unstored =
            self.recipe.stated_intent()?.is_some() && self.recipe.implementation().recipe()? == RecipeKind::Static;

        match unstored {
            true if stored.states_only_its_intent() => Ok(OutputValues::Unmeasured),
            true => Err(PlanError::NestedCallDiffers),
            false => Ok(OutputValues::Stated(stored.step().outputs)),
        }
    }
}

fn rendered<C: Chain>(
    nested: &NestedIntent<'_>,
    chain: &C,
    names: Names<'_>,
    column: Column,
) -> Result<NestedText, PlanError> {
    let accounts = amount_mints(nested, chain)?;
    let missing = absent(chain, accounts.iter().copied());

    if !missing.is_empty() {
        return Ok(NestedText::Missing(missing));
    }

    let text = match column {
        Column::Display => nested_intent_display(nested, chain, names)?,
        Column::Message => nested_intent_text(nested, chain, names)?,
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

    Ok(match nested.outputs {
        OutputValues::Stated(outputs) if !outputs.is_empty() => values.amount_mints()?,
        OutputValues::Stated(_) | OutputValues::Unmeasured => values.input_mints()?,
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
    let nested = NestedIntent { interface, implementation, intent, outputs: OutputValues::Stated(&[]) };
    let missing = absent(chain, amount_mints(&nested, chain)?);

    if !missing.is_empty() {
        return Ok(StoredDisplay::Fetch(missing));
    }

    Ok(StoredDisplay::Rendered(nested_intent_display(&nested, chain, Names::default())?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::{account, definition_text, publishers, DEFINITIONS};
    use crate::{Account, AccountMap, TOKEN_PROGRAM};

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
        let read = definition_text;
        let mut catalog = publishers().compile_read_definitions(std::path::Path::new(DEFINITIONS));
        let interface = catalog.compile_interface(&read("interfaces/vault/deposit")).unwrap().bytes.clone();
        let implementation =
            catalog.compile_implementation(&read("implementations/kamino/lend/vault/deposit")).unwrap().bytes.clone();
        let intent = json!({
            "spec": "intents@1", "kind": "intent",
            "interface": "solana.org/vault.deposit@^1", "implementation": "chewing.glass/kamino.lend.vault.deposit@^1",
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

    #[test]
    fn a_display_joins_its_texts_on_one_line() {
        let text = |column| {
            let texts = ["Send 1 SOL", "Send 2 SOL"]
                .map(|text| NestedText::Rendered(RenderedNested { text: Some(text.to_owned()), accounts: vec![] }));

            match joined(texts.into(), column) {
                NestedText::Rendered(nested) => nested.text,
                NestedText::Missing(_) => None,
            }
        };

        assert_eq!(text(Column::Display).as_deref(), Some("Send 1 SOL; Send 2 SOL"));
        assert_eq!(text(Column::Message).as_deref(), Some("Send 1 SOL\nSend 2 SOL"));
    }
}
