//! `AddScopeEntry`: one scope entry from typed parts, for a story action such as "only send to your
//! contacts". The implementation states the fixed text of the entry, and its inputs give up to three
//! values. The builder prints each value in the one form that `scope_entries` accepts, then widens
//! the scope as `WidenScope` does. So the registry checks the lock, the delay and the limits alike.
//! `AddScopeEntries` builds one such entry for each item of a list, in one widening. An item's words,
//! such as an interface and the input that its limit names, fill `{0}` to `{2}` in the texts.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::token::Mint;
use intents_builder::Build;
use intents_render::{base58, with_decimals};
use intents_spec::values::mint::{mint_decimals, NATIVE_MINT};

use crate::builder::refusal::{Refusal, Stop};
use crate::builder::scope_entries::compile;
use crate::builder::update_scope::{widen_compiled, StoredScope};
use crate::{EntryValueV1, ScopeEntriesV1, ScopeEntryAdditionV1};

type Built = core::result::Result<(), Stop>;

/// The output is the entry as the scope stores it, so the message can print it. An `Amount` value
/// prints at its mint's decimals, and the entry's limit reads it at the decimals of the mint that
/// the interface names for it, so the two must be the same mint. The first round fetches the scope
/// with the mints of the values, so a story takes no more rounds than a widen.
pub fn add_entry(build: &mut Build<'_>, authority: &Address, change: &ScopeEntryAdditionV1<'_>) -> Built {
    let amount_mints = first_round(build, change)?;
    let entry = entry_text(build, change, &[])?;
    widen_by(build, authority, change, &amount_mints, core::slice::from_ref(&entry))?;
    build.output_bytes(entry.as_bytes())?;

    Ok(())
}

/// The entries of every item in one widening, so a story covers a list of actions in one text.
pub fn add_entries(build: &mut Build<'_>, authority: &Address, change: &ScopeEntriesV1<'_>) -> Built {
    let template = &change.entry;
    let amount_mints = first_round(build, template)?;
    let entries = change
        .items
        .iter()
        .map(|item| entry_text(build, template, &item_words(item)?))
        .collect::<core::result::Result<Vec<String>, Stop>>()?;
    if entries.is_empty() {
        return Err(Refusal::BadEntryValue.into());
    }

    widen_by(build, authority, template, &amount_mints, &entries)
}

/// Fetches the scope with the mints of the values, so a story takes no more rounds than a widen.
fn first_round(build: &mut Build<'_>, change: &ScopeEntryAdditionV1<'_>) -> core::result::Result<Vec<Address>, Stop> {
    let amount_mints: Vec<Address> =
        [&change.first, &change.second, &change.third].into_iter().filter_map(amount_mint).collect();
    let spl_mints = amount_mints.iter().filter(|mint| mint.to_bytes() != NATIVE_MINT.0).copied();
    let accounts: Vec<Address> = core::iter::once(change.scope).chain(spl_mints).collect();
    build.require_accounts(&accounts)?;

    Ok(amount_mints)
}

fn widen_by(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ScopeEntryAdditionV1<'_>,
    amount_mints: &[Address],
    entries: &[String],
) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let compiled = compile(build, entries)?;
    stored.holds_more(compiled.args.len())?;
    if !amount_mints.iter().all(|mint| compiled.amount_units.contains(mint)) {
        return Err(Refusal::AmountUnit.into());
    }

    widen_compiled(build, authority, &change.scope, compiled)
}

/// The words of an item, separated by one space. Each word is plain, as a text value is.
fn item_words(item: &str) -> core::result::Result<Vec<&str>, Refusal> {
    item.split(' ').map(plain).collect()
}

fn plain(text: &str) -> core::result::Result<&str, Refusal> {
    let plain = !text.is_empty() && !text.chars().any(|character| character.is_whitespace() || character.is_control());

    match plain {
        true => Ok(text),
        false => Err(Refusal::BadEntryValue),
    }
}

fn amount_mint(value: &EntryValueV1<'_>) -> Option<Address> {
    match value {
        EntryValueV1::Amount { mint, .. } => Some(*mint),
        EntryValueV1::Nothing | EntryValueV1::Text { .. } | EntryValueV1::Address { .. } => None,
    }
}

fn entry_text(
    build: &mut Build<'_>,
    change: &ScopeEntryAdditionV1<'_>,
    words: &[&str],
) -> core::result::Result<String, Stop> {
    let parts =
        [(&change.first, change.after_first), (&change.second, change.after_second), (&change.third, change.end)];
    let mut entry = filled(literal(change.start)?, words)?;
    for (value, after) in parts {
        entry.push_str(&printed(build, value)?);
        entry.push_str(&filled(literal(after)?, words)?);
    }

    Ok(entry)
}

fn literal(bytes: &[u8]) -> core::result::Result<&str, Refusal> {
    core::str::from_utf8(bytes).map_err(|_| Refusal::BadEntryValue)
}

/// `text` with each `{<n>}` replaced by the word `n` of the item.
fn filled(text: &str, words: &[&str]) -> core::result::Result<String, Refusal> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (index, tail) = after.split_once('}').ok_or(Refusal::BadEntryValue)?;
        let word = index.parse::<usize>().ok().and_then(|at| words.get(at)).ok_or(Refusal::MissingEntryWord)?;
        out.push_str(before);
        out.push_str(word);
        rest = tail;
    }
    out.push_str(rest);

    Ok(out)
}

/// A text value holds no space, so a value cannot add a limit or end the rule that the
/// implementation states.
fn printed(build: &mut Build<'_>, value: &EntryValueV1<'_>) -> core::result::Result<String, Stop> {
    match value {
        EntryValueV1::Nothing => Ok(String::new()),
        EntryValueV1::Text { text } => Ok(plain(literal(text)?)?.to_string()),
        EntryValueV1::Address { address } => Ok(base58(&intents_spec::Address(address.to_bytes()))),
        EntryValueV1::Amount { units, mint } => {
            let decimals = decimals_of(build, mint)?;

            Ok(with_decimals(units.to_string(), Some(decimals)))
        }
    }
}

fn decimals_of(build: &mut Build<'_>, mint: &Address) -> core::result::Result<u8, Stop> {
    let spec_mint = intents_spec::Address(mint.to_bytes());
    if spec_mint == NATIVE_MINT {
        return mint_decimals(&spec_mint, None).ok_or(Refusal::NoMint.into());
    }

    let views = build.require_accounts(&[*mint])?;
    let view = views.first().ok_or(Refusal::NoMint)?;

    Mint::read(view).map(|mint| mint.decimals).ok_or(Refusal::NoMint.into())
}
