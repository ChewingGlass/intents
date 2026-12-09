//! One landed transaction of a wallet's history, read from RPC's `getTransaction` answer with the
//! transaction in base64: every registry call, top-level or inner, in the order that it ran. An
//! inner call keeps the top-level instruction that made it, such as a bunker's `execute`, which
//! holds the owner's signature. [`program_calls`] reads the calls of another program the same way.

use base64::Engine as _;
use serde_json::Value;

use sdp_intents_client::json::from_base58;
use sdp_intents_client::message::read_transaction;
use sdp_intents_planner::REGISTRY_PROGRAM;
use sdp_intents_spec::Address;

/// A registry instruction's data, and its accounts in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryCall {
    pub data: Vec<u8>,
    pub accounts: Vec<Address>,
    /// The top-level instruction that made an inner call.
    pub parent: Option<ProgramCall>,
}

/// An instruction: its program, its data, and its accounts in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramCall {
    pub program: Address,
    pub data: Vec<u8>,
    pub accounts: Vec<Address>,
}

/// What a wallet's history shows of one transaction, besides its signature entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedRead {
    pub calls: Vec<RegistryCall>,
    /// The change of the wallet's lamports, when the transaction names the wallet as a key.
    pub lamports_change: Option<i128>,
}

impl LandedRead {
    pub fn read(answer: &Value, wallet: &Address) -> Result<Self, String> {
        let decoded = Decoded::read(answer)?;
        let registry_call = |call: &ProgramCall| {
            (call.program == REGISTRY_PROGRAM).then(|| RegistryCall {
                data: call.data.clone(),
                accounts: call.accounts.clone(),
                parent: None,
            })
        };

        let calls = decoded
            .top_level
            .iter()
            .zip(0u64..)
            .flat_map(|(parent, position)| {
                let made = decoded
                    .inner
                    .iter()
                    .filter(move |inner| inner.parent == position)
                    .filter_map(move |inner| registry_call(&inner.call))
                    .map(move |call| RegistryCall { parent: Some(parent.clone()), ..call });

                registry_call(parent).into_iter().chain(made)
            })
            .collect();

        Ok(Self { calls, lamports_change: lamports_change(decoded.meta, &decoded.keys, wallet) })
    }
}

/// Every call of `program` in a landed transaction, top-level or inner, in the order that it ran.
pub fn program_calls(answer: &Value, program: &Address) -> Result<Vec<ProgramCall>, String> {
    let decoded = Decoded::read(answer)?;

    Ok(decoded
        .top_level
        .iter()
        .zip(0u64..)
        .flat_map(|(top_level, position)| {
            let made = decoded.inner.iter().filter(move |inner| inner.parent == position).map(|inner| &inner.call);

            std::iter::once(top_level).chain(made)
        })
        .filter(|call| call.program == *program)
        .cloned()
        .collect())
}

/// A transaction's instructions with their keys resolved, and its status meta.
struct Decoded<'a> {
    top_level: Vec<ProgramCall>,
    inner: Vec<InnerCall>,
    keys: Vec<Address>,
    meta: &'a Value,
}

impl<'a> Decoded<'a> {
    fn read(answer: &'a Value) -> Result<Self, String> {
        let encoded = answer.pointer("/transaction/0").and_then(Value::as_str).ok_or("the answer has no base64")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|error| error.to_string())?;
        let signed = read_transaction(&bytes).map_err(|error| error.to_string())?;
        let message = signed.message.solana();
        let meta = answer.get("meta").filter(|meta| meta.is_object()).ok_or("the answer has no `meta`")?;

        let static_keys = message.static_account_keys().iter().map(|key| Address(key.to_bytes()));
        let keys: Vec<Address> =
            static_keys.chain(loaded(meta, "writable")?).chain(loaded(meta, "readonly")?).collect();
        let inner = inner_calls(meta, &keys)?;
        let top_level = message
            .instructions()
            .iter()
            .map(|instruction| {
                program_call(&keys, instruction.program_id_index, &instruction.accounts, &instruction.data)
            })
            .collect::<Result<_, _>>()?;

        Ok(Self { top_level, inner, keys, meta })
    }
}

/// An inner call, and the top-level instruction that made it.
struct InnerCall {
    parent: u64,
    call: ProgramCall,
}

fn inner_calls(meta: &Value, keys: &[Address]) -> Result<Vec<InnerCall>, String> {
    let groups = meta.get("innerInstructions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut calls = Vec::new();

    for group in groups {
        let parent = group.get("index").and_then(Value::as_u64).ok_or("an inner group has no `index`")?;
        let instructions = group.get("instructions").and_then(Value::as_array).ok_or("an inner group has no list")?;

        for instruction in instructions {
            let program = instruction.get("programIdIndex").and_then(Value::as_u64).ok_or("no `programIdIndex`")?;
            let accounts = instruction.get("accounts").and_then(Value::as_array).ok_or("no `accounts`")?;
            let accounts = accounts
                .iter()
                .map(|index| index.as_u64().and_then(|index| u8::try_from(index).ok()))
                .collect::<Option<Vec<u8>>>()
                .ok_or("an inner account is not an index")?;
            let data = instruction.get("data").and_then(Value::as_str).ok_or("no inner `data`")?;
            let data = bs58::decode(data).into_vec().map_err(|error| error.to_string())?;
            let program = u8::try_from(program).map_err(|_| "an inner program is not an index")?;

            calls.push(InnerCall { parent, call: program_call(keys, program, &accounts, &data)? });
        }
    }

    Ok(calls)
}

fn program_call(keys: &[Address], program: u8, accounts: &[u8], data: &[u8]) -> Result<ProgramCall, String> {
    let key = |index: &u8| keys.get(usize::from(*index)).copied().ok_or("an index has no key");

    Ok(ProgramCall {
        program: key(&program)?,
        data: data.to_vec(),
        accounts: accounts.iter().map(key).collect::<Result<Vec<_>, _>>()?,
    })
}

/// The addresses of one kind that the lookup tables loaded.
fn loaded(meta: &Value, kind: &str) -> Result<Vec<Address>, String> {
    let listed = meta.pointer(&format!("/loadedAddresses/{kind}")).and_then(Value::as_array);

    listed
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|text| text.as_str().and_then(from_base58).ok_or_else(|| format!("a loaded `{kind}` is not an address")))
        .collect()
}

fn lamports_change(meta: &Value, keys: &[Address], wallet: &Address) -> Option<i128> {
    let position = keys.iter().position(|key| key == wallet)?;
    let balance = |list: &str| meta.get(list)?.as_array()?.get(position)?.as_u64().map(i128::from);

    balance("postBalances")?.checked_sub(balance("preBalances")?)
}
