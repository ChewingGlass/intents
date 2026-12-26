//! Accounts other than token accounts that a key controls through an authority field: the native
//! kinds of `kinds.rs`, and the account kinds that the implementation declares. Rule 3 keeps every
//! authority of a signer input, so these fields of an account whose authority is a signer input
//! must not change. Token accounts have their own guard, which also bounds the amount. A declared
//! field is one key and its tag.

use core::ops::Range;

use alloc::vec::Vec;

use intents_engine::token::TokenAccount;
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
        .filter(|authority| authority.set_key(account.data).is_some_and(|key| fixed.contains(&key)));

    Ok(held.fold(Vec::new(), |mut kept, authority| {
        if !kept.contains(&authority.kept) {
            kept.push(authority.kept);
        }

        kept
    }))
}

/// Every key that can move the lamports of one account. [`Movers::sole`] is the only way into a
/// key's SOL sum.
pub(crate) struct Movers(Vec<Address>);

impl Movers {
    /// The key that can move the lamports, when no other key can.
    pub(crate) fn sole(&self) -> Option<Address> {
        let (first, others) = self.0.split_first()?;

        others.iter().all(|other| other == first).then_some(*first)
    }
}

/// The keys that can move the lamports of `account`. A token account's owner can, by a transfer of
/// wrapped SOL, by `WithdrawExcessLamports` or by a close. Its close authority can close it, and the
/// delegate of a wrapped SOL account can transfer it. Each set key of a native kind that can withdraw,
/// close or lock it counts. A declared kind does not say which of its keys can, so each set key counts.
pub(crate) fn movers(
    state: AccountState,
    account: &GuardedAccount<'_>,
    kinds: &[DeclaredKind<'_>],
) -> Result<Movers, GuardError> {
    let data = account.data;

    let keys = match state {
        AccountState::Token { .. } => {
            let token = account.token().ok_or(GuardError::Violated)?;

            token_keys(token, token.is_native())?
        }
        AccountState::Declared => declared_keys(account, kinds)?.into_iter().map(|declared| declared.key).collect(),
        AccountState::Nonce
        | AccountState::Stake
        | AccountState::Mint
        | AccountState::ProgramData
        | AccountState::Buffer
        | AccountState::LookupTable
        | AccountState::Vote => authorities(state, data)?
            .into_iter()
            .filter(|authority| authority.withdraws)
            .filter_map(|authority| authority.set_key(data))
            .filter(|key| key.0 != [0; 32])
            .collect(),
        AccountState::Absent | AccountState::Wallet | AccountState::Loader | AccountState::Unknown => Vec::new(),
    };

    Ok(Movers(keys))
}

/// The key whose SOL holds the lamports of `account`, when no other key can move them. The planner
/// and the scope guard sum a key's SOL with it, as `execute` does.
pub fn sol_controller(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Option<Address>, GuardError> {
    let declared = kinds.iter().any(|kind| kind.matches(&account.owner, account.data));

    Ok(movers(AccountState::of(account, account.token(), declared), account, kinds)?.sole())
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
    let token = account.token();
    let state = AccountState::of(account, token, declared);
    let token_keys = match token.filter(|_| matches!(state, AccountState::Token { .. })) {
        Some(token) => token_keys(token, true)?,
        None => Vec::new(),
    };

    Ok(token_keys.iter().any(|key| owners.contains(key))
        || !kept_ranges(state, account, owners)?.is_empty()
        || !declared_ranges(account, kinds, owners)?.is_empty())
}

/// A token account's owner, its close authority when it has one, and its delegate when it has one
/// and `with_delegate` holds.
fn token_keys(token: TokenAccount<'_>, with_delegate: bool) -> Result<Vec<Address>, GuardError> {
    let owner = token.identity().ok_or(GuardError::Violated)?.authority;
    let delegate = token.delegate().ok_or(GuardError::Violated)?.filter(|_| with_delegate);
    let close_authority = token.close_authority().ok_or(GuardError::Violated)?;

    Ok([Some(owner), delegate, close_authority].into_iter().flatten().collect())
}

/// A set key of a declared kind. `kept` is its tag and its bytes.
struct DeclaredKey {
    key: Address,
    kept: Range<u16>,
}

/// Each set key of each declared kind that `account` matches.
fn declared_keys(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Vec<DeclaredKey>, GuardError> {
    let matching = kinds.iter().filter(|kind| kind.matches(&account.owner, account.data));

    matching.flat_map(DeclaredKind::authorities).try_fold(Vec::new(), |mut keys, authority| {
        let authority = authority?;
        let kept = authority.bytes();
        let set = account.data.get(usize::from(kept.start)..).is_some_and(|rest| rest.starts_with(authority.tag));

        if let Some(key) = key_at(account.data, authority.offset).filter(|_| set) {
            keys.push(DeclaredKey { key, kept });
        }

        Ok(keys)
    })
}

/// Whether each declared authority of `before` that names an owner in `owners` holds in `after`,
/// the same account after the span. The planner checks a simulation with it, as `execute`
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
    let held = declared_keys(account, kinds)?.into_iter().filter(|declared| owners.contains(&declared.key));

    Ok(held.map(|declared| declared.kept).collect())
}

#[cfg(test)]
mod tests {
    use intents_engine::token::{CLOSE_AUTHORITY_TAG, DELEGATE_TAG, OWNER, TOKEN_PROGRAM};

    use super::*;

    const KEY: Address = Address([1; 32]);
    const OTHER: Address = Address([9; 32]);

    fn token(data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: &Address([5; 32]), owner: &TOKEN_PROGRAM, lamports: 1, data }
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

    /// The delegate of a wrapped SOL account can transfer its lamports. Another delegate moves
    /// only tokens.
    #[test]
    fn only_the_delegate_of_a_native_account_moves_its_lamports() {
        let mut data = [0; 165];
        data[OWNER].copy_from_slice(&KEY.0);
        data[DELEGATE_TAG].copy_from_slice(&1u32.to_le_bytes());
        data[DELEGATE_TAG.end..DELEGATE_TAG.end + 32].copy_from_slice(&OTHER.0);
        assert_eq!(sol_controller(&token(&data), &[]), Ok(Some(KEY)));

        data[109..113].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(sol_controller(&token(&data), &[]), Ok(None));
    }
}
