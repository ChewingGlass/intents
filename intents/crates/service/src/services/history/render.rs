//! The intents of a page of landed transactions, rendered together. Each round reads every account
//! that any call still needs in one `getMultipleAccounts`, through the cache, so a page costs at
//! most [`MAX_RENDER_ROUNDS`] reads however many intents it holds.

use serde_json::{json, Value};

use sdp_intents_chain::{CachedRpc, Freshness};
use sdp_intents_client::bunker::{SignedForm, TextSignature, BUNKER_PROGRAM};
use sdp_intents_compiler::{decompile_intent, IntentDocumentBytes, Organizations};
use sdp_intents_planner::{
    render_landed_call, render_legacy_landed_call, AccountMap, CallAuthorization, LandedCall, LandedCallStep, Name,
    RenderedCall,
};
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind};
use sdp_intents_spec::{Address, Intent};

use super::bunker::{BunkerExecute, BunkerSigned};
use crate::owner_signature::OwnerKey;
use crate::registry::VersionChoice;
use crate::ServiceError;

/// A call reads its versions first, then the accounts that its recipe resolves, its mints, and
/// the signer's book. Nested witnesses take a round each.
pub const MAX_RENDER_ROUNDS: usize = 6;

/// A registry call that holds an intent, and the bunker's `execute` that made it.
pub struct IntentCall<'d> {
    pub call: LandedCall<'d>,
    pub bunker: Option<BunkerExecute>,
}

/// A call of a page, and the position of the call whose owner's signature covers the labels that it
/// prints: its own, or the call whose witness holds its intent.
pub struct PageCall<'d> {
    pub call: LandedCall<'d>,
    labeled_by: usize,
    bunker: Option<BunkerExecute>,
}

/// The calls of each transaction, in order. A call that holds no labels takes those of the call in
/// its transaction whose witness holds its intent ([`LandedCall::with_labels_of`]).
pub fn page_calls<'d>(transactions: &[Vec<Result<IntentCall<'d>, String>>]) -> Vec<PageCall<'d>> {
    let decoded: Vec<Vec<&IntentCall<'d>>> =
        transactions.iter().map(|calls| calls.iter().filter_map(|call| call.as_ref().ok()).collect()).collect();
    let starts = decoded.iter().scan(0usize, |next, calls| {
        let start = *next;
        *next = next.saturating_add(calls.len());

        Some(start)
    });

    decoded
        .iter()
        .zip(starts)
        .flat_map(|(calls, start)| {
            calls.iter().enumerate().map(move |(at, intent_call)| {
                let call = &intent_call.call;
                let parent = calls.iter().map(|parent| &parent.call).position(|parent| {
                    call.book().is_none() && parent.book().is_some() && parent.witnesses_intent(call.intent())
                });
                let labeled =
                    parent.and_then(|parent| calls.get(parent)).map(|parent| call.with_labels_of(&parent.call));

                PageCall {
                    call: labeled.unwrap_or_else(|| call.clone()),
                    labeled_by: start.saturating_add(parent.unwrap_or(at)),
                    bunker: intent_call.bunker.clone(),
                }
            })
        })
        .collect()
}

/// Each call's intent as JSON, its text, and its display, in the order of `calls`.
/// `display_names` are labels that only the displays print, after the signer's own. `cluster` is
/// the cluster that a bunker's suffix names.
pub async fn render_page(
    chain: &CachedRpc,
    calls: &[PageCall<'_>],
    display_names: &[Name],
    cluster: &str,
) -> Result<Vec<Value>, ServiceError> {
    let mut accounts = AccountMap::default();
    let mut results: Vec<Option<Result<RenderedCall, String>>> = vec![None; calls.len()];
    let mut missing = documents_and_publishers(calls);

    for _ in 0..MAX_RENDER_ROUNDS {
        if !missing.is_empty() {
            let fetched = chain.accounts(&missing, Freshness::Published).await?;
            accounts.insert_fetched(&missing, fetched);
        }

        missing = Vec::new();

        for (page, result) in calls.iter().zip(results.iter_mut()).filter(|(_, result)| result.is_none()) {
            match render_landed_call(&page.call, &accounts, display_names) {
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

    let rendered: Vec<Result<EraRendered, String>> = results
        .into_iter()
        .zip(calls)
        .map(|(result, page)| {
            let rendered = result.unwrap_or_else(|| Err("the text needs more reads than a page allows".to_owned()));

            rendered.map(|rendered| legacy_if_signed(&page.call, rendered, &accounts, display_names))
        })
        .collect();
    let bunkers: Vec<Option<BunkerSigned>> = calls
        .iter()
        .map(|page| page.bunker.as_ref().and_then(|bunker| bunker.signed(&page.call, &accounts, cluster)))
        .collect();
    let authorizations: Vec<Option<CallAuthorization<'_>>> = calls
        .iter()
        .zip(&bunkers)
        .map(|(page, bunker)| {
            page.call.authorization.clone().or_else(|| bunker.as_ref().map(BunkerSigned::authorization))
        })
        .collect();
    let owner_keys: Vec<Option<OwnerKey>> = calls
        .iter()
        .zip(&bunkers)
        .map(|(page, bunker)| match &page.call.authorization {
            Some(legacy) => Some(OwnerKey::Ed25519(legacy.owner)),
            None => bunker.as_ref().map(|bunker| bunker.owner_key.clone()),
        })
        .collect();
    let signers: Vec<Option<Signer<'_, '_>>> = authorizations
        .iter()
        .zip(&owner_keys)
        .map(|(authorization, key)| Some(Signer { authorization: authorization.as_ref()?, key: key.as_ref()? }))
        .collect();
    let verified: Vec<Option<bool>> = signers
        .iter()
        .zip(&rendered)
        .map(|(signer, rendered)| {
            let rendered = rendered.as_ref().ok()?;

            SignedText::by(&rendered.rendered.text, signer.as_ref()).verified
        })
        .collect();

    Ok(calls
        .iter()
        .zip(rendered)
        .zip(&signers)
        .map(|((page, rendered), signer)| {
            let labels_signed = verified.get(page.labeled_by).copied().flatten();
            let rendered =
                rendered.map(|rendered| as_signed(&page.call, rendered, &accounts, display_names, labels_signed));

            intent_json(&page.call, rendered, &accounts, signer.as_ref())
        })
        .collect())
}

/// The rules that a bunker text in history was signed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Era {
    Current,
    /// Before `Commitment v1:`.
    Legacy,
}

/// A call rendered under the rules of its era.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EraRendered {
    pub(super) rendered: RenderedCall,
    pub(super) era: Era,
}

fn render_in(call: &LandedCall<'_>, accounts: &AccountMap, names: &[Name], era: Era) -> Option<RenderedCall> {
    let rendered = match era {
        Era::Current => render_landed_call(call, accounts, names),
        Era::Legacy => render_legacy_landed_call(call, accounts, names),
    };

    match rendered {
        Ok(LandedCallStep::Done(rendered)) => Some(*rendered),
        Ok(LandedCallStep::Fetch(_)) | Err(_) => None,
    }
}

/// The call under the rules from before `Commitment v1:` when only those rules match the owner's
/// signature. A text of that era states nothing that tells it from a current one.
pub(super) fn legacy_if_signed(
    call: &LandedCall<'_>,
    rendered: RenderedCall,
    accounts: &AccountMap,
    names: &[Name],
) -> EraRendered {
    let signed = |rendered: &RenderedCall| SignedText::of(&rendered.text, call.authorization.as_ref()).verified;
    let legacy = (signed(&rendered) == Some(false))
        .then(|| render_in(call, accounts, names, Era::Legacy))
        .flatten()
        .filter(|legacy| signed(legacy) == Some(true));

    match legacy {
        Some(legacy) => EraRendered { rendered: legacy, era: Era::Legacy },
        None => EraRendered { rendered, era: Era::Current },
    }
}

/// The call rendered with the entries that its hints name in today's book. `labels_signed` tells
/// whether the owner's signature covers the text that holds these labels. When it fails, an entry
/// changed after signing. Then the call renders with no hinted entry, so no label of today's book
/// prints in place of an address.
pub(super) fn as_signed(
    call: &LandedCall<'_>,
    rendered: EraRendered,
    accounts: &AccountMap,
    names: &[Name],
    labels_signed: Option<bool>,
) -> RenderedCall {
    if labels_signed != Some(false) {
        return rendered.rendered;
    }

    render_in(&call.without_hints(), accounts, names, rendered.era).unwrap_or(rendered.rendered)
}

/// The version accounts and the publishers of every call, which every render and every intent's
/// JSON reads.
fn documents_and_publishers(calls: &[PageCall<'_>]) -> Vec<Address> {
    let wallet_lookups = calls.iter().filter_map(|page| page.bunker.as_ref().map(|bunker| bunker.wallet_lookup));
    let owner_keys = calls
        .iter()
        .filter_map(|page| page.bunker.as_ref().map(|bunker| bunker.owner_key))
        .filter(|owner_key| *owner_key != BUNKER_PROGRAM);
    let mut addresses: Vec<Address> = calls
        .iter()
        .filter_map(|page| Intent::parse(page.call.intent()).ok())
        .flat_map(|intent| {
            let ids = [
                (DocumentKind::Interface, *intent.interface()),
                (DocumentKind::Implementation, *intent.implementation()),
            ];

            ids.into_iter().flat_map(|(kind, id)| [version(kind, &id).address().ok(), Some(id.publisher)])
        })
        .flatten()
        .chain(wallet_lookups)
        .chain(owner_keys)
        .collect();

    addresses.sort_unstable_by_key(|address| address.0);
    addresses.dedup();
    addresses
}

fn version(kind: DocumentKind, id: &DocumentIdV1) -> VersionChoice {
    VersionChoice { kind, organization: id.publisher, name_hash: id.name_hash, version: id.version }
}

/// `{ interface, implementation, inputs, options, message, display, signed }`. `message` is the
/// text that the owner signed. `signed` tells whether the owner's signature covers it, for a call
/// that holds one. An intent that does not render holds `error`.
fn intent_json(
    call: &LandedCall<'_>,
    rendered: Result<RenderedCall, String>,
    accounts: &AccountMap,
    signer: Option<&Signer<'_, '_>>,
) -> Value {
    let mut intent = decompiled(call, accounts).unwrap_or_else(|error| json!({ "decodeError": error }));
    let Some(fields) = intent.as_object_mut() else { return intent };

    match rendered {
        Ok(rendered) => {
            let signed = SignedText::by(&rendered.text, signer);

            fields.insert("message".to_owned(), Value::from(signed.text));
            fields.insert("display".to_owned(), Value::from(rendered.display));
            fields.insert("signed".to_owned(), signed.verified.map_or(Value::Null, Value::from));
        }
        Err(error) => {
            fields.insert("error".to_owned(), Value::from(error));
        }
    }

    intent
}

/// The intent with its interface and implementation by name and version, and its inputs by name.
fn decompiled(call: &LandedCall<'_>, accounts: &AccountMap) -> Result<Value, String> {
    let intent = Intent::parse(call.intent()).map_err(|error| error.to_string())?;
    let document = |kind, id: &DocumentIdV1| {
        let version = version(kind, id);
        let account = version.address().ok().and_then(|address| accounts.get(&address).cloned());

        version.document(account).map_err(|error| error.message)
    };
    let interface = document(DocumentKind::Interface, intent.interface())?;
    let implementation = document(DocumentKind::Implementation, intent.implementation())?;
    let organizations: Organizations = [intent.interface().publisher, intent.implementation().publisher]
        .into_iter()
        .filter_map(|publisher| {
            let name = crate::resources::organization_name(&accounts.get(&publisher)?.data)?;

            Some((publisher, name))
        })
        .collect();
    let documents = IntentDocumentBytes { interface: &interface, implementation: &implementation };

    decompile_intent(call.intent(), documents, &organizations).map_err(|error| error.to_string())
}

/// An owner's authorization of a call, and the owner's key that verifies it.
pub(super) struct Signer<'a, 'd> {
    pub(super) authorization: &'a CallAuthorization<'d>,
    pub(super) key: &'a OwnerKey,
}

/// The text that the owner signed: the intent's part, then an authorization's suffix.
pub(super) struct SignedText {
    pub(super) text: String,
    /// Whether the owner's signature covers the text, for a call that holds one.
    pub(super) verified: Option<bool>,
}

impl SignedText {
    /// The text of a registry's legacy authorization, whose owner is an Ed25519 key.
    pub(super) fn of(part: &str, authorization: Option<&CallAuthorization<'_>>) -> Self {
        let key = authorization.map(|authorization| OwnerKey::Ed25519(authorization.owner));
        let signer = authorization.zip(key.as_ref()).map(|(authorization, key)| Signer { authorization, key });

        Self::by(part, signer.as_ref())
    }

    pub(super) fn by(part: &str, signer: Option<&Signer<'_, '_>>) -> Self {
        let Some(Signer { authorization, key }) = signer else {
            return Self { text: part.to_owned(), verified: None };
        };

        let content = [part.as_bytes(), authorization.suffix];
        let verified = SignedForm::parse(authorization.envelope)
            .map_err(|error| error.to_string())
            .and_then(|form| key.verifies(&TextSignature { signature: authorization.signature, form }, &content));

        Self {
            verified: Some(verified.unwrap_or(false)),
            text: String::from_utf8_lossy(&content.concat()).into_owned(),
        }
    }
}
