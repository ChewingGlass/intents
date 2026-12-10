//! `GET /v1/wallets/{address}/history`: the wallet's landed transactions, newest first, with the
//! text that the owner signed for each intent. A transaction carries its intents in its registry
//! calls: a top-level `begin_intent`, or a bunker's `begin_inner_intent` by CPI, which RPC lists
//! among the inner instructions. A transaction from before these calls holds the legacy calls
//! that `sdp_intents_planner::LEGACY_REGISTRY_CALLS` names, such as `authorize_intent`. The
//! registry keeps every published version, so each intent renders from the exact documents that it
//! names. A call that holds no labels, such as a Squads stored
//! check, prints the labels of the call in its transaction whose witness holds its intent. A
//! transaction with no registry call is `other`.
//!
//! A bunker text verifies against the owner that the bunker had when the text ran (`owners.rs`).
//!
//! A page costs one `getSignaturesForAddress`, one `getTransaction` for each signature that the
//! service has not read, at most [`READS_AT_ONCE`] at a time, and at most
//! [`render::MAX_RENDER_ROUNDS`] reads of accounts through the cache. A page with bunker texts also
//! costs one uncached read of the bunkers and at most [`owners::MAX_OWNER_CALLS`] calls for their
//! owners. A landed transaction never changes, so the service keeps each entry that rendered whole
//! with known owners, and reads it once.

#[cfg(test)]
mod admin_tests;
mod bunker;
mod landed;
mod owners;
mod render;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Mutex;

use futures_util::{stream, StreamExt as _};
use serde_json::{json, Value};
use solana_signature::Signature;

use sdp_intents_chain::SignedEntry;
use sdp_intents_client::json::from_base58;
use sdp_intents_planner::{LandedCall, Name};

use bunker::{BunkerExecute, BunkerText};
use owners::{BunkerTextAt, LandedAt, OwnerHistories};
use render::IntentCall;
use sdp_intents_spec::Address;

use crate::{Service, ServiceError};
use landed::LandedRead;

pub const MAX_PAGE: usize = 25;
const DEFAULT_PAGE: usize = 10;
const READS_AT_ONCE: usize = 4;
/// The entries that the service keeps. It forgets them all when it holds more.
const MAX_KEPT: usize = 4096;

/// The rendered entries, by wallet and signature. An entry names the wallet's change of lamports,
/// so another wallet that the same transaction names has its own entry.
#[derive(Default)]
pub struct LandedHistory {
    kept: Mutex<HashMap<HistoryKey, Value>>,
}

/// The lists name addresses in an entry's displays, so an entry keeps the lists that it rendered with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HistoryKey {
    wallet: Address,
    signature: Signature,
    lists: Vec<String>,
}

impl LandedHistory {
    fn get(&self, key: &HistoryKey) -> Option<Value> {
        self.kept.lock().ok()?.get(key).cloned()
    }

    fn keep(&self, key: HistoryKey, entry: &Value) {
        let Ok(mut kept) = self.kept.lock() else { return };

        if kept.len() >= MAX_KEPT {
            kept.clear();
        }

        kept.insert(key, entry.clone());
    }
}

/// `?before=<signature>&limit=<n>&lists=<list>,<list>`, with `limit` at most [`MAX_PAGE`]. Each list,
/// such as `chewing.glass/assets`, names addresses in the displays, and in no signed text.
struct PageQuery {
    before: Option<Signature>,
    limit: usize,
    lists: Vec<String>,
}

impl PageQuery {
    fn parse(query: Option<&str>) -> Result<Self, ServiceError> {
        let mut page = Self { before: None, limit: DEFAULT_PAGE, lists: Vec::new() };

        for pair in query.unwrap_or_default().split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("before", text)) => {
                    let signature =
                        text.parse().map_err(|_| ServiceError::invalid_request("`before` is a signature"))?;
                    page.before = Some(signature);
                }
                Some(("limit", text)) => {
                    let limit = text.parse().ok().filter(|limit| (1..=MAX_PAGE).contains(limit));
                    page.limit = limit
                        .ok_or_else(|| ServiceError::invalid_request(format!("`limit` is from 1 to {MAX_PAGE}")))?;
                }
                Some(("lists", text)) => {
                    let decoded = text.replace("%2F", "/").replace("%2f", "/").replace("%2C", ",").replace("%2c", ",");
                    page.lists = decoded.split(',').filter(|list| !list.is_empty()).map(str::to_owned).collect();
                }
                _ => return Err(ServiceError::invalid_request("the query takes `before`, `limit` and `lists`")),
            }
        }

        Ok(page)
    }
}

/// `{ transactions, next }`. `next` is the `before` of the following page, when this page is full.
pub async fn history(service: &Service, address: &str, query: Option<&str>) -> Result<Value, ServiceError> {
    let wallet = from_base58(address).ok_or_else(|| ServiceError::invalid_request("the wallet is a base58 address"))?;
    let page = PageQuery::parse(query)?;
    let signed = service.chain.recent_signatures(&wallet, page.before.as_ref(), page.limit).await?;
    let key = |entry: &SignedEntry| HistoryKey { wallet, signature: entry.signature, lists: page.lists.clone() };

    let unread: Vec<&SignedEntry> = signed.iter().filter(|entry| service.history.get(&key(entry)).is_none()).collect();
    let display_names = crate::labels::display_names(service, &page.lists).await?;
    let read = read_entries(service, &wallet, &signed, &unread, &display_names).await?;

    read.iter()
        .filter(|read| read.owners_known && complete(&read.json))
        .for_each(|read| service.history.keep(key(read.signed), &read.json));

    let transactions: Vec<Value> = signed
        .iter()
        .filter_map(|entry| {
            let fresh = read.iter().find(|read| read.signed.signature == entry.signature);

            fresh.map(|read| read.json.clone()).or_else(|| service.history.get(&key(entry)))
        })
        .collect();
    let next = (signed.len() == page.limit).then(|| signed.last().map(|entry| entry.signature.to_string())).flatten();

    Ok(json!({ "transactions": transactions, "next": next }))
}

/// A transaction that this request read, and its entry. `owners_known` tells whether history knew
/// the owner of each bunker text in it.
struct ReadEntry<'e> {
    signed: &'e SignedEntry,
    json: Value,
    owners_known: bool,
}

/// A transaction that RPC answered.
struct Held<'e> {
    signed: &'e SignedEntry,
    answer: Value,
}

/// The entry of each signature that RPC still holds, rendered. `page` is every entry of the page,
/// newest first.
async fn read_entries<'e>(
    service: &Service,
    wallet: &Address,
    page: &[SignedEntry],
    unread: &[&'e SignedEntry],
    display_names: &[Name],
) -> Result<Vec<ReadEntry<'e>>, ServiceError> {
    let held = held_transactions(service, unread).await?;
    let landed: Vec<Landed<'_>> = held
        .iter()
        .map(|held| Landed {
            signed: held.signed,
            at: LandedAt::of(held.signed, page),
            read: LandedRead::read(&held.answer, wallet),
        })
        .collect();

    let known: HashMap<Signature, &Value> = held.iter().map(|held| (held.signed.signature, &held.answer)).collect();
    let texts: Vec<BunkerTextAt> = landed.iter().flat_map(Landed::bunker_texts).collect();
    let owners = OwnerHistories::read(&service.chain, page, &known, &texts).await?;

    let calls: Vec<Vec<Result<IntentCall<'_>, String>>> =
        landed.iter().map(|landed| landed.intent_calls(&owners)).collect();
    let page_calls = render::page_calls(&calls);
    let mut rendered =
        render::render_page(&service.chain, &page_calls, display_names, &service.cluster).await?.into_iter();

    Ok(landed
        .iter()
        .zip(&calls)
        .map(|(landed, calls)| {
            let intents: Vec<Value> = calls
                .iter()
                .map(|call| match call {
                    Ok(_) => rendered.next().unwrap_or(Value::Null),
                    Err(reason) => json!({ "decodeError": reason }),
                })
                .collect();
            let owners_known =
                calls.iter().flatten().filter_map(|call| call.bunker.as_ref()).all(|text| text.owner.is_some());

            ReadEntry { signed: landed.signed, json: entry_json(landed.signed, &landed.read, intents), owners_known }
        })
        .collect())
}

/// The transaction of each signature that RPC still holds, at most [`READS_AT_ONCE`] reads at a time.
async fn held_transactions<'e>(service: &Service, unread: &[&'e SignedEntry]) -> Result<Vec<Held<'e>>, ServiceError> {
    let chain = &service.chain;
    let signatures: Vec<String> = unread.iter().map(|entry| entry.signature.to_string()).collect();
    let answers: Vec<_> = stream::iter(signatures)
        .map(|signature| async move { chain.landed_with_meta(&signature).await })
        .buffered(READS_AT_ONCE)
        .collect()
        .await;

    Ok(unread
        .iter()
        .zip(answers)
        .filter_map(|(signed, answer)| answer.transpose().map(|answer| answer.map(|answer| Held { signed, answer })))
        .collect::<Result<Vec<_>, _>>()?)
}

/// A transaction that RPC answered, and what the service read of it.
struct Landed<'e> {
    signed: &'e SignedEntry,
    at: LandedAt,
    read: Result<LandedRead, String>,
}

impl Landed<'_> {
    fn registry_calls(&self) -> &[landed::RegistryCall] {
        self.read.as_ref().map(|read| read.calls.as_slice()).unwrap_or_default()
    }

    /// The bunker of each execute that made a registry call.
    fn bunker_texts(&self) -> impl Iterator<Item = BunkerTextAt> + '_ {
        self.registry_calls()
            .iter()
            .filter_map(|call| call.parent.as_ref().and_then(BunkerExecute::parse))
            .map(|execute| BunkerTextAt { bunker: execute.bunker, slot: self.at.slot })
    }

    /// Each registry call that holds an intent, or why one does not decode, with the bunker's
    /// `execute` that made it and the bunker's owner when it ran.
    fn intent_calls(&self, owners: &OwnerHistories) -> Vec<Result<IntentCall<'_>, String>> {
        self.registry_calls()
            .iter()
            .filter_map(|call| {
                let parsed = LandedCall::parse(&call.data, &call.accounts).map_err(|error| error.to_string());
                let bunker = call
                    .parent
                    .as_ref()
                    .and_then(BunkerExecute::parse)
                    .map(|execute| BunkerText { owner: owners.owner_at(&execute.bunker, &self.at), execute });

                parsed.map(|landed| landed.map(|landed| IntentCall { call: landed, bunker })).transpose()
            })
            .collect()
    }
}

/// A transaction that the service cannot read shows as `other`, with `readError`.
fn entry_json(entry: &SignedEntry, read: &Result<LandedRead, String>, intents: Vec<Value>) -> Value {
    let lamports_change = read.as_ref().ok().and_then(|read| read.lamports_change);
    let mut json = json!({
        "signature": entry.signature.to_string(),
        "slot": entry.slot.to_string(),
        "blockTime": entry.block_time,
        "status": if entry.error.is_some() { "failed" } else { "succeeded" },
        "lamportsChange": lamports_change.map(|change| change.to_string()),
    });
    let Some(fields) = json.as_object_mut() else { return json };

    if let Some(error) = &entry.error {
        fields.insert("error".to_owned(), Value::from(failure_reason(error)));
    }

    if let Err(reason) = read {
        fields.insert("readError".to_owned(), Value::from(reason.as_str()));
    }

    match intents.is_empty() {
        true => fields.insert("kind".to_owned(), Value::from("other")),
        false => {
            fields.insert("intents".to_owned(), Value::from(intents));
            fields.insert("kind".to_owned(), Value::from("intents"))
        }
    };

    json
}

/// An entry is complete when the service read it and rendered every intent. Another read can
/// render one that did not.
fn complete(entry: &Value) -> bool {
    let intents = entry.get("intents").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

    entry.get("readError").is_none() && intents.iter().all(|intent| intent.get("message").is_some())
}

/// A short reason for RPC's error of a failed transaction, such as `instruction 1: custom error 6001`.
fn failure_reason(error: &Value) -> String {
    let Some([position, reason]) = error.get("InstructionError").and_then(Value::as_array).map(Vec::as_slice) else {
        return error.as_str().map_or_else(|| error.to_string(), str::to_owned);
    };
    let number = position.as_u64().map_or(0, |position| position.saturating_add(1));
    let reason = match reason.get("Custom").and_then(Value::as_u64) {
        Some(code) => format!("custom error {code}"),
        None => reason.as_str().map_or_else(|| reason.to_string(), str::to_owned),
    };

    format!("instruction {number}: {reason}")
}
