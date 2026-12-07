//! A segment's guards with the state that they compare against. `verify_intent` builds the
//! snapshot before the span, so each check already holds the value from before the span, and
//! `assert_intent` evaluates it against the accounts after the span with no recipe.
//!
//! allow-verbose: the registry writes these bytes and reads them back, so the layout is a wire format.
//! The bytes are [`VERSION`], the count of accounts, and each account's address. Then come the count
//! of kept keys and each key, and the count of delegation rules. A rule contains its owner, mint,
//! and delegate state. A delegate state contains a tag, a key, and a `u64` allowance. Then come the
//! checks, each a [`Kind`] byte, the index of its account, and the payload that the kind gives.
//! Integers are little endian. A check that copies bytes copies only the field that a guard reads:
//! an owner, a delegate, a close authority, or an authority field at any offset.

use alloc::vec::Vec;
use core::ops::Range;

use sdp_intents_engine::token::{Delegation, DelegationState, TokenIdentity, TokenProgram, CLOSE_AUTHORITY};
use sdp_intents_spec::Address;

use crate::coverage::{declared_holds, labels_identity, native_supported, CoverageGuard};
use crate::delegation::DelegationRule;
use crate::fresh::{fresh_holds, u64_at, SUPPLY};
use crate::guards::{GuardedAccount, Guards, LamportGuard, TokenAuthorities, TokenGuard};
use crate::kinds::SYSTEM_PROGRAM;
use crate::lamports::sol_held;
use crate::GuardError;

pub const VERSION: u8 = 3;

/// What one check compares, as its first byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// An `i128` floor of the lamports.
    LamportsAtLeast,
    NoLamports,
    /// A `u64` data length, and the System program as the owner.
    SystemFrame,
    /// The token identity and an `i128` floor. A closed account holds zero.
    TokenHolding,
    /// A `u16` offset, a `u16` length, and the bytes there. A closed account passes, because the
    /// lamport guards count where its lamports went.
    TokenBytes,
    /// A `u16` offset, and a `u64` ceiling of the integer there. A closed account passes.
    TokenAtMost,
    /// A `u64` floor and the identity of a new token account.
    NewTokenAccount,
    /// A `u16` offset, a `u16` length, and the bytes there.
    Bytes,
    /// An `i128` floor of the SOL that this account and others hold together, a `u8` count of the
    /// others, and each one's index.
    LamportSumAtLeast,
    /// An account that held nothing: a `u8` flag, the key that keeps owning it when the flag is 1,
    /// and the `u64` most that it may mint if it ends a mint.
    FreshAccount,
    DelegateWithin,
    CoveredNative,
    CoveredDeclared,
    CoveredLabels,
}

impl Kind {
    fn parse(byte: u8) -> Option<Self> {
        [
            Self::LamportsAtLeast,
            Self::NoLamports,
            Self::SystemFrame,
            Self::TokenHolding,
            Self::TokenBytes,
            Self::TokenAtMost,
            Self::NewTokenAccount,
            Self::Bytes,
            Self::LamportSumAtLeast,
            Self::FreshAccount,
            Self::DelegateWithin,
            Self::CoveredNative,
            Self::CoveredDeclared,
            Self::CoveredLabels,
        ]
        .into_iter()
        .find(|kind| u8::from(*kind) == byte)
    }
}

impl From<Kind> for u8 {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::LamportsAtLeast => 1,
            Kind::NoLamports => 2,
            Kind::SystemFrame => 3,
            Kind::TokenHolding => 4,
            Kind::TokenBytes => 6,
            Kind::TokenAtMost => 7,
            Kind::NewTokenAccount => 8,
            Kind::Bytes => 9,
            Kind::LamportSumAtLeast => 10,
            Kind::FreshAccount => 11,
            Kind::DelegateWithin => 12,
            Kind::CoveredNative => 13,
            Kind::CoveredDeclared => 14,
            Kind::CoveredLabels => 15,
        }
    }
}

/// One check, read in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check<'a> {
    LamportsAtLeast { floor: i128 },
    NoLamports,
    SystemFrame { data_len: u64 },
    TokenHolding { identity: TokenIdentity, floor: i128 },
    TokenBytes { offset: u16, bytes: &'a [u8] },
    TokenAtMost { offset: u16, max: u64 },
    NewTokenAccount { min: u64, identity: TokenIdentity },
    Bytes { offset: u16, bytes: &'a [u8] },
    LamportSumAtLeast { floor: i128, others: &'a [u8] },
    FreshAccount { kept_owner: Option<Address>, supply: u64 },
    DelegateWithin { before: DelegationState },
    CoveredNative,
    CoveredDeclared { owner: Address, data_len: u16, discriminator: &'a [u8] },
    CoveredLabels { lamports: u64, identity: &'a [u8] },
}

impl Check<'_> {
    /// Whether the check holds for `account` after the span. `view` gives the snapshot's addresses
    /// and kept keys, and `after` every account, for a check that reads several.
    fn holds(&self, account: &GuardedAccount<'_>, view: &SnapshotView<'_>, after: &[GuardedAccount<'_>]) -> bool {
        let data = account.data;
        let closed = account.closed();

        match *self {
            Self::LamportsAtLeast { floor } => i128::from(account.lamports) >= floor,
            Self::NoLamports => account.lamports == 0,
            Self::SystemFrame { data_len } => {
                account.owner == SYSTEM_PROGRAM && u64::try_from(data.len()).is_ok_and(|len| len == data_len)
            }
            Self::TokenHolding { floor, .. } if closed => floor <= 0,
            Self::TokenHolding { identity, floor } => account.token().is_some_and(|token| {
                token.identity() == Some(identity) && token.balance().is_some_and(|amount| i128::from(amount) >= floor)
            }),
            Self::TokenBytes { .. } | Self::TokenAtMost { .. } if closed => true,
            Self::TokenBytes { offset, bytes } | Self::Bytes { offset, bytes } => {
                bytes_at(data, offset, bytes.len()) == Some(bytes)
            }
            Self::TokenAtMost { offset, max } => u64_at(data, usize::from(offset)).is_some_and(|value| value <= max),
            Self::NewTokenAccount { min, identity } => account.token().is_some_and(|token| {
                token.identity() == Some(identity)
                    && token.balance().is_some_and(|amount| amount >= min)
                    && token.close_authority() == Some(None)
                    && token.delegation().is_some_and(|state| {
                        view.delegation_for(identity)
                            .is_ok_and(|requirement| state.meets(requirement.unwrap_or(DelegationState::None)))
                    })
            }),
            Self::LamportSumAtLeast { floor, others } => {
                let other = |index: &u8| view.account(*index, after).map(|other| i128::from(sol_held(other)));
                let sum =
                    others.iter().try_fold(i128::from(sol_held(account)), |sum, index| sum.checked_add(other(index)?));

                sum.is_some_and(|sum| sum >= floor)
            }
            Self::FreshAccount { kept_owner, supply } => fresh_holds(account, kept_owner.as_ref(), supply, view),
            Self::DelegateWithin { .. } if closed => true,
            Self::DelegateWithin { before } => account
                .token()
                .and_then(|token| token.delegation())
                .is_some_and(|after| before.permits_reduction_to(after)),
            Self::CoveredNative => native_supported(account),
            Self::CoveredDeclared { owner, data_len, discriminator } => {
                declared_holds(account, owner, data_len, discriminator)
            }
            Self::CoveredLabels { lamports, identity } => {
                account.lamports >= lamports && labels_identity(account) == Some(identity)
            }
        }
    }
}

fn bytes_at(data: &[u8], offset: u16, len: usize) -> Option<&[u8]> {
    data.get(usize::from(offset)..)?.get(..len)
}

/// The encoded snapshot of a segment's guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    addresses: Vec<Address>,
    owners: Vec<Address>,
    delegations: Vec<DelegationRule>,
    checks: Vec<u8>,
}

impl Snapshot {
    /// The checks of `guards`, with the values of `before`, the guarded accounts before the span.
    pub(crate) fn of(guards: &Guards, before: &[GuardedAccount<'_>]) -> Result<Self, GuardError> {
        let mut snapshot =
            Self { owners: guards.owners.clone(), delegations: guards.delegations.clone(), ..Self::default() };
        let find = |address: &Address| before.iter().find(|account| account.address == *address);

        if !guards.delegations.is_empty() {
            before.iter().try_for_each(|account| snapshot.index(&account.address).map(|_| ()))?;
        }

        for guard in &guards.lamports {
            snapshot.lamports(guard, before)?;
        }

        for guard in &guards.tokens {
            snapshot.token(guard, find(&guard.address).ok_or(GuardError::Violated)?)?;
        }

        for guard in &guards.closed {
            snapshot.push(&guard.address, Kind::NoLamports, &[])?;
        }

        for guard in &guards.new_accounts {
            let mut payload = Vec::with_capacity(8 + IDENTITY_LEN);
            payload.extend_from_slice(&guard.min.to_le_bytes());
            write_identity(&mut payload, guard.identity);
            snapshot.push(&guard.address, Kind::NewTokenAccount, &payload)?;
        }

        for guard in &guards.authorities {
            let account = find(&guard.address).ok_or(GuardError::Violated)?;

            for kept in &guard.kept {
                snapshot.kept(Kind::TokenBytes, account, kept.clone())?;
            }
        }

        for guard in &guards.declared {
            let account = find(&guard.address).ok_or(GuardError::Violated)?;

            if let Some(kept) = guard.kept() {
                snapshot.kept(Kind::Bytes, account, kept)?;
            }

            if let Some(to) = guard.to {
                snapshot.bytes(&guard.address, Kind::Bytes, guard.key(), &to.0)?;
            }
        }

        for guard in &guards.frames {
            snapshot.push(&guard.address, Kind::SystemFrame, &guard.data_len.to_le_bytes())?;
        }

        for guard in &guards.supplies {
            let ceiling = [&offset(SUPPLY.start)?.to_le_bytes()[..], &guard.max.to_le_bytes()].concat();
            snapshot.push(&guard.address, Kind::TokenAtMost, &ceiling)?;
        }

        for guard in &guards.fresh {
            let owner = guard.kept_owner.map_or(alloc::vec![0], |owner| [&[1][..], &owner.0].concat());
            let payload = [&owner[..], &guard.supply.to_le_bytes()].concat();
            snapshot.push(&guard.address, Kind::FreshAccount, &payload)?;
        }

        guards.coverage.iter().try_for_each(|guard| snapshot.coverage(guard, before))?;

        Ok(snapshot)
    }

    fn coverage(&mut self, guard: &CoverageGuard, before: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        match guard {
            CoverageGuard::Native { address } => self.push(address, Kind::CoveredNative, &[]),
            CoverageGuard::Labels { address } => {
                let account = before.iter().find(|account| account.address == *address).ok_or(GuardError::Violated)?;
                let identity = labels_identity(account).ok_or(GuardError::Violated)?;
                let len = u16::try_from(identity.len()).map_err(|_| GuardError::Overflow)?;
                let payload = [&account.lamports.to_le_bytes()[..], &len.to_le_bytes(), identity].concat();

                self.push(address, Kind::CoveredLabels, &payload)
            }
            CoverageGuard::Declared { address, owner, data_len, discriminator } => {
                let discriminator_len = u16::try_from(discriminator.len()).map_err(|_| GuardError::Overflow)?;
                let payload =
                    [&owner.0[..], &data_len.to_le_bytes(), &discriminator_len.to_le_bytes(), discriminator].concat();

                self.push(address, Kind::CoveredDeclared, &payload)
            }
            CoverageGuard::Unguarded(_) => Ok(()),
        }
    }

    /// One account's lamport floor, or the floor of the SOL that several hold together.
    fn lamports(&mut self, guard: &LamportGuard, before: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let find = |address: &Address| before.iter().find(|account| account.address == *address);
        let (first, others) = guard.members.split_first().ok_or(GuardError::Violated)?;

        if others.is_empty() {
            let account = find(first).ok_or(GuardError::Violated)?;
            let floor = i128::from(account.lamports).checked_add(guard.min_change).ok_or(GuardError::Overflow)?;

            return self.push(first, Kind::LamportsAtLeast, &floor.to_le_bytes());
        }

        let held = guard.members.iter().try_fold(0i128, |sum, member| {
            let account = find(member).ok_or(GuardError::Violated)?;
            sum.checked_add(i128::from(sol_held(account))).ok_or(GuardError::Overflow)
        })?;
        let floor = held.checked_add(guard.min_change).ok_or(GuardError::Overflow)?;
        let indices = others.iter().map(|other| self.index(other)).collect::<Result<Vec<u8>, _>>()?;
        let count = u8::try_from(indices.len()).map_err(|_| GuardError::Overflow)?;

        self.push(first, Kind::LamportSumAtLeast, &[&floor.to_le_bytes()[..], &[count], &indices].concat())
    }

    fn token(&mut self, guard: &TokenGuard, before: &GuardedAccount<'_>) -> Result<(), GuardError> {
        let token = before.token().ok_or(GuardError::Violated)?;
        let floor = match guard.min_change {
            Some(change) => {
                let amount = token.balance().ok_or(GuardError::Violated)?;

                i128::from(amount).checked_add(change).ok_or(GuardError::Overflow)?
            }
            None => 0,
        };
        let mut payload = Vec::with_capacity(IDENTITY_LEN + 16);
        write_identity(&mut payload, guard.identity);
        payload.extend_from_slice(&floor.to_le_bytes());
        self.push(&guard.address, Kind::TokenHolding, &payload)?;

        match guard.authorities {
            TokenAuthorities::Unrestricted => return Ok(()),
            TokenAuthorities::Preserved => {
                let state = token.delegation().ok_or(GuardError::Violated)?;
                let mut payload = Vec::with_capacity(DELEGATE_STATE_LEN);
                write_delegation_state(&mut payload, state);
                self.push(&guard.address, Kind::DelegateWithin, &payload)?;
            }
            TokenAuthorities::DelegationSpecified => {}
        }

        self.kept(Kind::TokenBytes, before, offset(CLOSE_AUTHORITY.start)?..offset(CLOSE_AUTHORITY.end)?)
    }

    /// A check that the bytes of `range` keep their value in `before`.
    fn kept(&mut self, kind: Kind, before: &GuardedAccount<'_>, range: Range<u16>) -> Result<(), GuardError> {
        let bytes = before.data.get(usize::from(range.start)..usize::from(range.end)).ok_or(GuardError::Violated)?;

        self.bytes(&before.address, kind, range.start, bytes)
    }

    fn bytes(&mut self, address: &Address, kind: Kind, at: u16, bytes: &[u8]) -> Result<(), GuardError> {
        let len = u16::try_from(bytes.len()).map_err(|_| GuardError::Overflow)?;
        let payload = [&at.to_le_bytes()[..], &len.to_le_bytes(), bytes].concat();

        self.push(address, kind, &payload)
    }

    fn push(&mut self, address: &Address, kind: Kind, payload: &[u8]) -> Result<(), GuardError> {
        let index = self.index(address)?;
        self.checks.extend_from_slice(&[u8::from(kind), index]);
        self.checks.extend_from_slice(payload);

        Ok(())
    }

    /// The index of `address` among the addresses, which adds it when it is new.
    fn index(&mut self, address: &Address) -> Result<u8, GuardError> {
        let index = match self.addresses.iter().position(|known| known == address) {
            Some(index) => index,
            None => {
                self.addresses.push(*address);
                self.addresses.len().saturating_sub(1)
            }
        };

        u8::try_from(index).map_err(|_| GuardError::Overflow)
    }

    /// The bytes, each part copied whole: a program pays for each byte that an iterator chain
    /// yields.
    pub fn encode(&self) -> Result<Vec<u8>, GuardError> {
        let count = |len: usize| u8::try_from(len).map_err(|_| GuardError::Overflow);
        let mut bytes = Vec::with_capacity(self.encoded_len());
        bytes.extend_from_slice(&[VERSION, count(self.addresses.len())?]);
        self.addresses.iter().for_each(|address| bytes.extend_from_slice(&address.0));
        bytes.push(count(self.owners.len())?);
        self.owners.iter().for_each(|owner| bytes.extend_from_slice(&owner.0));
        bytes.push(count(self.delegations.len())?);

        for delegation in &self.delegations {
            bytes.extend_from_slice(&delegation.owner.0);
            bytes.extend_from_slice(&delegation.mint.0);
            write_delegation_state(&mut bytes, delegation.requirement);
        }

        bytes.extend_from_slice(&self.checks);

        Ok(bytes)
    }

    fn encoded_len(&self) -> usize {
        let keys = self.addresses.len().saturating_add(self.owners.len()).saturating_mul(KEY_LEN);
        let delegations = self.delegations.len().saturating_mul(DELEGATION_LEN);

        keys.saturating_add(delegations).saturating_add(self.checks.len()).saturating_add(4)
    }
}

fn offset(at: usize) -> Result<u16, GuardError> {
    u16::try_from(at).map_err(|_| GuardError::Overflow)
}

/// A snapshot's bytes, read in place.
#[derive(Clone, Copy, Debug)]
pub struct SnapshotView<'a> {
    addresses: &'a [[u8; KEY_LEN]],
    owners: &'a [[u8; KEY_LEN]],
    delegations: &'a [[u8; DELEGATION_LEN]],
    checks: &'a [u8],
}

const KEY_LEN: usize = 32;
const IDENTITY_LEN: usize = 1 + 2 * KEY_LEN;
const DELEGATE_STATE_LEN: usize = 1 + KEY_LEN + 8;
const DELEGATION_LEN: usize = 2 * KEY_LEN + DELEGATE_STATE_LEN;

fn write_identity(bytes: &mut Vec<u8>, identity: TokenIdentity) {
    bytes.push(match identity.program {
        TokenProgram::Spl => 0,
        TokenProgram::Token2022 => 1,
    });
    bytes.extend_from_slice(&identity.mint.0);
    bytes.extend_from_slice(&identity.authority.0);
}

fn write_delegation_state(bytes: &mut Vec<u8>, state: DelegationState) {
    match state {
        DelegationState::None => bytes.extend_from_slice(&[0; DELEGATE_STATE_LEN]),
        DelegationState::Some(delegation) => {
            bytes.push(1);
            bytes.extend_from_slice(&delegation.delegate.0);
            bytes.extend_from_slice(&delegation.allowance.to_le_bytes());
        }
    }
}

impl<'a> SnapshotView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, GuardError> {
        let Some(([VERSION], rest)) = bytes.split_first_chunk::<1>() else {
            return Err(GuardError::BadSnapshot);
        };
        let (addresses, rest) = counted::<KEY_LEN>(rest)?;
        let (owners, rest) = counted::<KEY_LEN>(rest)?;
        let (delegations, checks) = counted::<DELEGATION_LEN>(rest)?;

        Ok(Self { addresses, owners, delegations, checks })
    }

    /// The account at `index` among the addresses, from `after`.
    fn account<'v, 'b>(&self, index: u8, after: &'v [GuardedAccount<'b>]) -> Option<&'v GuardedAccount<'b>> {
        let address = self.addresses.get(usize::from(index))?;

        after.iter().find(|account| account.address.0 == *address)
    }

    pub(crate) fn owners(&self) -> impl Iterator<Item = Address> + '_ {
        self.owners.iter().map(|owner| Address(*owner))
    }

    pub(crate) fn keeps_owner(&self, owner: &Address) -> bool {
        self.owners.contains(&owner.0)
    }

    fn delegations(&self) -> impl Iterator<Item = Result<DelegationRule, GuardError>> + '_ {
        self.delegations.iter().map(|bytes| {
            let mut reader = Reader(bytes);
            let owner = Address(*reader.array()?);
            let mint = Address(*reader.array()?);
            let requirement = reader.delegation_state()?;

            Ok(DelegationRule { owner, mint, requirement })
        })
    }

    pub(crate) fn delegation_for(&self, identity: TokenIdentity) -> Result<Option<DelegationState>, GuardError> {
        for rule in self.delegations() {
            let rule = rule?;

            if rule.matches(identity) {
                return Ok(Some(rule.requirement));
            }
        }

        Ok(None)
    }

    fn delegation_holds(&self, rule: DelegationRule, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let mut matched = false;

        for address in self.addresses() {
            let account = after.iter().find(|account| account.address == address).ok_or(GuardError::Violated)?;
            let Some(token) =
                account.token().filter(|token| token.identity().is_some_and(|identity| rule.matches(identity)))
            else {
                continue;
            };

            if !token.delegation().is_some_and(|state| state.meets(rule.requirement)) {
                return Err(GuardError::Violated);
            }

            matched = true;
        }

        if matched {
            Ok(())
        } else {
            Err(GuardError::Violated)
        }
    }

    /// The addresses that the checks read, which `assert_intent` must be passed.
    pub fn addresses(&self) -> impl Iterator<Item = Address> + 'a {
        self.addresses.iter().map(|address| Address(*address))
    }

    /// Fails unless every check holds for `after`, the guarded accounts after the span. A check of
    /// an account that `after` lacks fails.
    pub fn holds(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let mut rest = self.checks;

        while let Some(next) = self.next(rest)? {
            rest = next.rest;
            let account = after.iter().find(|candidate| candidate.address.0 == *next.account);

            if !account.is_some_and(|account| next.check.holds(account, self, after)) {
                return Err(GuardError::Violated);
            }
        }

        self.delegations().try_for_each(|rule| self.delegation_holds(rule?, after))
    }

    /// The next check's account and the check, and the bytes after it, or `None` at the end.
    fn next(&self, bytes: &'a [u8]) -> Result<Option<Next<'a>>, GuardError> {
        let Some(([kind, account], rest)) = bytes.split_first_chunk::<2>() else {
            return match bytes.is_empty() {
                true => Ok(None),
                false => Err(GuardError::BadSnapshot),
            };
        };
        let account = self.addresses.get(usize::from(*account)).ok_or(GuardError::BadSnapshot)?;
        let mut reader = Reader(rest);

        let check = match Kind::parse(*kind).ok_or(GuardError::BadSnapshot)? {
            Kind::LamportsAtLeast => Check::LamportsAtLeast { floor: reader.i128()? },
            Kind::NoLamports => Check::NoLamports,
            Kind::SystemFrame => Check::SystemFrame { data_len: reader.u64()? },
            Kind::TokenHolding => Check::TokenHolding { identity: reader.identity()?, floor: reader.i128()? },
            Kind::TokenBytes => Check::TokenBytes { offset: reader.u16()?, bytes: reader.field()? },
            Kind::TokenAtMost => Check::TokenAtMost { offset: reader.u16()?, max: reader.u64()? },
            Kind::NewTokenAccount => Check::NewTokenAccount { min: reader.u64()?, identity: reader.identity()? },
            Kind::Bytes => Check::Bytes { offset: reader.u16()?, bytes: reader.field()? },
            Kind::LamportSumAtLeast => {
                let floor = reader.i128()?;
                let count = usize::from(*reader.array::<1>()?.first().ok_or(GuardError::BadSnapshot)?);

                Check::LamportSumAtLeast { floor, others: reader.take(count)? }
            }
            Kind::FreshAccount => {
                let kept_owner = match reader.array::<1>()? {
                    [0] => None,
                    [1] => Some(Address(*reader.array::<KEY_LEN>()?)),
                    [_] => return Err(GuardError::BadSnapshot),
                };

                Check::FreshAccount { kept_owner, supply: reader.u64()? }
            }
            Kind::DelegateWithin => Check::DelegateWithin { before: reader.delegation_state()? },
            Kind::CoveredNative => Check::CoveredNative,
            Kind::CoveredDeclared => Check::CoveredDeclared {
                owner: Address(*reader.array()?),
                data_len: reader.u16()?,
                discriminator: reader.field()?,
            },
            Kind::CoveredLabels => Check::CoveredLabels { lamports: reader.u64()?, identity: reader.field()? },
        };

        Ok(Some(Next { account, check, rest: reader.0 }))
    }
}

/// One check of a snapshot, and the checks after it.
struct Next<'a> {
    account: &'a [u8; KEY_LEN],
    check: Check<'a>,
    rest: &'a [u8],
}

/// Reads a check's payload from the front of the bytes.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Result<&'a [u8; N], GuardError> {
        let (array, rest) = self.0.split_first_chunk::<N>().ok_or(GuardError::BadSnapshot)?;
        self.0 = rest;

        Ok(array)
    }

    fn identity(&mut self) -> Result<TokenIdentity, GuardError> {
        let program = match self.array::<1>()? {
            [0] => TokenProgram::Spl,
            [1] => TokenProgram::Token2022,
            [_] => return Err(GuardError::BadSnapshot),
        };
        let mint = Address(*self.array()?);
        let authority = Address(*self.array()?);

        Ok(TokenIdentity { program, mint, authority })
    }

    fn delegation_state(&mut self) -> Result<DelegationState, GuardError> {
        let tag = self.array::<1>()?;
        let delegate = Address(*self.array()?);
        let allowance = self.u64()?;

        match tag {
            [0] if delegate == Address::default() && allowance == 0 => Ok(DelegationState::None),
            [1] => Ok(DelegationState::Some(Delegation { delegate, allowance })),
            [_] => Err(GuardError::BadSnapshot),
        }
    }

    fn i128(&mut self) -> Result<i128, GuardError> {
        self.array::<16>().map(|bytes| i128::from_le_bytes(*bytes))
    }

    fn u64(&mut self) -> Result<u64, GuardError> {
        self.array::<8>().map(|bytes| u64::from_le_bytes(*bytes))
    }

    fn u16(&mut self) -> Result<u16, GuardError> {
        self.array::<2>().map(|bytes| u16::from_le_bytes(*bytes))
    }

    /// A `u16` length, then that many bytes.
    fn field(&mut self) -> Result<&'a [u8], GuardError> {
        let len = usize::from(self.u16()?);

        self.take(len)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], GuardError> {
        let (bytes, rest) = self.0.split_at_checked(len).ok_or(GuardError::BadSnapshot)?;
        self.0 = rest;

        Ok(bytes)
    }
}

/// A `u8` count, then that many items of `N` bytes, and the bytes after them.
fn counted<const N: usize>(bytes: &[u8]) -> Result<(&[[u8; N]], &[u8]), GuardError> {
    let (count, rest) = bytes.split_first().ok_or(GuardError::BadSnapshot)?;
    let len = usize::from(*count).checked_mul(N).ok_or(GuardError::BadSnapshot)?;
    let (items, rest) = rest.split_at_checked(len).ok_or(GuardError::BadSnapshot)?;
    let (items, []) = items.as_chunks::<N>() else { return Err(GuardError::BadSnapshot) };

    Ok((items, rest))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    fn account(lamports: u64, data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: Address([1; 32]), owner: sdp_intents_spec::token::TOKEN_PROGRAM, lamports, data }
    }

    /// A token account that holds 500.
    fn token_data() -> [u8; 165] {
        let mut data = [0u8; 165];
        data[64..72].copy_from_slice(&500u64.to_le_bytes());

        data
    }

    fn holds(check: Check<'_>, account: &GuardedAccount<'_>) -> bool {
        let empty = Snapshot::default().encode().unwrap();

        check.holds(account, &SnapshotView::parse(&empty).unwrap(), &[*account])
    }

    const IDENTITY: TokenIdentity =
        TokenIdentity { program: TokenProgram::Spl, mint: Address([0; 32]), authority: Address([0; 32]) };

    #[test]
    fn a_closed_account_reads_as_a_zero_balance() {
        let data = token_data();
        let closed = account(0, &data);
        let holding = |floor| Check::TokenHolding { identity: IDENTITY, floor };

        assert!(holds(holding(0), &closed));
        assert!(holds(holding(-500), &closed));
        assert!(!holds(holding(1), &closed));
        assert!(holds(Check::TokenBytes { offset: 32, bytes: &[9; 32] }, &closed));
        assert!(!holds(holding(0), &account(1, &[])));
    }

    #[test]
    fn an_open_account_compares_its_identity_and_amount() {
        let data = token_data();
        let open = account(1, &data);
        let holding = |floor| Check::TokenHolding { identity: IDENTITY, floor };

        assert!(holds(holding(500), &open));
        assert!(!holds(holding(501), &open));

        let mut other_mint = data;
        other_mint[..32].fill(42);
        assert!(!holds(holding(500), &account(1, &other_mint)));

        let mut other_authority = data;
        other_authority[32..64].fill(42);
        assert!(!holds(holding(500), &account(1, &other_authority)));

        let other_program = TokenProgram::Token2022.address();
        let same_bytes_other_program = GuardedAccount { owner: other_program, ..open };
        assert!(!holds(holding(500), &same_bytes_other_program));

        assert!(holds(Check::TokenBytes { offset: 32, bytes: &[0; 32] }, &open));
        assert!(!holds(Check::Bytes { offset: 160, bytes: &[0; 8] }, &open));
        assert!(holds(Check::TokenAtMost { offset: 64, max: 500 }, &open));
    }

    #[test]
    fn a_delegate_can_only_keep_or_reduce_its_allowance() {
        let delegate = |allowance| DelegationState::Some(Delegation { delegate: Address([5; 32]), allowance });
        let check = Check::DelegateWithin { before: delegate(50) };

        for allowance in [0u64, 49, 50, 51] {
            let mut data = token_data();
            data[72] = 1;
            data[76..108].fill(5);
            data[121..129].copy_from_slice(&allowance.to_le_bytes());

            assert_eq!(holds(check, &account(1, &data)), allowance <= 50);
        }

        assert!(holds(check, &account(1, &token_data())));
    }

    /// Every snapshot that encodes parses, and its checks read back in order.
    #[test]
    fn an_encoded_snapshot_reads_back() {
        let mut snapshot = Snapshot::default();
        snapshot.push(&Address([1; 32]), Kind::LamportsAtLeast, &(-7i128).to_le_bytes()).unwrap();
        snapshot.bytes(&Address([2; 32]), Kind::Bytes, 4, &[5; 3]).unwrap();
        let bytes = snapshot.encode().unwrap();
        let view = SnapshotView::parse(&bytes).unwrap();

        let first = view.next(view.checks).unwrap().unwrap();
        assert_eq!((first.account, first.check), (&[1; 32], Check::LamportsAtLeast { floor: -7 }));
        let second = view.next(first.rest).unwrap().unwrap();
        assert_eq!((second.account, second.check), (&[2; 32], Check::Bytes { offset: 4, bytes: &[5; 3] }));
        assert!(view.next(second.rest).unwrap().is_none());
    }

    /// Arbitrary bytes never panic.
    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut snapshot = Snapshot::default();
        let mut payload = [3; 8].to_vec();
        write_identity(&mut payload, IDENTITY);
        snapshot.push(&Address([1; 32]), Kind::NewTokenAccount, &payload).unwrap();
        snapshot.bytes(&Address([1; 32]), Kind::TokenBytes, 72, &[1, 0, 0, 0]).unwrap();
        let bytes = snapshot.encode().unwrap();
        let after = [account(1, &[])];

        for end in 0..bytes.len() {
            if let Ok(view) = SnapshotView::parse(&bytes[..end]) {
                let _ = view.holds(&after);
            }
        }

        for flipped in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[flipped] ^= 0xff;

            if let Ok(view) = SnapshotView::parse(&changed) {
                let _ = view.holds(&after);
            }
        }
    }
}
