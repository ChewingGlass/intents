//! The intents of a page of landed transactions, rendered together. Each round reads every account
//! that any call still needs in one `getMultipleAccounts`, through the cache, so a page costs at
//! most [`MAX_RENDER_ROUNDS`] reads however many intents it holds.

use serde_json::{json, Value};

use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_chain::{CachedRpc, Freshness};
use sdp_intents_compiler::{decompile_intent, IntentDocumentBytes, Organizations};
use sdp_intents_owner_schemes::Ed25519;
use sdp_intents_planner::{
    render_landed_call, render_legacy_landed_call, AccountMap, CallAuthorization, LandedCall, LandedCallStep, Name,
    RenderedCall,
};
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind};
use sdp_intents_spec::{Address, Intent};

use crate::registry::VersionChoice;
use crate::ServiceError;

/// A call reads its versions first, then the accounts that its recipe resolves, its mints, and
/// the signer's book. Nested witnesses take a round each.
pub const MAX_RENDER_ROUNDS: usize = 6;

/// A registry call that holds an intent. `by_verifier` is set when the call ran inside the `Verify`
/// of a Vector text verifier in a transaction that landed. The verifier checked the owner's
/// signature over the text that it built from this intent.
pub struct IntentCall<'d> {
    pub call: LandedCall<'d>,
    pub by_verifier: bool,
}

/// A call of a page, and the position of the call whose owner's signature covers the labels that it
/// prints: its own, or the call whose witness holds its intent.
pub struct PageCall<'d> {
    pub call: LandedCall<'d>,
    labeled_by: usize,
    by_verifier: bool,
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
                    by_verifier: intent_call.by_verifier,
                }
            })
        })
        .collect()
}

/// Each call's intent as JSON, its text, and its display, in the order of `calls`.
/// `display_names` are labels that only the displays print, after the signer's own.
pub async fn render_page(
    chain: &CachedRpc,
    calls: &[PageCall<'_>],
    display_names: &[Name],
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
    let labels_covered: Vec<Option<bool>> = calls
        .iter()
        .zip(&rendered)
        .map(|(page, rendered)| {
            let rendered = rendered.as_ref().ok()?;

            SignedText::by(&rendered.rendered.text, page.call.authorization.as_ref()).labels_covered(page.by_verifier)
        })
        .collect();

    Ok(calls
        .iter()
        .zip(rendered)
        .map(|(page, rendered)| {
            let labels_signed = labels_covered.get(page.labeled_by).copied().flatten();
            let rendered =
                rendered.and_then(|rendered| as_signed(&page.call, rendered, &accounts, display_names, labels_signed));

            intent_json(&page.call, rendered, &accounts, page.by_verifier)
        })
        .collect())
}

/// The rules that a text in history was signed under.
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
    let signed = |rendered: &RenderedCall| SignedText::by(&rendered.text, call.authorization.as_ref()).verified;
    let legacy = (signed(&rendered) == Some(false))
        .then(|| render_in(call, accounts, names, Era::Legacy))
        .flatten()
        .filter(|legacy| signed(legacy) == Some(true));

    match legacy {
        Some(legacy) => EraRendered { rendered: legacy, era: Era::Legacy },
        None => EraRendered { rendered, era: Era::Current },
    }
}

/// The call rendered with the entries that its hints name in today's book. `labels_signed` is
/// `Some(false)` when no signature that the service can check covers the text with these labels. An
/// entry can have changed after signing. Then the call renders with no hinted entry, so no label
/// of today's book prints in place of an address. A call that cannot render without the labels is
/// an error, never the labeled text.
pub(super) fn as_signed(
    call: &LandedCall<'_>,
    rendered: EraRendered,
    accounts: &AccountMap,
    names: &[Name],
    labels_signed: Option<bool>,
) -> Result<RenderedCall, String> {
    if labels_signed != Some(false) {
        return Ok(rendered.rendered);
    }

    render_in(&call.without_hints(), accounts, names, rendered.era)
        .ok_or_else(|| "the text cannot render without the labels of today's book".to_owned())
}

/// The version accounts and the publishers of every call, which every render and every intent's
/// JSON reads.
fn documents_and_publishers(calls: &[PageCall<'_>]) -> Vec<Address> {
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
        .collect();

    addresses.sort_unstable_by_key(|address| address.0);
    addresses.dedup();
    addresses
}

fn version(kind: DocumentKind, id: &DocumentIdV1) -> VersionChoice {
    VersionChoice { kind, organization: id.publisher, name_hash: id.name_hash, version: id.version }
}

/// `{ interface, implementation, inputs, options, message, display, signed }`. `message` is the
/// intent's part of the text that the owner signed. `signed` tells whether the owner's signature
/// covers it: the service checks a legacy authorization, and the chain checked a call that
/// `by_verifier` names. An intent that does not render holds `error`.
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
            let signed = SignedText::by(&rendered.text, call.authorization.as_ref());
            let verified = signed.verified.or(by_verifier.then_some(true));

            fields.insert("message".to_owned(), Value::from(signed.text));
            fields.insert("display".to_owned(), Value::from(rendered.display));
            fields.insert("signed".to_owned(), verified.map_or(Value::Null, Value::from));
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

/// The text that the owner signed: the intent's part, then an authorization's suffix.
pub(super) struct SignedText {
    pub(super) text: String,
    /// Whether the owner's signature covers the text, for a call that holds one.
    pub(super) verified: Option<bool>,
}

impl SignedText {
    /// What the signature of the call covers of today's labels. A legacy authorization covers them
    /// when it verifies. A Vector verifier checked a text that the chain no longer holds: the
    /// nonce that the text names moved with the transaction, so the service cannot rebuild the
    /// signed text and cannot tell whether a label changed since. Such a call covers no label.
    pub(super) fn labels_covered(&self, by_verifier: bool) -> Option<bool> {
        self.verified.or(by_verifier.then_some(false))
    }

    /// The text of a registry's legacy authorization, whose owner is an Ed25519 key.
    pub(super) fn by(part: &str, authorization: Option<&CallAuthorization<'_>>) -> Self {
        let Some(authorization) = authorization else {
            return Self { text: part.to_owned(), verified: None };
        };

        let content = [part.as_bytes(), authorization.suffix];
        let verified = SignedForm::parse(authorization.envelope).map_err(|error| error.to_string()).and_then(|form| {
            let message = form
                .preamble(&authorization.owner.0, &content)
                .map_err(|error| format!("the owner's wallet signed {error}"))?
                .message(&content);

            Ok(authorization.signature.verify::<Ed25519>(&authorization.owner.0, &[&message]).is_ok())
        });

        Self {
            verified: Some(verified.unwrap_or(false)),
            text: String::from_utf8_lossy(&content.concat()).into_owned(),
        }
    }
}
