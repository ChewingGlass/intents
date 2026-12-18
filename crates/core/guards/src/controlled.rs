//! Accounts other than token accounts that a key controls through an authority field: the native
//! kinds of `kinds.rs`, and the account kinds that the implementation declares. Rule 3 keeps every
//! authority of a signer input, so these fields of an account whose authority is a signer input
//! must not change. Token accounts have their own guard, which also bounds the amount. A declared
//! field is one key and its tag.

use core::ops::Range;

use alloc::vec::Vec;

use intents_engine::token::{CLOSE_AUTHORITY_TAG, DELEGATE_TAG, OWNER};
use intents_engine::DeclaredKind;
use intents_spec::Address;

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
/// sums a key's SOL with it, as `end_intent` does.
pub fn sol_controllers(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Vec<Address>, GuardError> {
    let declared = kinds.iter().any(|kind| kind.matches(&account.owner, account.data));

    withdrawers(AccountState::of(account, declared), account, kinds)
}

/// Whether a key in `owners` controls `account` through an authority, as rule 3 keeps it: a token
/// account's owner, delegate or close authority, an authority of a native kind, or a set key of a
/// declared kind.
pub fn controlled_by(
    account: &GuardedAccount<'_>,
    kinds: &[DeclaredKind<'_>],
    owners: &[Address],
) -> Result<bool, GuardError> {
    let declared = kinds.iter().any(|kind| kind.matches(&account.owner, account.data));
    let state = AccountState::of(account, declared);
    let token_keys = match matches!(state, AccountState::Token { .. }) {
        true => token_authorities(account.data),
        false => Vec::new(),
    };

    Ok(token_keys.iter().any(|key| owners.contains(key))
        || !kept_ranges(state, account, owners)?.is_empty()
        || !declared_ranges(account, kinds, owners)?.is_empty())
}

/// A token account's owner, and its delegate and close authority when their tags are set.
fn token_authorities(data: &[u8]) -> Vec<Address> {
    let set = |tag: Range<usize>| data.get(tag).is_some_and(|tag| tag != [0; 4]);
    let keys = [
        Some(OWNER.start),
        set(DELEGATE_TAG).then_some(DELEGATE_TAG.end),
        set(CLOSE_AUTHORITY_TAG).then_some(CLOSE_AUTHORITY_TAG.end),
    ];

    keys.into_iter().flatten().filter_map(|at| u16::try_from(at).ok().and_then(|at| key_at(data, at))).collect()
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

/// Whether each declared authority of `before` that names an owner in `owners` holds in `after`,
/// the same account after the span. The planner checks a simulation with it, as `end_intent`
/// checks the chain.
#[cfg(not(target_os = "solana"))]
pub fn declared_authorities_hold(
    kinds: &[DeclaredKind<'_>],
    owners: &[Address],
    before: &GuardedAccount<'_>,
    after: &GuardedAccount<'_>,
) -> Result<bool, GuardError> {
    let kept = declared_ranges(before, kinds, owners)?;
    let unchanged = |range: &Range<u16>| {
        let range = usize::from(range.start)..usize::from(range.end);

        before.data.get(range.clone()).is_some_and(|bytes| after.data.get(range) == Some(bytes))
    };

    Ok(kept.iter().all(unchanged))
}

/// The tag and key bytes of each declared authority of `account` that names an owner in `owners`,
/// under every kind of `kinds` that the account matches. These bytes keep their value.
pub(crate) fn declared_ranges(
    account: &GuardedAccount<'_>,
    kinds: &[DeclaredKind<'_>],
    owners: &[Address],
) -> Result<Vec<Range<u16>>, GuardError> {
    let matching = kinds.iter().filter(|kind| kind.matches(&account.owner, account.data));

    matching.flat_map(DeclaredKind::authorities).try_fold(Vec::new(), |mut guards, authority| {
        let authority = authority?;
        let kept = authority.bytes();
        let at = |range: Range<u16>| account.data.get(usize::from(range.start)..usize::from(range.end));
        let set = at(kept.start..authority.offset) == Some(authority.tag);
        let key = at(authority.offset..kept.end);
        let held = set && owners.iter().any(|owner| key == Some(&owner.0[..]));

        if held {
            guards.push(kept);
        }

        Ok(guards)
    })
}

#[cfg(test)]
mod tests {
    use intents_engine::token::{CLOSE_AUTHORITY_TAG, DELEGATE_TAG, OWNER, TOKEN_PROGRAM};

    use super::*;

    const KEY: Address = Address([1; 32]);
    const OTHER: Address = Address([9; 32]);

    fn token(data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: Address([5; 32]), owner: TOKEN_PROGRAM, lamports: 1, data }
    }

    /// A token account is the key's through its owner, its delegate or its close authority. A tag
    /// that is not set leaves its key out.
    #[test]
    fn a_token_authority_controls_its_account_once_set() {
        let mut data = [0; 165];
        data[OWNER].copy_from_slice(&OTHER.0);
        data[DELEGATE_TAG.end..DELEGATE_TAG.end + 32].copy_from_slice(&KEY.0);
        data[CLOSE_AUTHORITY_TAG.end..CLOSE_AUTHORITY_TAG.end + 32].copy_from_slice(&KEY.0);
        assert!(!controlled_by(&token(&data), &[], &[KEY]).unwrap());

        data[DELEGATE_TAG].copy_from_slice(&1u32.to_le_bytes());
        assert!(controlled_by(&token(&data), &[], &[KEY]).unwrap());

        data[DELEGATE_TAG].copy_from_slice(&[0; 4]);
        data[CLOSE_AUTHORITY_TAG].copy_from_slice(&1u32.to_le_bytes());
        assert!(controlled_by(&token(&data), &[], &[KEY]).unwrap());

        data[OWNER].copy_from_slice(&KEY.0);
        assert!(controlled_by(&token(&data), &[], &[KEY]).unwrap());
        assert!(!controlled_by(&token(&data), &[], &[Address([2; 32])]).unwrap());
    }
}
