//! A flow's outcomes (`DESIGN.md`, 4.19). An outcome holds when a transaction after the flow's
//! newest landed step emitted an event that its filters match. The
//! service finds candidates in the transaction history of an address that the filters name.
//!
//! The history is offchain and the RPC keeps only part of it, so a search that does not reach its
//! bound says so, and the flow waits instead of taking the event as missing. Nothing here proves
//! anything onchain: each step's own transaction still bounds what moves.
//!
//! The bound is the newest landed step as the cluster's status read gives it, never a slot that
//! `progress` claims. One search reads at most [`SEARCH`]: a caller can pick a busy address, and
//! then only waits longer.

use serde_json::{json, Map, Value};

use sdp_intents_chain::{Confirmed, Freshness, SearchBound, SearchLimit};
use sdp_intents_client::json::from_base58;
use sdp_intents_compiler::{mint_decimals, IdRange, MintAccount};
use sdp_intents_engine::decode_event;
use sdp_intents_spec::{Address, BaseType, Implementation, LandedSource};

use super::conditions::Bound;
use super::flow::{Bindings, Flow};
use super::progress::Progress;
use crate::error::ServiceError;
use crate::registry::IndexKey;
use crate::Service;

/// Two pages of history and the transactions after the bound that one search reads. A flow with
/// two event outcomes runs two searches in a call, which `budgets::PLAN` covers.
const SEARCH: SearchLimit = SearchLimit { pages: 2, signatures: 20 };

/// What a search found: the first matching event after the bound, or nothing yet.
pub(super) enum Search {
    Found(MatchedEvent),
    NotYet {
        /// The newest signature that the search read, which the next search stops at.
        searched: Option<String>,
        /// The search reached its bound. Otherwise the RPC's history ended first.
        complete: bool,
    },
}

/// The events of one transaction that match the filters, in order.
pub(super) struct MatchedEvent {
    index: u8,
    events: Vec<Vec<u8>>,
    signature: String,
    slot: u64,
}

/// The event of one outcome, with its filter values bound.
struct Wanted {
    index: u8,
    program: Address,
    filters: Vec<(String, Vec<u8>)>,
    address: Address,
}

/// Searches for the event that `bound` names, after `latest`, the chain's record of the flow's newest
/// landed step. `key` names the condition's search in `progress`.
pub(super) async fn search(
    service: &Service,
    flow: &Flow,
    bound: &Bound,
    progress: &Progress,
    latest: Option<&Confirmed>,
    key: &str,
) -> Result<Search, ServiceError> {
    let view = Implementation::parse(&flow.bytes).map_err(ServiceError::bad_document)?;
    let wanted = wanted(&view, flow, bound, progress)?;
    let Some(latest) = latest else {
        return Ok(Search::NotYet { searched: None, complete: false });
    };
    let after = SearchBound::after(latest, progress.searched.get(key).cloned());
    let found = service.chain.signatures_after(&wanted.address, &after, SEARCH).await?;
    let mut searched = after.searched().map(str::to_owned);

    for signature in &found.signatures {
        let Some(answer) = service.chain.landed_with_meta(signature).await? else {
            return Ok(Search::NotYet { searched, complete: false });
        };
        let transaction = crate::landed::read(&answer)?;
        let events = wanted.matching(&view, &transaction)?;

        // RPC cut this transaction's logs, so an event can be in the part that it cut. Skipping the
        // transaction could pass over the one event that the flow waits for (F34), and an output
        // that adds up the events could miss one.
        if transaction.logs_truncated {
            return Err(ServiceError::refused(
                "flow",
                format!("the logs of {signature} are truncated, so its events cannot be read"),
            ));
        }

        if !events.is_empty() {
            return Ok(Search::Found(MatchedEvent {
                index: wanted.index,
                events,
                signature: signature.clone(),
                slot: transaction.slot,
            }));
        }

        searched = Some(signature.clone());
    }

    Ok(Search::NotYet { searched, complete: found.complete })
}

impl Wanted {
    /// The events of `transaction` from the program that decode as the layout and match each filter.
    fn matching(
        &self,
        view: &Implementation<'_>,
        transaction: &sdp_intents_planner::LandedTransaction,
    ) -> Result<Vec<Vec<u8>>, ServiceError> {
        let matches = |data: &[u8]| -> Result<bool, ServiceError> {
            let Some(decoded) = decode_event(view, self.index, data).map_err(engine_error)? else { return Ok(false) };

            self.filters.iter().try_fold(true, |matches, (path, value)| {
                Ok(matches && decoded.field(path.as_bytes()).map_err(engine_error)?.bytes == value.as_slice())
            })
        };

        transaction
            .events_of(0..transaction.events.len())
            .iter()
            .filter(|event| event.program == self.program)
            .map(|event| Ok(matches(event.data)?.then(|| event.data.to_vec())))
            .filter_map(Result::transpose)
            .collect()
    }
}

/// The layout, the program, and the filters of the event, in borsh, and the first address filter,
/// whose history the search reads.
fn wanted(view: &Implementation<'_>, flow: &Flow, bound: &Bound, progress: &Progress) -> Result<Wanted, ServiceError> {
    let refused = |message: String| ServiceError::refused("flow", message);
    let name = bound
        .body
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| refused("an event condition names no event".to_owned()))?;
    let events = view.events().map_err(ServiceError::bad_document)?;
    let position = events.iter().position(|event| view.text(event.name).ok() == Some(name.as_bytes()));
    let (index, layout) = position
        .and_then(|position| Some((u8::try_from(position).ok()?, events.get(position)?)))
        .ok_or_else(|| refused(format!("the flow declares no event `{name}`")))?;

    let program_text =
        flow.events.get(name).and_then(|event| event.get("program")).and_then(Value::as_str).unwrap_or_default();
    let program = Bindings { progress }.value(program_text).and_then(|value| value.as_str().map(str::to_owned));
    let program = from_base58(program.as_deref().unwrap_or(program_text))
        .ok_or_else(|| refused(format!("the program of `{name}` is not an address")))?;

    let filters_json = bound.body.get("where").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut filters = Vec::new();
    let mut address = None;

    for (path, value) in &filters_json {
        let base = view.event_field_type(layout.fields, path.as_bytes()).map_err(ServiceError::bad_document)?;
        let bytes =
            encode(base, value).ok_or_else(|| refused(format!("`{value}` is not a value of the field `{path}`")))?;

        if base == BaseType::Address && address.is_none() {
            address = bytes.as_slice().try_into().ok().map(Address);
        }

        filters.push((path.clone(), bytes));
    }

    let address = address.ok_or_else(|| refused(format!("the condition on `{name}` filters no address field")))?;

    Ok(Wanted { index, program, filters, address })
}

impl MatchedEvent {
    fn decoded<'i, 'd>(
        &self,
        view: &Implementation<'i>,
        data: &'d [u8],
    ) -> Result<sdp_intents_engine::DecodedEvent<'i, 'd>, ServiceError> {
        decode_event(view, self.index, data)
            .map_err(engine_error)?
            .ok_or_else(|| ServiceError::refused("flow", "the matched event no longer decodes"))
    }

    /// The field at `path` of the first event as JSON: an address in base58, an integer in decimal,
    /// or a bool.
    fn value(&self, view: &Implementation<'_>, path: &str) -> Result<Value, ServiceError> {
        let first = self.events.first().ok_or_else(|| ServiceError::refused("flow", "no event matched"))?;
        let field = self.decoded(view, first)?.field(path.as_bytes()).map_err(engine_error)?;

        scalar_json(field.base, field.bytes)
            .ok_or_else(|| ServiceError::refused("flow", format!("the event field `{path}` is not a scalar")))
    }

    /// The value of an outcome's landed output: its fields added up over the matched events, in
    /// decimal.
    fn output(&self, view: &Implementation<'_>, source: LandedSource) -> Result<Value, ServiceError> {
        let paths = match source {
            LandedSource::Sum { path, .. } => view.text(path).map_err(ServiceError::bad_document)?,
            LandedSource::Increase { .. } | LandedSource::Decrease { .. } => {
                return Err(ServiceError::refused("flow", "an outcome output reads its event"))
            }
        };
        let total = self.events.iter().try_fold(0u128, |total, data| {
            let value = self.decoded(view, data)?.sum(paths).map_err(engine_error)?;

            total.checked_add(value).ok_or_else(|| ServiceError::refused("flow", "an outcome output overflows"))
        })?;

        Ok(Value::from(total.to_string()))
    }

    /// The outcome's message with each `{event.<field>}` in place.
    fn render(&self, view: &Implementation<'_>, message: &str) -> String {
        replace_references(message, "event", |path| self.value(view, path).ok().map(|value| text(&value)))
    }
}

/// After the last step, the first outcome whose condition holds ends the flow with its outputs, and
/// the flow waits while none holds. An outcome that a search found stays in `progress`.
pub(super) async fn outcome(
    service: &Service,
    flow: &Flow,
    progress: &mut Progress,
    latest: Option<&Confirmed>,
    step: &str,
) -> Result<Value, ServiceError> {
    if let Some(outcome) = &progress.outcome {
        return Ok(outcome.clone());
    }

    let mut waits = Map::new();
    let mut complete = true;

    for (name, body) in &flow.outcomes {
        let condition: Map<String, Value> = body
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| key.as_str() != "outputs")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let bound = Bound::new(&condition, &Bindings { progress })?;

        let key = format!("outcome.{name}");

        match search(service, flow, &bound, progress, latest, &key).await? {
            Search::Found(event) => {
                let landed = landed_outputs(service, progress).await?;
                let done = found_outcome(flow, name, &bound, &event, &landed)?;
                progress.outcome = Some(done.clone());

                return Ok(done);
            }
            Search::NotYet { searched, complete: reached } => {
                if let Some(searched) = searched {
                    progress.searched.insert(key, searched);
                }

                complete &= reached;
                waits.insert(name.clone(), bound.json());
            }
        }
    }

    let names: Vec<String> = waits.keys().map(|name| format!("`{name}`")).collect();
    let mut wait = json!({
        "kind": "wait",
        "step": step,
        "until": { "outcomes": waits },
        "message": format!("the flow waits until one outcome holds: {}", names.join(" or ")),
        "checkAfter": super::check_after(),
    });

    if let (false, Some(object)) = (complete, wait.as_object_mut()) {
        object.insert("history".to_owned(), Value::from("incomplete"));
    }

    Ok(wait)
}

/// `{ kind: "done", outcome, outputs, message, signature, slot }`. Each output comes from the
/// matched events, and an output with an `amount` display reads as Solana RPC writes a token amount.
fn found_outcome(
    flow: &Flow,
    name: &str,
    bound: &Bound,
    event: &MatchedEvent,
    landed: &[LandedOutput],
) -> Result<Value, ServiceError> {
    let view = Implementation::parse(&flow.bytes).map_err(ServiceError::bad_document)?;
    let outcomes = view.outcomes().map_err(ServiceError::bad_document)?;
    let outcome = outcomes
        .iter()
        .find(|outcome| view.text(outcome.name).ok() == Some(name.as_bytes()))
        .ok_or_else(|| ServiceError::refused("flow", format!("the flow has no outcome `{name}`")))?;
    let outputs = view
        .outcome_outputs(outcome)
        .map_err(ServiceError::bad_document)?
        .iter()
        .map(|binding| {
            let output = landed.get(usize::from(binding.output)).ok_or_else(|| {
                ServiceError::refused("flow", format!("the interface has no landed output {}", binding.output))
            })?;
            let value = event.output(&view, binding.source().map_err(ServiceError::bad_document)?)?;

            Ok((output.name.clone(), output.json(value)))
        })
        .collect::<Result<Map<String, Value>, ServiceError>>()?;

    let message = event.render(&view, &bound.message.clone().unwrap_or_default());
    let message = replace_references(&message, "landed", |output| {
        outputs.get(output).map(|value| value.get("uiAmountString").map_or_else(|| text(value), text))
    });

    Ok(json!({
        "kind": "done",
        "outcome": name,
        "outputs": outputs,
        "message": message,
        "signature": event.signature,
        "slot": event.slot.to_string(),
    }))
}

/// A landed output of the interface, and the mint and decimals of its `amount` display.
struct LandedOutput {
    name: String,
    display: Option<AmountDisplay>,
}

struct AmountDisplay {
    mint: String,
    decimals: u8,
}

impl LandedOutput {
    fn json(&self, value: Value) -> Value {
        match &self.display {
            Some(display) => json!({
                "amount": text(&value),
                "decimals": display.decimals,
                "uiAmountString": sdp_intents_planner::with_decimals(text(&value), Some(display.decimals)),
                "mint": display.mint,
            }),
            None => value,
        }
    }
}

/// Each landed output of the pinned interface, in order. A display whose mint does not resolve, or
/// whose decimals are unknown, is left out.
async fn landed_outputs(service: &Service, progress: &Progress) -> Result<Vec<LandedOutput>, ServiceError> {
    let exact = &progress.pins.request.first().ok_or_else(super::versions::missing_pin)?.interface;
    let pinned = IdRange::parse(exact).map_err(ServiceError::invalid_request)?;
    let published = crate::resources::version(&service.chain, IndexKey::interface(&pinned.id), pinned.lowest).await?;
    let listed = published.pointer("/document/landedOutputs").and_then(Value::as_array).cloned().unwrap_or_default();
    let mints: Vec<Option<Address>> = listed
        .iter()
        .map(|output| {
            let mint = output.pointer("/display/amount/mint")?.as_str()?;

            from_base58(Bindings { progress }.value(mint)?.as_str()?)
        })
        .collect();
    let known: Vec<Address> = mints.iter().flatten().copied().collect();
    let accounts = match known.is_empty() {
        true => Vec::new(),
        false => service.chain.accounts(&known, Freshness::Published).await?,
    };
    let decimals = |mint: &Address| {
        let account =
            known.iter().position(|known| known == mint).and_then(|position| accounts.get(position)?.as_ref());

        mint_decimals(mint, account.map(|account| MintAccount { owner: &account.owner, data: &account.data }))
    };

    Ok(listed
        .iter()
        .zip(&mints)
        .map(|(output, mint)| LandedOutput {
            name: output.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
            display: mint.and_then(|mint| {
                Some(AmountDisplay { mint: bs58::encode(mint.0).into_string(), decimals: decimals(&mint)? })
            }),
        })
        .collect())
}

/// `template` with each `{<scope>.<name>}` that `value` knows in place.
fn replace_references(template: &str, scope: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let opening = format!("{{{scope}.");
    let mut rendered = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(start) = rest.find(&opening) {
        let (before, from) = rest.split_at(start);
        rendered.push_str(before);
        let end = from.find('}').map_or(from.len(), |end| end.saturating_add(1));
        let (reference, after) = from.split_at(end);
        let name = reference.get(opening.len()..reference.len().saturating_sub(1)).unwrap_or_default();
        rendered.push_str(&value(name).unwrap_or_else(|| reference.to_owned()));
        rest = after;
    }

    rendered.push_str(rest);
    rendered
}

/// A filter's value in the borsh of its field.
fn encode(base: BaseType, value: &Value) -> Option<Vec<u8>> {
    let text = value.as_str();

    Some(match base {
        BaseType::Address | BaseType::Mint => from_base58(text?)?.0.to_vec(),
        BaseType::Bool => vec![u8::from(value.as_bool().or_else(|| text?.parse().ok())?)],
        BaseType::U8 => text?.parse::<u8>().ok()?.to_le_bytes().to_vec(),
        BaseType::U16 => text?.parse::<u16>().ok()?.to_le_bytes().to_vec(),
        BaseType::U32 => text?.parse::<u32>().ok()?.to_le_bytes().to_vec(),
        BaseType::U64 => text?.parse::<u64>().ok()?.to_le_bytes().to_vec(),
        BaseType::U128 => text?.parse::<u128>().ok()?.to_le_bytes().to_vec(),
        BaseType::I8 => text?.parse::<i8>().ok()?.to_le_bytes().to_vec(),
        BaseType::I16 => text?.parse::<i16>().ok()?.to_le_bytes().to_vec(),
        BaseType::I32 => text?.parse::<i32>().ok()?.to_le_bytes().to_vec(),
        BaseType::I64 => text?.parse::<i64>().ok()?.to_le_bytes().to_vec(),
        BaseType::I128 => text?.parse::<i128>().ok()?.to_le_bytes().to_vec(),
        BaseType::String | BaseType::Bytes | BaseType::Intent | BaseType::StatedIntent => return None,
    })
}

/// An address, a bool, or an integer as JSON. Text, bytes, and intents are no scalar.
fn scalar_json(base: BaseType, bytes: &[u8]) -> Option<Value> {
    let mut wide = [0u8; 16];
    let signed = matches!(base, BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128);
    let negative = signed && bytes.last().is_some_and(|byte| byte & 0x80 != 0);

    Some(match base {
        BaseType::Address | BaseType::Mint => Value::from(bs58::encode(bytes).into_string()),
        BaseType::Bool => Value::Bool(bytes.first() == Some(&1)),
        BaseType::String | BaseType::Bytes | BaseType::Intent | BaseType::StatedIntent => return None,
        BaseType::U8
        | BaseType::U16
        | BaseType::U32
        | BaseType::U64
        | BaseType::U128
        | BaseType::I8
        | BaseType::I16
        | BaseType::I32
        | BaseType::I64
        | BaseType::I128 => {
            wide.iter_mut().for_each(|byte| *byte = if negative { 0xff } else { 0 });
            wide.iter_mut().zip(bytes).for_each(|(wide, byte)| *wide = *byte);

            match negative {
                true => Value::from(i128::from_le_bytes(wide).to_string()),
                false => Value::from(u128::from_le_bytes(wide).to_string()),
            }
        }
    })
}

fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn engine_error(error: sdp_intents_engine::EngineError) -> ServiceError {
    ServiceError::refused("eventLayout", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");

    /// The bytes of `hastra.wylds.vault.redeem`, which ends with the outcome `fulfilled`.
    fn redeem() -> Vec<u8> {
        let read = |path: &str| std::fs::read_to_string(format!("{DEFINITIONS}/{path}")).unwrap();
        let mut catalog = sdp_intents_compiler::Catalog::default().with_publisher("chewing.glass", Address([7; 32]));

        for path in ["vault/redemption", "vault/redeem", "vault/requestWithdrawal", "vault/cancelRequest"] {
            catalog.compile_interface(&read(&format!("interfaces/{path}.json"))).unwrap();
        }

        for path in ["redemption", "requestWithdrawal", "cancelRequest"] {
            catalog.compile_implementation(&read(&format!("implementations/hastra/wylds/vault/{path}.json"))).unwrap();
        }

        catalog.compile_implementation(&read("implementations/hastra/wylds/vault/redeem.json")).unwrap().bytes.clone()
    }

    /// `RedeemCompleted` in borsh, after its discriminator.
    fn redeem_completed(discriminator: [u8; 8], amount: u64) -> Vec<u8> {
        [&discriminator[..], &[1; 32], &[2; 32], &amount.to_le_bytes(), &[3; 32], &[4; 32]].concat()
    }

    #[test]
    fn an_outcome_output_adds_up_the_matched_events() {
        let bytes = redeem();
        let view = Implementation::parse(&bytes).unwrap();
        let [fulfilled, _] = view.outcomes().unwrap() else { panic!("two outcomes") };
        let [assets_paid] = view.outcome_outputs(fulfilled).unwrap() else { panic!("one output") };
        let discriminator = view.events().unwrap()[usize::from(fulfilled.event)].discriminator;
        let matched = MatchedEvent {
            index: fulfilled.event,
            events: vec![redeem_completed(discriminator, 20_000_000), redeem_completed(discriminator, 5)],
            signature: String::new(),
            slot: 0,
        };

        assert_eq!(matched.output(&view, assets_paid.source().unwrap()).unwrap(), json!("20000005"));
    }

    #[test]
    fn a_reference_of_one_scope_takes_its_value() {
        let rendered = replace_references("paid {landed.assetsPaid} to {inputs.owner}", "landed", |name| {
            (name == "assetsPaid").then(|| "2.5".to_owned())
        });

        assert_eq!(rendered, "paid 2.5 to {inputs.owner}");
    }

    #[test]
    fn a_filter_value_encodes_as_its_field() {
        let owner = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

        assert_eq!(encode(BaseType::U64, &json!("7")), Some(7u64.to_le_bytes().to_vec()));
        assert_eq!(encode(BaseType::Address, &json!(owner)).map(|bytes| bytes.len()), Some(32));
        assert_eq!(encode(BaseType::U8, &json!("300")), None);
        assert_eq!(scalar_json(BaseType::I64, &(-5i64).to_le_bytes()), Some(json!("-5")));
        assert_eq!(scalar_json(BaseType::U64, &5u64.to_le_bytes()), Some(json!("5")));
        assert_eq!(scalar_json(BaseType::String, b"5"), None);
    }

    /// A filter is a scalar, so the cases of an array do not apply.
    #[test]
    fn pins_the_borsh_of_each_fixture_value() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../../fixtures/encoding/json-borsh.json")).unwrap();

        for case in cases.iter().filter(|case| case["array"] != true) {
            let base = (0..=u8::MAX)
                .filter_map(|code| BaseType::try_from(code).ok())
                .find(|base| format!("{base:?}") == case["type"])
                .unwrap();
            let expected = case["borsh"].get("service").unwrap_or(&case["borsh"]).as_str();
            let hex = encode(base, &case["value"])
                .map(|bytes| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());

            assert_eq!(hex.as_deref(), expected, "{case}");
        }
    }
}
