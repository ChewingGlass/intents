//! The intents of a page of landed transactions, rendered together. Each round reads every account
//! that any call still needs in one `getMultipleAccounts`, through the cache, so a page costs at
//! most [`MAX_RENDER_ROUNDS`] reads however many intents it holds.

use serde_json::{json, Value};

use intents_chain::{CachedRpc, Freshness};
use intents_compiler::{decompile_intent_without_nested, IntentDocumentBytes, Organizations};
use intents_planner::{render_landed_call, AccountMap, LandedCall, LandedCallStep, Name, RenderedCall, Reviewer};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, Interface};

use crate::registry::version_document;
use crate::ServiceError;

/// A call reads its versions first, then the accounts that its recipe resolves, its mints, and
/// the signer's book. A stored `execute` takes a round for each level.
pub const MAX_RENDER_ROUNDS: usize = 6;

/// A registry call that holds an intent. `by_verifier` is set when the call ran inside the `Verify`
/// of a Vector text verifier in a transaction that landed. The verifier checked the owner's
/// signature over the text that it built from this intent.
#[derive(Clone)]
pub struct IntentCall<'d> {
    pub call: LandedCall<'d>,
    pub by_verifier: bool,
}

/// The decoded calls of each transaction, in order.
pub fn page_calls<'d>(transactions: &[Vec<Result<IntentCall<'d>, String>>]) -> Vec<IntentCall<'d>> {
    transactions.iter().flatten().filter_map(|call| call.as_ref().ok()).cloned().collect()
}

/// Each call's intent as JSON, its text, and its display, in the order of `calls`.
/// `display_names` are labels that only the displays print, after the signer's own. A text prints
/// the own labels of a call's principal only when `reviewer` holds it, so a payment that another
/// bunker sends does not read as one from the wallet of the history.
pub async fn render_page(
    chain: &CachedRpc,
    calls: &[IntentCall<'_>],
    display_names: &[Name],
    reviewer: Reviewer<'_>,
) -> Result<Vec<Value>, ServiceError> {
    let mut accounts = AccountMap::default();
    let mut results: Vec<Option<Result<RenderedCall, String>>> = vec![None; calls.len()];
    let mut missing = version_accounts(calls);

    for _ in 0..MAX_RENDER_ROUNDS {
        if !missing.is_empty() {
            let fetched = chain.accounts(&missing, Freshness::Published).await?;
            accounts.insert_fetched(&missing, fetched);
        }

        missing = Vec::new();

        for (page, result) in calls.iter().zip(results.iter_mut()).filter(|(_, result)| result.is_none()) {
            match render_landed_call(&page.call, &accounts, display_names, reviewer) {
                Ok(LandedCallStep::Fetch(addresses)) => missing.extend(addresses),
                Ok(LandedCallStep::Done(rendered)) => *result = Some(Ok(*rendered)),
                Err(error) => *result = Some(Err(error.to_string())),
            }
        }

        missing.sort_unstable_by_key(|address| address.0);
        missing.dedup();

        if missing.is_empty() {
            break;
        }
    }

    let publishers = unread(publishers(calls, &accounts), &accounts);
    if !publishers.is_empty() {
        let fetched = chain.accounts(&publishers, Freshness::Published).await?;
        accounts.insert_fetched(&publishers, fetched);
    }

    let rendered: Vec<Result<RenderedCall, String>> = results
        .into_iter()
        .map(|result| result.unwrap_or_else(|| Err("the text needs more reads than a page allows".to_owned())))
        .collect();

    Ok(calls
        .iter()
        .zip(rendered)
        .map(|(page, rendered)| {
            let labels_signed = labels_covered(page.by_verifier);
            let rendered = rendered.and_then(|rendered| {
                as_signed(&page.call, rendered, &accounts, display_names, labels_signed, reviewer)
            });

            intent_json(&page.call, rendered, &accounts, page.by_verifier)
        })
        .collect())
}

/// What the signature of a call covers of today's labels. A Vector verifier checked a text that the
/// chain no longer holds: the nonce that the text names moved with the transaction, so the service
/// cannot rebuild the signed text and cannot tell whether a label changed since. Such a call covers
/// no label.
pub(super) fn labels_covered(by_verifier: bool) -> Option<bool> {
    by_verifier.then_some(false)
}

/// The call rendered with the labels of today's book. `labels_signed` is `Some(false)` when no
/// signature that the service can check covers the text with these labels. An entry can have
/// changed after signing. Then the call renders with no book, so no label of today's book prints in
/// place of an address. A call that cannot render without the labels is an error, never the
/// labeled text.
pub(super) fn as_signed(
    call: &LandedCall<'_>,
    rendered: RenderedCall,
    accounts: &AccountMap,
    names: &[Name],
    labels_signed: Option<bool>,
    reviewer: Reviewer<'_>,
) -> Result<RenderedCall, String> {
    if labels_signed != Some(false) {
        return Ok(rendered);
    }

    match render_landed_call(&call.without_book(), accounts, names, reviewer) {
        Ok(LandedCallStep::Done(rendered)) => Ok(*rendered),
        Ok(LandedCallStep::Fetch(_)) | Err(_) => {
            Err("the text cannot render without the labels of today's book".to_owned())
        }
    }
}

/// The version accounts of every call, which every render and every intent's JSON reads.
fn version_accounts(calls: &[IntentCall<'_>]) -> Vec<Address> {
    let versions = calls.iter().filter_map(|page| page.call.versions().ok());
    let mut addresses: Vec<Address> =
        versions.flat_map(|versions| [versions.interface, versions.implementation]).collect();

    addresses.sort_unstable_by_key(|address| address.0);
    addresses.dedup();
    addresses
}

/// The publishers of the documents of every call, which each intent's JSON names by organization.
fn publishers(calls: &[IntentCall<'_>], accounts: &AccountMap) -> Vec<Address> {
    let mut publishers: Vec<Address> = calls
        .iter()
        .filter_map(|page| documents(&page.call, accounts).ok())
        .flat_map(|documents| documents.publishers)
        .collect();

    publishers.sort_unstable_by_key(|address| address.0);
    publishers.dedup();
    publishers
}

fn unread(addresses: Vec<Address>, accounts: &AccountMap) -> Vec<Address> {
    addresses.into_iter().filter(|address| accounts.get(address).is_none()).collect()
}

/// A call's two documents, read from its version accounts, and their publishers.
struct CallDocuments {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    publishers: [Address; 2],
}

fn documents(call: &LandedCall<'_>, accounts: &AccountMap) -> Result<CallDocuments, String> {
    let versions = call.versions().map_err(|error| error.to_string())?;
    let document = |kind, address: &Address| {
        version_document(kind, address, accounts.get(address).cloned()).map_err(|error| error.message)
    };
    let interface = document(DocumentKind::Interface, &versions.interface)?;
    let implementation = document(DocumentKind::Implementation, &versions.implementation)?;
    let publishers = [
        Interface::parse(&interface).map_err(|error| error.to_string())?.id().publisher,
        Implementation::parse(&implementation).map_err(|error| error.to_string())?.id().publisher,
    ];

    Ok(CallDocuments { interface, implementation, publishers })
}

/// `{ interface, implementation, inputs, options, message, display, signed }`. `message` is the
/// intent's part of the text that the owner signed. `signed` is set for a call that `by_verifier`
/// names, whose text the chain checked. An intent that does not render holds `error`.
pub(super) fn intent_json(
    call: &LandedCall<'_>,
    rendered: Result<RenderedCall, String>,
    accounts: &AccountMap,
    by_verifier: bool,
) -> Value {
    let mut intent = decompiled(call, accounts).unwrap_or_else(|error| json!({ "decodeError": error }));
    let Some(fields) = intent.as_object_mut() else { return intent };

    match rendered {
        Ok(rendered) => {
            fields.insert("message".to_owned(), Value::from(rendered.part.text()));
            fields.insert("display".to_owned(), Value::from(rendered.display));
            fields.insert("signed".to_owned(), by_verifier.then_some(true).map_or(Value::Null, Value::from));
        }
        Err(error) => {
            fields.insert("error".to_owned(), Value::from(error));
        }
    }

    intent
}

/// The intent with its interface and implementation by name and version, and its inputs by name. An
/// input that reads an earlier intent is the reference that a plan request holds. An input that holds
/// a nested intent is left out, and the text shows that intent.
fn decompiled(call: &LandedCall<'_>, accounts: &AccountMap) -> Result<Value, String> {
    let CallDocuments { interface, implementation, publishers } = documents(call, accounts)?;
    let organizations: Organizations = publishers
        .into_iter()
        .filter_map(|publisher| {
            let name = crate::resources::organization_name(&accounts.get(&publisher)?.data)?;

            Some((publisher, name))
        })
        .collect();
    let documents = IntentDocumentBytes { interface: &interface, implementation: &implementation };

    let mut intent =
        decompile_intent_without_nested(call.intent(), documents, &organizations).map_err(|error| error.to_string())?;

    if let Some(inputs) = intent.get_mut("inputs").and_then(Value::as_object_mut) {
        inputs.extend(references(call, &interface, accounts)?);
    }

    Ok(intent)
}

/// Each chained input by name, as `{ "from": { "intent", "output" } }`.
fn references(call: &LandedCall<'_>, interface: &[u8], accounts: &AccountMap) -> Result<Vec<(String, Value)>, String> {
    let texts = call.chained_texts(accounts).map_err(|error| error.to_string())?;
    let texts = texts.ok_or("the interface of an earlier intent is not on the chain")?;
    let interface = Interface::parse(interface).map_err(|error| error.to_string())?;
    let inputs = interface.inputs().map_err(|error| error.to_string())?;

    texts
        .into_iter()
        .map(|text| {
            let input = inputs.get(usize::from(text.input)).ok_or("a chained input is not in the interface")?;
            let name = interface.text(input.name).map_err(|error| error.to_string())?;
            let name = std::str::from_utf8(name).map_err(|error| error.to_string())?;

            Ok((name.to_owned(), json!({ "from": { "intent": text.step, "output": text.output } })))
        })
        .collect()
}
