//! Accounts other than token accounts that a key controls through an authority field: the native
//! kinds of `kinds.rs`, and the account kinds that the implementation declares. Rule 3 keeps every
//! authority of a signer input, so these fields of an account whose authority is a signer input
//! must not change. Token accounts have their own guard, which also bounds the amount. A declared
//! field is one key and its tag, and a `setsAuthority` postcondition can name the key that it then
//! holds.

use core::ops::Range;

use alloc::vec::Vec;

use sdp_intents_engine::token::{CLOSE_AUTHORITY_TAG, OWNER};
use sdp_intents_engine::DeclaredKind;
use sdp_intents_spec::{Address, KEY_BYTES};

use crate::guards::GuardedAccount;
use crate::kinds::{authorities, key_at, AccountState};
use crate::GuardError;

/// The byte ranges of `account` that keep their value because an authority there names an owner in
/// `fixed`, each once.
pub(crate) fn kept_ranges(
    state: AccountState,
    account: &GuardedAccount<'_>,
    fixed: &[Address],
) -> Result<Vec<Range<u16>>, GuardError> {
    let held = authorities(state, account.data)?
        .into_iter()
        .filter(|authority| fixed.iter().any(|owner| authority.names(account.data, owner)));

    Ok(held.fold(Vec::new(), |mut kept, authority| {
        if !kept.contains(&authority.kept) {
            kept.push(authority.kept);
        }

        kept
    }))
}

/// The keys that can take the lamports of `account`: a token account's close authority, or its
/// owner when it names none, and each set key of a native kind that can withdraw or close it. A
/// declared kind does not say which of its keys can, so each of its set keys counts.
pub(crate) fn withdrawers(
    state: AccountState,
    account: &GuardedAccount<'_>,
    kinds: &[DeclaredKind<'_>],
) -> Result<Vec<Address>, GuardError> {
    let data = account.data;

    match state {
        AccountState::Token { .. } => {
            let close_set = data.get(CLOSE_AUTHORITY_TAG).is_some_and(|tag| tag != [0; 4]);
            let key = match close_set {
                true => key_at(data, offset(CLOSE_AUTHORITY_TAG.end)?),
                false => key_at(data, offset(OWNER.start)?),
            };

            Ok(key.into_iter().collect())
        }
        AccountState::Declared => declared_keys(account, kinds),
        AccountState::Nonce
        | AccountState::Stake
        | AccountState::Mint
        | AccountState::ProgramData
        | AccountState::Buffer
        | AccountState::LookupTable
        | AccountState::Vote => Ok(authorities(state, data)?
            .into_iter()
            .filter(|authority| authority.withdraws)
            .filter(|authority| {
                let start = usize::from(authority.kept.start);
                authority.set_tag.is_none_or(|tag| data.get(start..).is_some_and(|rest| rest.starts_with(tag)))
            })
            .filter_map(|authority| key_at(data, authority.key))
            .filter(|key| key.0 != [0; 32])
            .collect()),
        AccountState::Absent | AccountState::Wallet | AccountState::Loader | AccountState::Unknown => Ok(Vec::new()),
    }
}

/// The keys that can take the lamports of `account`, as the lamport guards count them. The planner
/// sums a key's SOL with it, as `assert_intent` does.
pub fn sol_controllers(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Vec<Address>, GuardError> {
    let declared = kinds.iter().any(|kind| kind.matches(&account.owner, account.data));

    withdrawers(AccountState::of(account, declared), account, kinds)
}

/// Each set key of each declared kind that `account` matches.
fn declared_keys(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Vec<Address>, GuardError> {
    let matching = kinds.iter().filter(|kind| kind.matches(&account.owner, account.data));

    matching.flat_map(DeclaredKind::authorities).try_fold(Vec::new(), |mut keys, authority| {
        let authority = authority?;
        let tag_start = usize::from(authority.bytes().start);
        let set = account.data.get(tag_start..).is_some_and(|rest| rest.starts_with(authority.tag));

        if let Some(key) = key_at(account.data, authority.offset).filter(|_| set) {
            keys.push(key);
        }

        Ok(keys)
    })
}

fn offset(at: usize) -> Result<u16, GuardError> {
    u16::try_from(at).map_err(|_| GuardError::Overflow)
}

/// A declared authority key of `address` that names an owner whose authorities rule 3 keeps. Its
/// tag and key keep their bytes. With `to`, the key names `to` after the span, and only the tag
/// keeps its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclaredGuard {
    pub(crate) address: Address,
    pub(crate) tag: Range<u16>,
    pub(crate) to: Option<Address>,
}

impl DeclaredGuard {
    pub(crate) fn key(&self) -> u16 {
        self.tag.end
    }

    /// Whether the guard holds from the account's data `before` the span to its data `after` it.
    pub(crate) fn holds(&self, before: &[u8], after: &[u8]) -> bool {
        let kept = self.kept().is_none_or(|kept| {
            let range = usize::from(kept.start)..usize::from(kept.end);
            before.get(range.clone()).is_some() && before.get(range.clone()) == after.get(range)
        });
        let key = usize::from(self.key());
        let passed = self.to.is_none_or(|to| after.get(key..key.saturating_add(32)) == Some(&to.0[..]));

        kept && passed
    }

    /// The bytes that the snapshot copies, or none for a changed key with no tag.
    pub(crate) fn kept(&self) -> Option<Range<u16>> {
        match self.to {
            None => Some(self.tag.start..self.key().saturating_add(KEY_BYTES)),
            Some(_) if self.tag.is_empty() => None,
            Some(_) => Some(self.tag.clone()),
        }
    }
}

/// The owners whose authorities rule 3 keeps, and the accounts whose authorities a `setsAuthority`
/// passes on, with the key that each then holds.
pub struct KeptAuthorities<'k> {
    pub owners: &'k [Address],
    pub passed: &'k [(Address, Address)],
}

/// Whether each declared authority of `before` that names an owner of `kept` holds in `after`, the
/// same account after the span. The planner checks a simulation with it, as `assert_intent` checks
/// the chain.
pub fn declared_authorities_hold(
    kinds: &[DeclaredKind<'_>],
    kept: &KeptAuthorities<'_>,
    before: &GuardedAccount<'_>,
    after: &GuardedAccount<'_>,
) -> Result<bool, GuardError> {
    let guards = declared_guards(before, kinds, kept)?;

    Ok(guards.iter().all(|guard| guard.holds(before.data, after.data)))
}

/// Each declared authority key of `account` that names an owner in `kept`, under every kind of
/// `kinds` that the account matches.
pub(crate) fn declared_guards(
    account: &GuardedAccount<'_>,
    kinds: &[DeclaredKind<'_>],
    kept: &KeptAuthorities<'_>,
) -> Result<Vec<DeclaredGuard>, GuardError> {
    let to = kept.passed.iter().find(|(passed, _)| *passed == account.address).map(|(_, to)| *to);
    let matching = kinds.iter().filter(|kind| kind.matches(&account.owner, account.data));

    matching.flat_map(DeclaredKind::authorities).try_fold(Vec::new(), |mut guards, authority| {
        let authority = authority?;
        let range = authority.bytes();
        let tag = range.start..authority.offset;
        let at = |range: Range<u16>| account.data.get(usize::from(range.start)..usize::from(range.end));
        let set = at(tag.clone()) == Some(authority.tag);
        let key = at(authority.offset..range.end);
        let held = set && kept.owners.iter().any(|owner| key == Some(&owner.0[..]));

        if held {
            guards.push(DeclaredGuard { address: account.address, tag, to });
        }

        Ok(guards)
    })
}
