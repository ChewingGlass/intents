//! `AddScopeEntry`: one scope entry from typed parts, for a story action such as "only send to your
//! contacts". The implementation states the fixed text of the entry, and its inputs give up to three
//! values. The builder prints each value in the one form that `scope_entries` accepts, then widens
//! the scope as `WidenScope` does. So the registry checks the lock, the delay and the limits alike.

use alloc::string::{String, ToString};
use alloc::vec;

use anchor_lang::prelude::*;
use intents_builder::token::Mint;
use intents_builder::Build;
use intents_render::{base58, with_decimals};
use intents_spec::values::mint::{mint_decimals, NATIVE_MINT};

use crate::builder::refusal::{Refusal, Stop};
use crate::builder::update_scope::widen;
use crate::{EntryValueV1, ScopeEntryAdditionV1, ScopeWideningV1};

type Built = core::result::Result<(), Stop>;

/// The output is the entry as the scope stores it, so the message can print it.
pub fn add_entry(build: &mut Build<'_>, authority: &Address, change: &ScopeEntryAdditionV1<'_>) -> Built {
    let entry = entry_text(build, change)?;
    let widening = ScopeWideningV1 { scope: change.scope, entries: vec![entry.clone()] };
    widen(build, authority, &widening)?;

    build.output_bytes(entry.as_bytes())?;

    Ok(())
}

fn entry_text(build: &mut Build<'_>, change: &ScopeEntryAdditionV1<'_>) -> core::result::Result<String, Stop> {
    let parts =
        [(&change.first, change.after_first), (&change.second, change.after_second), (&change.third, change.end)];
    let mut entry = String::from(literal(change.start)?);
    for (value, after) in parts {
        entry.push_str(&printed(build, value)?);
        entry.push_str(literal(after)?);
    }

    Ok(entry)
}

fn literal(bytes: &[u8]) -> core::result::Result<&str, Refusal> {
    core::str::from_utf8(bytes).map_err(|_| Refusal::BadEntryValue)
}

/// A text value holds no space, so a value cannot add a limit or end the rule that the
/// implementation states.
fn printed(build: &mut Build<'_>, value: &EntryValueV1<'_>) -> core::result::Result<String, Stop> {
    match value {
        EntryValueV1::Nothing => Ok(String::new()),
        EntryValueV1::Text { text } => {
            let text = literal(text)?;
            let plain =
                !text.is_empty() && !text.chars().any(|character| character.is_whitespace() || character.is_control());

            match plain {
                true => Ok(text.to_string()),
                false => Err(Refusal::BadEntryValue.into()),
            }
        }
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
