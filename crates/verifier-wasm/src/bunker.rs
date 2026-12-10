//! A bunker's addresses (`programs/bunker`), an owner's bunkers, and the bytes that its owner signs,
//! for `@sdp/intents-verifier`'s `bunker`, `ownedBunkers` and `ownerMessages`. A page derives each
//! address itself, so it never labels an address that a service names as the owner's own, and its
//! wallet signs no bytes that a service chose.

use serde_json::{json, Value};

use base64::Engine as _;
use sdp_intents_check_call::bunker::{
    bunker_create_key, bunker_owner, bunker_owner_kind, key_account_address, owned_bunkers, BunkerAddresses, OwnerKind,
    BUNKER_PROGRAM, DEFAULT_VAULT_INDEX,
};

use sdp_intents_bunker_proof::PaddedText;
use sdp_intents_planner::json::{base58, from_base58};
use sdp_intents_spec::Address;

use crate::Input;

/// `{ "bunker": base58, "vaultIndex": u8, "vault": base58 }` of the input `{ "createKey": base58 }`,
/// which names the default vault of the bunker that the key opens, or of `{ "bunker": base58,
/// "vaultIndex"?: u8 }`. Else `{ "error": { code, message } }`.
pub fn bunker_json_answer(input: &[u8]) -> Value {
    match addresses_of(input) {
        Ok(addresses) => addresses_json(&addresses),
        Err(message) => json!({ "error": { "code": "badBunker", "message": message } }),
    }
}

fn addresses_of(input: &[u8]) -> Result<BunkerAddresses, String> {
    let input: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let address = |key: &str| input.get(key).map(|value| value.as_str().and_then(from_base58));
    let index = match input.get("vaultIndex") {
        None => DEFAULT_VAULT_INDEX,
        Some(index) => index.as_u64().and_then(|index| u8::try_from(index).ok()).ok_or("vaultIndex is 0 to 255")?,
    };

    match (address("createKey"), address("bunker")) {
        (Some(Some(create_key)), None) if input.get("vaultIndex").is_none() => BunkerAddresses::opened_by(&create_key),
        (None, Some(Some(bunker))) => BunkerAddresses::of(bunker, index),
        _ => {
            Err("the input is `{ \"createKey\": base58 }` or `{ \"bunker\": base58, \"vaultIndex\"?: u8 }`".to_owned())
        }
    }
}

fn addresses_json(addresses: &BunkerAddresses) -> Value {
    json!({
        "bunker": base58(&addresses.bunker()),
        "vaultIndex": addresses.vault_index(),
        "vault": base58(&addresses.vault()),
    })
}

/// The bunkers of an owner, from the accounts that the page reads. The input has the layout of the
/// crate doc, and its message is `{ "owner": base58, "ownerKind": u8 }`. The answer is `{ "fetch":
/// [address] }` until the owner's key account and each bunker that it lists are read, then `{
/// "bunkers": [{ bunker, vaultIndex, vault, createKey }] }` of the default vault of each listed bunker
/// that still names the owner and the kind. A bunker stays in the list of its old owner until
/// `set_owner` moves it, so the owner of each bunker is read again.
pub fn owned_bunkers_json_answer(input: &[u8]) -> Value {
    match owned(input) {
        Ok(answer) => answer,
        Err(message) => json!({ "error": { "code": "ownedBunkers", "message": message } }),
    }
}

fn owned(input: &[u8]) -> Result<Value, String> {
    let input = Input::parse(input).map_err(|error| error.to_string())?;
    let request: Value = serde_json::from_slice(&input.message).map_err(|error| error.to_string())?;
    let owner = request.get("owner").and_then(Value::as_str).and_then(from_base58).ok_or("owner is not base58")?;
    let kind = request.get("ownerKind").and_then(Value::as_u64).and_then(|kind| u8::try_from(kind).ok());
    let kind = kind.and_then(|kind| OwnerKind::try_from(kind).ok()).ok_or("ownerKind is 0 or 1")?;
    let key_account = key_account_address(kind, &owner)?;

    let missing = input.missing([key_account]);
    if !missing.is_empty() {
        return Ok(fetch(&missing));
    }

    let Some(key_account) = input.account(&key_account).flatten().filter(|account| account.owner == BUNKER_PROGRAM)
    else {
        return Ok(json!({ "bunkers": [] }));
    };

    let listed = owned_bunkers(&key_account.data, kind).map_err(|error| format!("the key account: {error:?}"))?;
    let missing = input.missing(listed.iter().copied());
    if !missing.is_empty() {
        return Ok(fetch(&missing));
    }

    let owns = |data: &[u8]| bunker_owner(data) == Some(owner) && bunker_owner_kind(data) == Some(kind);
    let bunkers = listed
        .iter()
        .filter_map(|bunker| {
            let account = input.account(bunker).flatten().filter(|account| account.owner == BUNKER_PROGRAM)?;
            let create_key = bunker_create_key(&account.data).filter(|_| owns(&account.data))?;

            Some(owned_json(*bunker, &create_key))
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(json!({ "bunkers": bunkers }))
}

/// The default vault of `bunker`. The bunker must be the address of its create key, so the page never
/// lists a bunker that its key does not derive.
fn owned_json(bunker: Address, create_key: &Address) -> Result<Value, String> {
    let addresses = BunkerAddresses::opened_by(create_key)?;
    if addresses.bunker() != bunker {
        return Err("a listed bunker is not the address of its create key".to_owned());
    }

    let mut answer = addresses_json(&addresses);
    if let Some(fields) = answer.as_object_mut() {
        fields.insert("createKey".to_owned(), Value::String(base58(create_key)));
    }

    Ok(answer)
}

fn fetch(addresses: &[Address]) -> Value {
    json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() })
}

/// `{ "derivation": base64, "spend"?: base64 }`: the derivation message that the owner signs once,
/// and the spend's text padded to its circuit, when the input holds `text`.
pub fn owner_messages_json_answer(input: &[u8]) -> Value {
    let Some(owner) = owner_of(input) else { return error("the input is `{ \"owner\": base58, \"text\"? }`") };
    let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let derivation = base64(&sdp_intents_bunker_text::derivation_message(&owner));
    let text = serde_json::from_slice::<Value>(input).ok().and_then(|input| input.get("text").cloned());

    match text {
        None => json!({ "derivation": derivation }),
        Some(Value::String(text)) => match PaddedText::of(text.as_bytes()) {
            Ok(padded) => json!({ "derivation": derivation, "spend": base64(padded.as_bytes()) }),
            Err(_) => error("the text is longer than a bunker signs"),
        },
        Some(_) => error("`text` is a string"),
    }
}

fn owner_of(input: &[u8]) -> Option<Address> {
    serde_json::from_slice::<Value>(input).ok()?.get("owner")?.as_str().and_then(from_base58)
}

fn error(message: &str) -> Value {
    json!({ "error": { "code": "badOwner", "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's vault is the one that the bunker program and the client derive, from a create key
    /// or from a bunker and an index.
    #[test]
    fn derives_the_addresses_that_the_client_derives() {
        let create_key = Address([5; 32]);
        let opened = BunkerAddresses::opened_by(&create_key).unwrap();
        let answer = |input: Value| bunker_json_answer(input.to_string().as_bytes());

        let from_key = answer(json!({ "createKey": base58(&create_key) }));
        assert_eq!(from_key, addresses_json(&opened));
        let bunker = base58(&opened.bunker());
        assert_eq!(answer(json!({ "bunker": bunker })), from_key);
        let third = BunkerAddresses::of(opened.bunker(), 3).unwrap();
        assert_eq!(answer(json!({ "bunker": bunker, "vaultIndex": 3 })), addresses_json(&third));

        for refused in [json!({}), json!({ "owner": bunker }), json!({ "bunker": bunker, "vaultIndex": 256 })] {
            assert_eq!(answer(refused)["error"]["code"], "badBunker");
        }
    }

    /// The module's input: `request`, then each account that the page read.
    fn input(request: &Value, accounts: &[(Address, Option<sdp_intents_planner::Account>)]) -> Vec<u8> {
        crate::tests::encoded(request.to_string().as_bytes(), accounts)
    }

    fn bunker_account(owner: &Address, create_key: &Address) -> sdp_intents_planner::Account {
        use sdp_intents_check_call::bunker::BunkerHeaderV1;
        let data = BunkerHeaderV1::new(owner, OwnerKind::Ed25519, create_key).account_data(&[]).unwrap();

        sdp_intents_planner::Account { owner: BUNKER_PROGRAM, lamports: 1, data }
    }

    /// The page reads the key account, then each listed bunker, and keeps the bunkers that still name
    /// the owner. An owner with no key account owns no bunker.
    #[test]
    fn lists_the_bunkers_that_the_owner_still_owns() {
        use sdp_intents_check_call::bunker::{bunker_address, OwnerKeyHeaderV1};

        let (owner, other) = (Address([3; 32]), Address([8; 32]));
        let keys = [Address([4; 32]), Address([5; 32])];
        let bunkers = keys.map(|key| bunker_address(&key).unwrap());
        let key_account = key_account_address(OwnerKind::Ed25519, &owner).unwrap();
        let list = [&OwnerKeyHeaderV1::new(0).to_bytes()[..], &bunkers.map(|bunker| bunker.0).concat()].concat();
        let listed = sdp_intents_planner::Account { owner: BUNKER_PROGRAM, lamports: 1, data: list };
        let request = json!({ "owner": base58(&owner), "ownerKind": 0 });
        let answer = |accounts: &[(Address, Option<sdp_intents_planner::Account>)]| {
            owned_bunkers_json_answer(&input(&request, accounts))
        };

        assert_eq!(answer(&[]), fetch(&[key_account]));
        assert_eq!(answer(&[(key_account, None)]), json!({ "bunkers": [] }));
        let read_key = [(key_account, Some(listed))];
        assert_eq!(answer(&read_key), fetch(&bunkers));

        let read = [
            read_key[0].clone(),
            (bunkers[0], Some(bunker_account(&owner, &keys[0]))),
            (bunkers[1], Some(bunker_account(&other, &keys[1]))),
        ];
        let expected = owned_json(bunkers[0], &keys[0]).unwrap();
        assert_eq!(answer(&read), json!({ "bunkers": [expected] }));
        assert_eq!(expected["createKey"], base58(&keys[0]));
    }

    /// A spend's text is padded with spaces to its circuit's size, as the program commits to it.
    #[test]
    fn pads_the_text_to_its_circuit() {
        let owner = base58(&Address([5; 32]));
        let answer = owner_messages_json_answer(json!({ "owner": owner, "text": "hi" }).to_string().as_bytes());
        let spend = base64::engine::general_purpose::STANDARD.decode(answer["spend"].as_str().unwrap()).unwrap();

        assert_eq!(spend.len(), sdp_intents_bunker_proof::SMALL_TEXT);
        assert!(spend.starts_with(b"hi ") && spend.iter().skip(2).all(|byte| *byte == b' '));
        assert!(answer["derivation"].is_string());
    }
}
