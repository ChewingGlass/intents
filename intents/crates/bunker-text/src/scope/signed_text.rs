//! The scope text that the owner signs for the owner-signed `scope` instruction. The vault-signed
//! `widen_scope` and `narrow_scope` intents replace that instruction, and this file goes with it.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use sdp_intents_render::{base58, network_name, with_decimals};
use sdp_intents_spec::Address;

use super::{ScopeMode, ScopeRule};
use crate::nonce::EpochNonce;
use crate::policy::MessageWindow;

impl ScopeMode {
    /// Whether a text can change the scope to `next`. A scoped vault never returns to open.
    pub fn may_become(self, next: Self) -> bool {
        self.permits_all_of(next)
    }

    pub fn may_add(self) -> bool {
        true
    }

    pub fn may_remove(self) -> bool {
        true
    }

    fn line(self) -> &'static str {
        match self {
            Self::Open => "mode: open. Every intent runs.",
            Self::Scoped => "mode: scoped. Only the intents in the scope run. The vault cannot return to open.",
        }
    }
}

/// What a scope text changes. The bunker applies the removals first, then the additions, then the
/// mode.
pub struct ScopeEdit<'a> {
    pub add: &'a [ScopeRule<'a>],
    pub remove: &'a [ScopeRule<'a>],
    pub mode: ScopeMode,
}

/// The rent that a scope text moves between the vault and the bunker's account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeRent {
    Unchanged,
    /// The vault pays at most this many lamports.
    Charge(u64),
    /// The vault gets back at least this many lamports.
    Refund(u64),
}

impl ScopeRent {
    /// The change between the rent-exempt balances before and after.
    pub fn between(before: u64, after: u64) -> Self {
        match after.cmp(&before) {
            core::cmp::Ordering::Equal => Self::Unchanged,
            core::cmp::Ordering::Greater => Self::Charge(after.abs_diff(before)),
            core::cmp::Ordering::Less => Self::Refund(after.abs_diff(before)),
        }
    }

    fn line(self) -> Option<String> {
        let sol = |lamports: u64| with_decimals(lamports.to_string(), Some(9));

        match self {
            Self::Unchanged => None,
            Self::Charge(lamports) => Some(format!("Rent: up to {} SOL from the vault", sol(lamports))),
            Self::Refund(lamports) => Some(format!("Rent: at least {} SOL back to the vault", sol(lamports))),
        }
    }
}

pub struct ScopeEffect {
    pub entries_after: usize,
    pub rent: ScopeRent,
}

/// A scope change moves the epoch and cancels pending texts.
pub fn bunker_scope_text(
    cluster: &str,
    vault: &Address,
    edit: &ScopeEdit<'_>,
    effect: ScopeEffect,
    nonce: &EpochNonce,
    window: MessageWindow,
) -> String {
    let count = match (effect.entries_after, edit.mode.checks_intents()) {
        (0, true) => "The scope then has no entries, so the vault runs no intent.".to_owned(),
        (1, _) => "The scope then has 1 entry.".to_owned(),
        (count, _) => format!("The scope then has {count} entries."),
    };
    let lines = [format!("change the scope of vault {} and cancel every unexecuted text", base58(vault))]
        .into_iter()
        .chain(edit.remove.iter().map(|rule| format!("remove: {rule}")))
        .chain(edit.add.iter().map(|rule| format!("add: {rule}")))
        .chain([edit.mode.line().to_owned(), count])
        .chain(effect.rent.line())
        .collect::<Vec<_>>();

    format!("{}\n\nNetwork: {}\nNonce: {}\n{}", lines.join("\n"), network_name(cluster), nonce.text(), window.text())
}
