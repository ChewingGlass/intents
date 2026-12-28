//! A landed transaction's token balances, and the measured outputs of each intent that a plan holds
//! (`DESIGN.md`, 4.1).

use intents_spec::{Address, Interface, ValueRef};

use serde_json::{json, Map, Value};

use intents_engine::{Absence, Landing, MeasuredValue, Payers, Recipe, TokenBalance};

use crate::json::{base58, from_base58};
use crate::PlanError;

/// What a landed transaction shows: its slot, and every token balance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LandedTransaction {
    pub slot: u64,
    pub block_time: Option<i64>,
    pub balances: Vec<TokenBalance>,
}

/// One intent of a plan, as its JSON holds it: its documents and its outputs.
#[derive(Clone, Debug)]
pub struct LandedIntent<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
    pub intent: &'a [u8],
    pub outputs: &'a [u8],
    /// The transaction holds other intents too.
    pub shared: bool,
}

/// A measured output by name, and its value or why it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasuredOutput {
    pub name: String,
    pub value: MeasuredValue,
}

/// The mint of a measured output's `amount` display, which the caller reads the decimals of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasuredMint {
    pub output: u8,
    pub mint: Address,
}

impl LandedTransaction {
    /// `landed` is a `getTransaction` answer with its `meta`. A transaction that failed changed
    /// nothing, so it is refused.
    pub fn read(landed: &Value) -> Result<Self, String> {
        let meta = landed.get("meta").filter(|meta| meta.is_object()).ok_or("the transaction has no `meta`")?;

        if !meta.get("err").is_none_or(Value::is_null) {
            return Err("the transaction failed".to_owned());
        }

        Ok(Self {
            slot: landed.get("slot").and_then(Value::as_u64).unwrap_or_default(),
            block_time: landed.get("blockTime").and_then(Value::as_i64),
            balances: token_balances(meta)?,
        })
    }
}

/// Each measured output of the intent's interface, in order.
pub fn measured_outputs(
    intent: &LandedIntent<'_>,
    landed: &LandedTransaction,
) -> Result<Vec<MeasuredOutput>, PlanError> {
    let recipe = recipe(intent)?;
    let landing = Landing { balances: &landed.balances, shared: intent.shared };
    let interface = recipe.interface();

    interface
        .measured_outputs()?
        .iter()
        .zip((0u8..).map(intents_spec::Index::new))
        .map(|(output, index)| {
            let name = String::from_utf8_lossy(interface.text(output.name)?).into_owned();

            Ok(MeasuredOutput { name, value: recipe.measured_output(intent.outputs, &landing, index)? })
        })
        .collect()
}

/// The mint of each measured output that has an `amount` display.
pub fn measured_mints(intent: &LandedIntent<'_>) -> Result<Vec<MeasuredMint>, PlanError> {
    let recipe = recipe(intent)?;
    let interface = recipe.interface();
    let outputs = crate::read_json::outputs_json(interface, intent.outputs)?;

    interface
        .measured_outputs()?
        .iter()
        .zip(0u8..)
        .filter_map(|(output, index)| Some((output.amount_mint().ok()?, index)))
        .filter(|(mint, _)| !mint.is_none())
        .map(|(mint, index)| {
            // A measured output's mint is an input or an output of the interface. No other source names
            // an address that the signer's documents bind.
            let address = match mint {
                ValueRef::Input(input) => input_address(&recipe, input),
                ValueRef::Output(output) => output_address(interface, &outputs, u8::from(output)),
                ValueRef::None(_)
                | ValueRef::Payer(_)
                | ValueRef::Account(_)
                | ValueRef::Address(_)
                | ValueRef::ImplementationAddress(_)
                | ValueRef::Literal(_)
                | ValueRef::ImplementationLiteral(_)
                | ValueRef::Bumps(_)
                | ValueRef::ImplementationInput(_)
                | ValueRef::NestedCall(_) => None,
            };

            Ok(MeasuredMint { output: index, mint: address.ok_or(PlanError::ReadOutput(index))? })
        })
        .collect()
}

/// `{ "<name>": <value>, … }` for each value, and `{ "<name>": "<reason>" }` for each output with
/// none. An output with an `amount` display reads as Solana RPC writes a token amount.
pub fn measured_json(outputs: &[MeasuredOutput], amounts: &[(MeasuredMint, u8)]) -> Value {
    let values: Map<String, Value> = outputs
        .iter()
        .zip(0u8..)
        .filter_map(|(output, index)| match &output.value {
            MeasuredValue::Value(value) => Some((output.name.clone(), value_json(index, *value, amounts))),
            MeasuredValue::Absent(_) => None,
        })
        .collect();
    let absent: Map<String, Value> = outputs
        .iter()
        .filter_map(|output| match output.value {
            MeasuredValue::Absent(absence) => Some((output.name.clone(), Value::from(absence_text(absence)))),
            MeasuredValue::Value(_) => None,
        })
        .collect();

    json!({ "outputs": values, "absent": absent })
}

pub fn absence_text(absence: Absence) -> &'static str {
    match absence {
        Absence::Unbound => "unbound",
        Absence::NoBalance => "noBalance",
        Absence::Opposite => "opposite",
        Absence::Shared => "shared",
        Absence::NoAccountData => "noAccountData",
    }
}

fn value_json(index: u8, value: u128, amounts: &[(MeasuredMint, u8)]) -> Value {
    let text = value.to_string();

    match amounts.iter().find(|(mint, _)| mint.output == index) {
        Some((mint, decimals)) => json!({
            "amount": text,
            "decimals": decimals,
            "uiAmountString": intents_render::with_decimals(text.clone(), Some(*decimals)),
            "mint": base58(&mint.mint),
        }),
        None => Value::from(text),
    }
}

/// A measured output reads no payer, so the recipe takes the zero address for both. `execute` checked
/// the amounts, and the intent states zero for an input that it measured, so no bound runs again.
fn recipe<'a>(intent: &LandedIntent<'a>) -> Result<Recipe<'a>, PlanError> {
    const NO_PAYER: Address = Address([0; 32]);

    Ok(Recipe::parse_unbounded(
        intent.interface,
        intent.implementation,
        intent.intent,
        Payers { fee: &NO_PAYER, rent: &NO_PAYER },
    )?)
}

fn input_address(recipe: &Recipe<'_>, input: intents_spec::Index<intents_spec::wire::Inputs>) -> Option<Address> {
    let bytes = recipe.intent().input(input.into()).ok()?;
    let bytes = match bytes.len() {
        33 => bytes.get(1..)?,
        _ => bytes,
    };

    bytes.try_into().ok().map(Address)
}

fn output_address(interface: &Interface<'_>, outputs: &Map<String, Value>, index: u8) -> Option<Address> {
    let output = interface.outputs().ok()?.get(usize::from(index))?;
    let name = core::str::from_utf8(interface.text(output.name).ok()?).ok()?;
    let text = outputs.get(name)?.as_str()?;

    from_base58(text)
}

fn address(text: Option<&str>) -> Option<Address> {
    from_base58(text?)
}

/// One balance for each token account in either list. An account missing from one list held
/// nothing then.
fn token_balances(meta: &Value) -> Result<Vec<TokenBalance>, String> {
    let entries = |key: &str| -> Result<Vec<(usize, Address, Address, u64)>, String> {
        let listed = match meta.get(key) {
            None | Some(Value::Null) => return Ok(Vec::new()),
            Some(listed) => listed.as_array().ok_or_else(|| format!("`{key}` is not a list"))?,
        };

        listed
            .iter()
            .map(|entry| {
                let index =
                    entry.get("accountIndex").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
                let owner = address(entry.get("owner").and_then(Value::as_str));
                let mint = address(entry.get("mint").and_then(Value::as_str));
                let amount =
                    entry.pointer("/uiTokenAmount/amount").and_then(Value::as_str).and_then(|text| text.parse().ok());

                match (index, owner, mint, amount) {
                    (Some(index), Some(owner), Some(mint), Some(amount)) => Ok((index, owner, mint, amount)),
                    _ => Err(format!("an entry of `{key}` does not read")),
                }
            })
            .collect()
    };
    let (before, after) = (entries("preTokenBalances")?, entries("postTokenBalances")?);
    let mut accounts: Vec<usize> = before.iter().chain(&after).map(|(index, ..)| *index).collect();
    accounts.sort_unstable();
    accounts.dedup();

    accounts
        .into_iter()
        .map(|account| {
            let find =
                |list: &[(usize, Address, Address, u64)]| list.iter().find(|(index, ..)| *index == account).copied();
            let (first, last) = (find(&before), find(&after));
            let (_, owner, mint, _) = first.or(last).ok_or("no such account")?;

            Ok(TokenBalance {
                owner,
                mint,
                before: first.map_or(0, |(.., amount)| amount),
                after: last.map_or(0, |(.., amount)| amount),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_balance_starts_and_ends_at_zero_when_its_account_does_not_exist() {
        let owner = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
        let mint = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
        let entry = |index: u64, amount: &str| json!({ "accountIndex": index, "owner": owner, "mint": mint, "uiTokenAmount": { "amount": amount } });
        let meta =
            json!({ "preTokenBalances": [entry(1, "500")], "postTokenBalances": [entry(1, "200"), entry(2, "40")] });
        let balances = token_balances(&meta).unwrap();

        assert_eq!(
            balances.iter().map(|balance| (balance.before, balance.after)).collect::<Vec<_>>(),
            [(500, 200), (0, 40)]
        );
    }

    #[test]
    fn a_failed_transaction_lands_nothing() {
        let landed = json!({ "slot": 1, "meta": { "err": { "InstructionError": [0, "Custom"] } } });

        assert_eq!(LandedTransaction::read(&landed), Err("the transaction failed".to_owned()));
    }
}
