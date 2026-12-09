use sdp_intents_bunker_text::offchain::hardware_wallet_shows;
use sdp_intents_bunker_text::{CancelScope, MessageWindow, ScopeMode, ScopeRule, StoredScope, WalletPolicy};
use sdp_intents_check_call::bunker::{self, BunkerAddresses, OwnerKind, ScopeChange, BUNKER_PROGRAM};
use sdp_intents_planner::{
    json::{base58, from_base58},
    Account,
};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

use crate::command_review;
use crate::Input;

const RENT: &str = "SysvarRent111111111111111111111111111111111";
const CLOCK: &str = "SysvarC1ock11111111111111111111111111111111";
const SYSVAR: &str = "Sysvar1111111111111111111111111111111111111";

pub(crate) enum Review {
    Fetch(Vec<Address>),
    Done(Value),
}

pub(crate) fn owner_review_json(bytes: &[u8]) -> Value {
    match review(bytes) {
        Ok(Review::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Review::Done(mut reviewed)) => {
            let readable = reviewed.get("text").and_then(Value::as_str).map(hardware_wallet_shows);
            if let (Some(fields), Some(readable)) = (reviewed.as_object_mut(), readable) {
                fields.insert("hardwareReadable".to_owned(), Value::Bool(readable));
            }

            json!({ "reviewed": reviewed })
        }
        Err(message) => json!({ "error": { "code": "ownerAuthorization", "message": message } }),
    }
}

fn review(bytes: &[u8]) -> Result<Review, String> {
    let input = Input::parse(bytes).map_err(|error| error.to_string())?;
    let request: Value = serde_json::from_slice(&input.message).map_err(|error| error.to_string())?;
    let operation = text(&request, "kind")?;
    let owner = address(&request, "owner")?;
    let addresses = bunker::addresses(&owner)?;
    if addresses.vault != address(&request, "vault")? {
        return Err("the request names another vault than the owner's key derives".to_owned());
    }

    let state = ReviewState { input: &input, owner, addresses, cluster: text(&request, "cluster")? };
    let mut required = vec![state.addresses.bunker];
    match operation {
        "cancel" | "open" => {}
        "scope" => required.extend([state.lookup()?, sysvar(CLOCK)?, sysvar(RENT)?]),
        "settings" => required.extend([state.lookup()?, sysvar(CLOCK)?]),
        "execute" => required.extend([state.lookup()?, sysvar(CLOCK)?]),
        _ => return Err("the owner authorization kind is unknown".to_owned()),
    }

    let missing = state.missing(required);
    if !missing.is_empty() {
        return Ok(Review::Fetch(missing));
    }

    if operation == "open" {
        return open_review(&state);
    }

    let account = state.bunker()?;
    let nonces = bunker::nonces(account).ok_or("the bunker's nonces are invalid")?;
    match operation {
        "cancel" => {
            let scope = CancelScope::All(nonces.epoch_nonce());
            let rendered = bunker::cancel_call(&owner, state.owner_kind()?, state.cluster, &scope)?;

            Ok(Review::Done(json!({ "text": rendered.text, "nonce": scope.nonce_text() })))
        }
        "scope" => scope_review(&state, &request, account, nonces.epoch_nonce()),
        "settings" => {
            let call = crate::operation_review::settings(&state, &request, nonces.epoch_nonce())?;

            Ok(Review::Done(json!({ "text": call.text, "nonce": nonces.epoch_nonce().text() })))
        }

        "execute" => command_review::review(&state, &request, &nonces),
        _ => Err("the owner authorization kind is unknown".to_owned()),
    }
}

/// The open text of a bunker that is not open yet. An open names no nonce.
fn open_review(state: &ReviewState<'_>) -> Result<Review, String> {
    if state.input.account(&state.addresses.bunker).flatten().is_some() {
        return Err("the bunker is already open".to_owned());
    }

    Ok(Review::Done(json!({ "text": bunker::open_text(&state.owner, state.cluster)?, "nonce": "" })))
}

pub(crate) struct ReviewState<'a> {
    pub(crate) input: &'a Input,
    pub(crate) owner: Address,
    pub(crate) addresses: BunkerAddresses,
    pub(crate) cluster: &'a str,
}

impl ReviewState<'_> {
    fn lookup(&self) -> Result<Address, String> {
        bunker::wallet_lookup_address(&self.addresses.vault)
    }

    pub(crate) fn missing(&self, required: impl IntoIterator<Item = Address>) -> Vec<Address> {
        self.input.missing(required)
    }

    fn bunker(&self) -> Result<&[u8], String> {
        let control = self.owned(&self.addresses.bunker, &BUNKER_PROGRAM)?;

        match bunker::bunker_owner(&control.data) == Some(self.owner) {
            true => Ok(&control.data),
            false => Err("the bunker belongs to another owner".to_owned()),
        }
    }

    /// The kind that the owner's bunker records, which selects the owner's key account.
    pub(crate) fn owner_kind(&self) -> Result<OwnerKind, String> {
        bunker::bunker_owner_kind(self.bunker()?).ok_or_else(|| "the bunker names an unknown owner kind".to_owned())
    }

    pub(crate) fn owned(&self, address: &Address, owner: &Address) -> Result<&Account, String> {
        self.input.owned(address, owner)
    }

    pub(crate) fn window(&self, issued_at: u64, expires_at: u64) -> Result<MessageWindow, String> {
        let lookup = self.owned(&self.lookup()?, &BUNKER_PROGRAM)?;
        let policy = WalletPolicy::parse(&lookup.data).map_err(|error| error.to_string())?;
        if policy.owner() != self.owner {
            return Err("the wallet lookup belongs to another owner".to_owned());
        }

        let clock = self.owned(&sysvar(CLOCK)?, &sysvar(SYSVAR)?)?;
        let timestamp =
            clock.data.get(32..).and_then(|bytes| bytes.first_chunk::<8>()).ok_or("the Clock is invalid")?;
        let now = u64::try_from(i64::from_le_bytes(*timestamp)).map_err(|_| "the Clock time is invalid")?;

        MessageWindow::new(issued_at, expires_at, now, policy.maximum())
            .map_err(|_| "the authorization is outside the wallet's message lifetime".to_owned())
    }
}

fn scope_review(
    state: &ReviewState<'_>,
    request: &Value,
    account: &[u8],
    nonce: bunker::EpochNonce,
) -> Result<Review, String> {
    let stored = StoredScope::parse(account).ok_or("the bunker's scope is invalid")?;
    let add = rules(request, "add")?;
    let remove = rules(request, "remove")?;
    let mode = match text(request, "mode")? {
        "open" => ScopeMode::Open,
        "scoped" => ScopeMode::Scoped,
        "narrowOnly" => ScopeMode::NarrowOnly,
        "frozen" => ScopeMode::Frozen,
        _ => return Err("the scope mode is invalid".to_owned()),
    };

    let rent = state.owned(&sysvar(RENT)?, &sysvar(SYSVAR)?)?;
    let window = state.window(number(request, "issuedAt")?, number(request, "expiresAt")?)?;
    let change = ScopeChange {
        owner: &state.owner,
        owner_kind: state.owner_kind()?,
        nonce,
        cluster: state.cluster,
        window,
        add: &add,
        remove: &remove,
        mode,
        entries: stored.entries.len(),
        rent_sysvar: &rent.data,
    };
    let rendered = bunker::scope_call(&change)?;

    Ok(Review::Done(json!({ "text": rendered.text, "nonce": nonce.text() })))
}

fn rules<'a>(request: &'a Value, key: &str) -> Result<Vec<ScopeRule<'a>>, String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("the scope has no {key} rules"))?
        .iter()
        .map(|rule| {
            let name = rule.as_str().ok_or("a scope rule must be text")?;
            ScopeRule::parse(name).map_err(|_| format!("invalid scope rule {name}"))
        })
        .collect()
}

pub(crate) fn clock() -> Result<Address, String> {
    sysvar(CLOCK)
}

fn sysvar(value: &str) -> Result<Address, String> {
    from_base58(value).ok_or_else(|| format!("the sysvar address {value} is invalid"))
}

pub(crate) fn address(request: &Value, key: &str) -> Result<Address, String> {
    from_base58(text(request, key)?).ok_or_else(|| format!("{key} is not an address"))
}

pub(crate) fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request.get(key).and_then(Value::as_str).ok_or_else(|| format!("the authorization has no {key}"))
}

pub(crate) fn number(request: &Value, key: &str) -> Result<u64, String> {
    request.get(key).and_then(Value::as_u64).ok_or_else(|| format!("the authorization has no {key}"))
}
