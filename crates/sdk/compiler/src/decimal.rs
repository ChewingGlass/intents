//! Token amounts as decimals. An input whose display names a mint takes base units as a string,
//! such as `"1626367"`, or a decimal, `{ "decimal": "1.626367" }`. The object form is explicit, so
//! a decimal is never read as base units. The caller reads the decimals of each mint that a decimal
//! names, and the request is rewritten in base units before it compiles. The documents and
//! `execute` therefore see only base units.
//!
//! A display can name the mint by an output, such as a vault's share mint. The amount then takes a
//! decimal only when the implementation binds that output to an account. The caller resolves the
//! account's address with the amounts at zero, and the planner refuses a build that returns
//! another address for the output.

pub use intents_spec::values::mint::{mint_decimals, MintAccount};
use intents_spec::{Address, BaseType, Implementation, Interface, ValueRef};
use serde_json::Value;

use crate::diagnostic::{Code, Diagnostic, Report};
use crate::encoding::{address, base58};
use crate::{Catalog, IdRange};

/// The decimals of one mint, as the caller read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MintDecimals {
    pub mint: Address,
    pub decimals: u8,
}

/// An output of intent `intent` of a request that the implementation binds to an account, and that
/// an amount takes its decimals from. Intent 0 is a request that holds one intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundOutput {
    pub intent: usize,
    pub output: u8,
}

/// The address of a bound output's account, as the caller resolved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundMint {
    pub bound: BoundOutput,
    pub mint: Address,
}

/// Where a decimal amount's decimals come from: a mint, or a `u8` input of the request itself.
#[derive(Clone, Copy)]
enum AmountMint {
    Input(Address),
    Bound(BoundOutput),
    Decimals(u8),
}

impl AmountMint {
    fn address(self, bound: &[BoundMint]) -> Option<Address> {
        match self {
            Self::Input(mint) => Some(mint),
            Self::Bound(output) => bound.iter().find(|known| known.bound == output).map(|known| known.mint),
            Self::Decimals(_) => None,
        }
    }
}

/// One decimal amount of a request, and where its mint comes from.
struct DecimalAmount {
    pointer: String,
    mint: AmountMint,
    text: String,
}

/// Each bound output that a decimal amount of `request` takes its mint from, once. The caller
/// resolves each with [`with_zero_amounts`].
pub fn bound_outputs(request: &Value, catalog: &Catalog) -> Vec<BoundOutput> {
    let outputs = decimal_amounts(request, catalog).amounts.into_iter().filter_map(|amount| match amount.mint {
        AmountMint::Bound(output) => Some(output),
        AmountMint::Input(_) | AmountMint::Decimals(_) => None,
    });

    unique(outputs)
}

/// `request` with each decimal amount at zero base units, so that it compiles before the mints of
/// bound outputs are known. An account address must not depend on an amount.
pub fn with_zero_amounts(request: &Value, catalog: &Catalog) -> Value {
    let mut zeroed = request.clone();

    for amount in decimal_amounts(request, catalog).amounts {
        if let Some(slot) = zeroed.pointer_mut(&amount.pointer) {
            *slot = Value::from("0");
        }
    }

    zeroed
}

/// Each mint that a decimal amount of `request` names, once. `request` is a plan request or one
/// intent. A bound output's mint is in `bound`.
pub fn decimal_mints(request: &Value, catalog: &Catalog, bound: &[BoundMint]) -> Vec<Address> {
    unique(decimal_amounts(request, catalog).amounts.into_iter().filter_map(|amount| amount.mint.address(bound)))
}

fn unique<T: PartialEq>(items: impl Iterator<Item = T>) -> Vec<T> {
    items.fold(Vec::new(), |mut kept, item| {
        if !kept.contains(&item) {
            kept.push(item);
        }

        kept
    })
}

/// `request` with each decimal amount in base units, from the decimals of its mint.
pub fn with_base_units(
    request: &Value,
    catalog: &Catalog,
    bound: &[BoundMint],
    decimals: &[MintDecimals],
) -> Result<Value, Report> {
    let Found { amounts, mut diagnostics } = decimal_amounts(request, catalog);
    let mut rewritten = request.clone();

    for amount in amounts {
        let mint_decimals = |mint: AmountMint| {
            let mint = mint
                .address(bound)
                .ok_or_else(|| "the address of the output that names the mint is not resolved".to_owned())?;

            decimals
                .iter()
                .find(|known| known.mint == mint)
                .map(|known| known.decimals)
                .ok_or_else(|| format!("the decimals of mint {} are unknown", base58(&mint)))
        };
        let amount_decimals = match amount.mint {
            AmountMint::Decimals(stated) => Ok(stated),
            AmountMint::Input(_) | AmountMint::Bound(_) => mint_decimals(amount.mint),
        };
        let converted = amount_decimals.and_then(|known| base_units(&amount.text, known));

        match (converted, rewritten.pointer_mut(&amount.pointer)) {
            (Ok(units), Some(slot)) => *slot = Value::from(units),
            (Err(message), _) => diagnostics.push(Diagnostic::new(Code::InvalidValue, &amount.pointer, message)),
            (Ok(_), None) => diagnostics.push(Diagnostic::new(Code::Internal, &amount.pointer, "the amount moved")),
        }
    }

    match diagnostics.is_empty() {
        true => Ok(rewritten),
        false => Err(Report { diagnostics, syntax: None }),
    }
}

/// `"1.5"` with 6 decimals is `"1500000"`. A decimal with more fractional digits than the mint has,
/// or above `u64::MAX` base units, is refused.
fn base_units(text: &str, decimals: u8) -> Result<String, String> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits_only = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());

    if whole.is_empty() || !digits_only(whole) || !digits_only(fraction) || (text.contains('.') && fraction.is_empty())
    {
        return Err(format!("`{text}` is not a decimal such as `1.5`"));
    }

    if fraction.len() > usize::from(decimals) {
        return Err(format!("`{text}` has more than the mint's {decimals} decimals"));
    }

    let padded = format!("{whole}{fraction:0<width$}", width = usize::from(decimals));
    let units = padded.parse::<u64>().map_err(|_| format!("`{text}` is more base units than a u64 holds"))?;

    Ok(units.to_string())
}

/// The decimal amounts of a request, and what is wrong with the ones that cannot be read.
struct Found {
    amounts: Vec<DecimalAmount>,
    diagnostics: Vec<Diagnostic>,
}

fn decimal_amounts(request: &Value, catalog: &Catalog) -> Found {
    let intents: Vec<(String, &Value)> = match request.get("intents").and_then(Value::as_array) {
        Some(intents) => {
            intents.iter().enumerate().map(|(index, intent)| (format!("/intents/{index}"), intent)).collect()
        }
        None => vec![(String::new(), request)],
    };
    let mut found = Found { amounts: Vec::new(), diagnostics: Vec::new() };

    for (index, (pointer, intent)) in intents.into_iter().enumerate() {
        let intent = RequestIntent { index, pointer: &pointer, value: intent };
        intent.amounts(catalog, &mut found);
    }

    found
}

/// One intent of a request, at its place.
struct RequestIntent<'r> {
    index: usize,
    pointer: &'r str,
    value: &'r Value,
}

impl RequestIntent<'_> {
    /// The interface tells which inputs are amounts, and the input or the output that names each
    /// one's mint. An intent whose interface is unknown is left for the compile to report.
    fn amounts(&self, catalog: &Catalog, found: &mut Found) {
        let Some(compiled) = self.document("interface").and_then(|range| catalog.interface(&range)) else {
            return;
        };
        let Ok(interface) = Interface::parse(&compiled.bytes) else { return };
        let (Ok(inputs), Ok(addresses)) = (interface.inputs(), interface.addresses()) else { return };
        let names: Vec<&str> = compiled.schema.inputs.iter().map(|field| field.name.as_str()).collect();
        let values = self.value.get("inputs");

        for (name, input) in names.iter().zip(inputs) {
            let Some(decimal) = values.and_then(|values| values.get(*name)).and_then(|value| value.get("decimal"))
            else {
                continue;
            };
            let input_pointer = format!("{}/inputs/{name}", self.pointer);
            let reference = input.amount_mint().ok();
            let input_index = reference.and_then(|reference| reference.input()).map(u8::from);
            let output_index = reference.and_then(|reference| reference.output()).map(u8::from);
            let decimals_input = |index: u8| {
                let is_u8 = inputs.get(usize::from(index))?.value_type().ok()?.base == BaseType::U8;
                let value = values?.get(*names.get(usize::from(index))?)?;
                let stated = value.as_u64().or_else(|| value.as_str()?.parse().ok())?;

                is_u8.then(|| u8::try_from(stated).ok()).flatten()
            };
            let mint = match reference {
                Some(ValueRef::Input(_)) if input_index.and_then(decimals_input).is_some() => {
                    input_index.and_then(decimals_input).map(AmountMint::Decimals)
                }
                Some(ValueRef::Input(input)) => names
                    .get(usize::from(input))
                    .and_then(|mint_name| values?.get(*mint_name)?.as_str())
                    .and_then(|text| address(text).ok())
                    .map(|mint| AmountMint::Input(Address(mint))),
                Some(ValueRef::Output(output)) => self
                    .binds(catalog, output.into())
                    .then_some(AmountMint::Bound(BoundOutput { intent: self.index, output: output.into() })),
                Some(ValueRef::Address(address)) => addresses.get(usize::from(address)).copied().map(AmountMint::Input),
                _ => None,
            };

            match (mint, decimal.as_str()) {
                (Some(mint), Some(text)) => {
                    found.amounts.push(DecimalAmount { pointer: input_pointer, mint, text: text.to_owned() })
                }
                (None, _) => {
                    let output = output_index.and_then(|output| compiled.schema.outputs.get(usize::from(output)));
                    let message = match output {
                        Some(output) => format!(
                            "`{name}` is an amount of output `{}`, which the implementation does not bind to an account, so it takes base units",
                            output.name
                        ),
                        None => format!("`{name}` is not an amount of a mint that the intent names, so it takes no decimal"),
                    };

                    found.diagnostics.push(Diagnostic::new(Code::InvalidValue, &input_pointer, message));
                }
                (_, None) => found.diagnostics.push(Diagnostic::new(
                    Code::WrongType,
                    &input_pointer,
                    "`decimal` is a string such as \"1.5\"",
                )),
            }
        }
    }

    /// The range of the interface or the implementation that the intent names. The compile resolves
    /// it to the same version, and reports a range that does not parse.
    fn document(&self, key: &str) -> Option<IdRange> {
        IdRange::parse(self.value.get(key)?.as_str()?).ok()
    }

    /// The intent's implementation binds output `output` to an account.
    fn binds(&self, catalog: &Catalog, output: u8) -> bool {
        let Some(compiled) = self.document("implementation").and_then(|range| catalog.implementation(&range)) else {
            return false;
        };

        Implementation::parse(&compiled.bytes)
            .and_then(|implementation| implementation.output_accounts())
            .is_ok_and(|accounts| accounts.iter().any(|account| u8::from(account.output) == output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{edit, one_line};

    #[test]
    fn converts_a_decimal_to_base_units() {
        assert_eq!(base_units("1.626367", 6), Ok("1626367".to_owned()));
        assert_eq!(base_units("1.5", 6), Ok("1500000".to_owned()));
        assert_eq!(base_units("2", 9), Ok("2000000000".to_owned()));
        assert_eq!(base_units("0.000001", 6), Ok("1".to_owned()));
    }

    #[test]
    fn refuses_more_decimals_than_the_mint_and_malformed_text() {
        assert!(base_units("1.0000001", 6).is_err());
        assert!(base_units("1.", 6).is_err());
        assert!(base_units(".5", 6).is_err());
        assert!(base_units("-1", 6).is_err());
        assert!(base_units("1e6", 6).is_err());
        assert!(base_units("18446744073709.551616", 6).is_err());
    }

    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

    fn catalog() -> Catalog {
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32]))
            .with_publisher("chewing.glass", Address([9; 32]));
        catalog
            .compile_interface(include_str!(
                "../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"
            ))
            .unwrap();

        catalog
    }

    fn transfer(amount: Value, to: Value) -> Value {
        serde_json::json!({ "intents": [{
            "interface": "solana.org/token.transfer@^1",
            "inputs": { "from": USDC, "to": to, "mint": USDC, "amount": amount }
        }] })
    }

    #[test]
    fn rewrites_a_decimal_amount_in_the_base_units_of_its_mint() {
        let catalog = catalog();
        let request = transfer(serde_json::json!({ "decimal": "1.5" }), Value::from(USDC));
        let usdc = Address(address(USDC).unwrap());

        assert_eq!(decimal_mints(&request, &catalog, &[]), [usdc]);

        let rewritten = with_base_units(&request, &catalog, &[], &[MintDecimals { mint: usdc, decimals: 6 }]).unwrap();
        assert_eq!(rewritten.pointer("/intents/0/inputs/amount"), Some(&Value::from("1500000")));

        let base_units = transfer(Value::from("1500000"), Value::from(USDC));
        assert_eq!(with_base_units(&base_units, &catalog, &[], &[]).unwrap(), base_units);
    }

    #[test]
    fn refuses_a_decimal_on_an_input_that_is_not_an_amount() {
        let request = transfer(Value::from("1"), serde_json::json!({ "decimal": "1" }));
        let report = with_base_units(&request, &catalog(), &[], &[]).unwrap_err();

        assert_eq!(report.diagnostics.len(), 1);
    }

    const WITHDRAW: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/vault/withdraw.json");
    const KAMINO_WITHDRAW: &str =
        include_str!("../../../../definitions/chewing.glass/compiled/implementations/kamino/vault/withdraw.json");
    const SHARE_MINT: &str = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";

    fn withdrawals(implementation: &str) -> Catalog {
        let mut catalog = crate::test_support::with_reads(
            Catalog::default()
                .with_publisher("solana.org", Address([7; 32]))
                .with_publisher("chewing.glass", Address([9; 32])),
        );
        catalog.compile_interface(WITHDRAW).unwrap();
        catalog.compile_implementation(implementation).unwrap();

        catalog
    }

    fn withdraw(shares: Value) -> Value {
        serde_json::json!({ "intents": [{
            "interface": "solana.org/vault.withdraw@^1",
            "implementation": "chewing.glass/kamino.vault.withdraw@^1",
            "inputs": { "owner": USDC, "vault": USDC, "asset": USDC, "shares": shares, "minAmount": { "decimal": "1" } }
        }] })
    }

    /// `shares` takes the decimals of the share mint, which Kamino's builder recipe binds to an account.
    #[test]
    fn a_decimal_of_a_bound_output_takes_the_decimals_of_its_account() {
        let catalog = withdrawals(KAMINO_WITHDRAW);
        let request = withdraw(serde_json::json!({ "decimal": "0.9" }));
        let bound = BoundOutput { intent: 0, output: 0 };

        assert_eq!(bound_outputs(&request, &catalog), [bound]);
        assert_eq!(with_zero_amounts(&request, &catalog).pointer("/intents/0/inputs/shares"), Some(&Value::from("0")));

        let usdc = Address(address(USDC).unwrap());
        let share_mint = Address(address(SHARE_MINT).unwrap());
        let bound = [BoundMint { bound, mint: share_mint }];
        assert_eq!(decimal_mints(&request, &catalog, &bound), [share_mint, usdc]);

        let decimals = [MintDecimals { mint: share_mint, decimals: 6 }, MintDecimals { mint: usdc, decimals: 6 }];
        let rewritten = with_base_units(&request, &catalog, &bound, &decimals).unwrap();
        assert_eq!(rewritten.pointer("/intents/0/inputs/shares"), Some(&Value::from("900000")));
        assert_eq!(rewritten.pointer("/intents/0/inputs/minAmount"), Some(&Value::from("1000000")));
    }

    #[test]
    fn a_decimal_of_an_unbound_output_is_refused_and_base_units_still_pass() {
        let unbound = edit(&one_line(KAMINO_WITHDRAW), r#", "outputs": { "shareMint": "shareMint" }"#, "");
        let catalog = withdrawals(&unbound);

        let report =
            with_base_units(&withdraw(serde_json::json!({ "decimal": "0.9" })), &catalog, &[], &[]).unwrap_err();
        assert_eq!(report.diagnostics.len(), 2);
        assert!(report.diagnostics[0].message.contains("does not bind to an account"));
        assert!(bound_outputs(&withdraw(serde_json::json!({ "decimal": "0.9" })), &catalog).is_empty());

        let usdc = Address(address(USDC).unwrap());
        let decimals = [MintDecimals { mint: usdc, decimals: 6 }];
        let rewritten = with_base_units(&withdraw(Value::from("900000")), &catalog, &[], &decimals).unwrap();
        assert_eq!(rewritten.pointer("/intents/0/inputs/shares"), Some(&Value::from("900000")));
    }
}
