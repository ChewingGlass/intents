//! A segment's guards with the state that they compare against. `begin_intent` builds the
//! snapshot before the span, so each check already holds the value from before the span, and
//! `end_intent` evaluates it against the accounts after the span with no recipe.
//!
//! allow-verbose: the registry writes these bytes and reads them back, so the layout is a wire format.
//! The bytes are [`VERSION`], the count of accounts, and each account's address. Then come the count
//! of kept keys and each key, and the count of delegation rules. A rule contains its owner, mint,
//! and delegate state. A delegate state contains a tag, a key, and a `u64` allowance. Then come the
//! checks, each a kind byte, the index of its account, and the payload of its [`Check`] variant.
//! Integers are little endian. A check that copies bytes copies only the field that a guard reads:
//! an owner, a delegate, a close authority, or an authority field at any offset.

use alloc::vec::Vec;
use core::ops::Range;

use sdp_intents_engine::token::{Delegation, DelegationState, TokenIdentity, TokenProgram};
use sdp_intents_spec::Address;

use crate::coverage::{declared_holds, labels_identity, native_supported};
use crate::delegation::DelegationRule;
use crate::fresh::{fresh_holds, u64_at};
use crate::guards::GuardedAccount;
use crate::kinds::SYSTEM_PROGRAM;
use crate::lamports::sol_held;
use crate::GuardError;

pub const VERSION: u8 = 3;

/// One check of one account. [`Check::encode`] and [`Check::decode`] hold the kind byte and the
/// payload of each variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Check<'a> {
    /// A floor of the raw lamports.
    LamportsAtLeast {
        floor: i128,
    },
    NoLamports,
    /// The System program as the owner, and the data length.
    SystemFrame {
        data_len: u64,
    },
    /// A closed account holds zero.
    TokenHolding {
        identity: TokenIdentity,
        floor: i128,
    },
    /// The bytes at `offset`. A closed account passes, because the lamport guards count where its
    /// lamports went.
    TokenBytes {
        offset: u16,
        bytes: &'a [u8],
    },
    /// A ceiling of the integer at `offset`. A closed account passes.
    TokenAtMost {
        offset: u16,
        max: u64,
    },
    NewTokenAccount {
        min: u64,
        identity: TokenIdentity,
    },
    /// The bytes at `offset`. A closed account fails.
    Bytes {
        offset: u16,
        bytes: &'a [u8],
    },
    /// A floor of the SOL that this account and `others` hold together. `others` holds an index
    /// into the snapshot's addresses for each other account.
    LamportSumAtLeast {
        floor: i128,
        others: &'a [u8],
    },
    /// An account that held nothing. `kept_owner` is the key that keeps owning it, and `supply`
    /// is the most that it may mint if it ends a mint.
    FreshAccount {
        kept_owner: Option<Address>,
        supply: u64,
    },
    DelegateWithin {
        before: DelegationState,
    },
    CoveredNative,
    CoveredDeclared {
        owner: Address,
        data_len: u16,
        discriminator: &'a [u8],
    },
    CoveredLabels {
        lamports: u64,
        identity: &'a [u8],
    },
}

impl<'a> Check<'a> {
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

    /// Appends the kind byte, `account`, and the payload.
    fn encode(&self, account: u8, out: &mut Vec<u8>) -> Result<(), GuardError> {
        let mut out = Writer(out);
        let head = |kind: u8| [kind, account];

        match *self {
            Self::LamportsAtLeast { floor } => out.bytes(&head(1)).i128(floor),
            Self::NoLamports => out.bytes(&head(2)),
            Self::SystemFrame { data_len } => out.bytes(&head(3)).u64(data_len),
            Self::TokenHolding { identity, floor } => out.bytes(&head(4)).identity(identity).i128(floor),
            Self::TokenBytes { offset, bytes } => out.bytes(&head(6)).u16(offset).field(bytes)?,
            Self::TokenAtMost { offset, max } => out.bytes(&head(7)).u16(offset).u64(max),
            Self::NewTokenAccount { min, identity } => out.bytes(&head(8)).u64(min).identity(identity),
            Self::Bytes { offset, bytes } => out.bytes(&head(9)).u16(offset).field(bytes)?,
            Self::LamportSumAtLeast { floor, others } => {
                let count = u8::try_from(others.len()).map_err(|_| GuardError::Overflow)?;

                out.bytes(&head(10)).i128(floor).bytes(&[count]).bytes(others)
            }
            Self::FreshAccount { kept_owner: None, supply } => out.bytes(&head(11)).bytes(&[0]).u64(supply),
            Self::FreshAccount { kept_owner: Some(owner), supply } => {
                out.bytes(&head(11)).bytes(&[1]).bytes(&owner.0).u64(supply)
            }
            Self::DelegateWithin { before } => out.bytes(&head(12)).delegation_state(before),
            Self::CoveredNative => out.bytes(&head(13)),
            Self::CoveredDeclared { owner, data_len, discriminator } => {
                out.bytes(&head(14)).bytes(&owner.0).u16(data_len).field(discriminator)?
            }
            Self::CoveredLabels { lamports, identity } => out.bytes(&head(15)).u64(lamports).field(identity)?,
        };

        Ok(())
    }

    /// The check of kind byte `kind`, from its payload at the front of `reader`.
    fn decode(kind: u8, reader: &mut Reader<'a>) -> Result<Self, GuardError> {
        Ok(match kind {
            1 => Self::LamportsAtLeast { floor: reader.i128()? },
            2 => Self::NoLamports,
            3 => Self::SystemFrame { data_len: reader.u64()? },
            4 => Self::TokenHolding { identity: reader.identity()?, floor: reader.i128()? },
            6 => Self::TokenBytes { offset: reader.u16()?, bytes: reader.field()? },
            7 => Self::TokenAtMost { offset: reader.u16()?, max: reader.u64()? },
            8 => Self::NewTokenAccount { min: reader.u64()?, identity: reader.identity()? },
            9 => Self::Bytes { offset: reader.u16()?, bytes: reader.field()? },
            10 => {
                let floor = reader.i128()?;
                let [count] = *reader.array::<1>()?;

                Self::LamportSumAtLeast { floor, others: reader.take(usize::from(count))? }
            }
            11 => {
                let kept_owner = match reader.array::<1>()? {
                    [0] => None,
                    [1] => Some(Address(*reader.array::<KEY_LEN>()?)),
                    [_] => return Err(GuardError::BadSnapshot),
                };

                Self::FreshAccount { kept_owner, supply: reader.u64()? }
            }
            12 => Self::DelegateWithin { before: reader.delegation_state()? },
            13 => Self::CoveredNative,
            14 => Self::CoveredDeclared {
                owner: Address(*reader.array()?),
                data_len: reader.u16()?,
                discriminator: reader.field()?,
            },
            15 => Self::CoveredLabels { lamports: reader.u64()?, identity: reader.field()? },
            _ => return Err(GuardError::BadSnapshot),
        })
    }
}

fn bytes_at(data: &[u8], offset: u16, len: usize) -> Option<&[u8]> {
    data.get(usize::from(offset)..)?.get(..len)
}

/// The bytes of `range` in `before`, which a check keeps.
pub(crate) fn kept<'d>(before: &GuardedAccount<'d>, range: &Range<u16>) -> Result<&'d [u8], GuardError> {
    before.data.get(usize::from(range.start)..usize::from(range.end)).ok_or(GuardError::Violated)
}

/// Builds a snapshot. It owns the address table, so each check names its account by an index
/// that exists.
pub(crate) struct SnapshotWriter<'g> {
    owners: &'g [Address],
    delegations: &'g [DelegationRule],
    addresses: Vec<Address>,
    checks: Vec<u8>,
}

impl<'g> SnapshotWriter<'g> {
    /// A delegation rule reads every account in the table, so with any rule every account of
    /// `before` enters it. A new account that ends delegated then cannot escape the rule.
    pub(crate) fn new(
        owners: &'g [Address],
        delegations: &'g [DelegationRule],
        before: &[GuardedAccount<'_>],
    ) -> Result<Self, GuardError> {
        let mut writer = Self { owners, delegations, addresses: Vec::new(), checks: Vec::new() };

        if !delegations.is_empty() {
            before.iter().try_for_each(|account| writer.index(&account.address).map(|_| ()))?;
        }

        Ok(writer)
    }

    pub(crate) fn push(&mut self, address: &Address, check: Check<'_>) -> Result<(), GuardError> {
        let index = self.index(address)?;

        check.encode(index, &mut self.checks)
    }

    /// The index of `address` among the addresses, which adds it when it is new.
    pub(crate) fn index(&mut self, address: &Address) -> Result<u8, GuardError> {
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
    pub(crate) fn finish(self) -> Result<Vec<u8>, GuardError> {
        let count = |len: usize| u8::try_from(len).map_err(|_| GuardError::Overflow);
        let keys = self.addresses.len().saturating_add(self.owners.len()).saturating_mul(KEY_LEN);
        let delegations = self.delegations.len().saturating_mul(DELEGATION_LEN);
        let mut bytes = Vec::with_capacity(keys.saturating_add(delegations).saturating_add(self.checks.len()));
        let mut out = Writer(&mut bytes);

        out.bytes(&[VERSION, count(self.addresses.len())?]);
        self.addresses.iter().for_each(|address| _ = out.bytes(&address.0));
        out.bytes(&[count(self.owners.len())?]);
        self.owners.iter().for_each(|owner| _ = out.bytes(&owner.0));
        out.bytes(&[count(self.delegations.len())?]);

        for delegation in self.delegations {
            out.bytes(&delegation.owner.0).bytes(&delegation.mint.0).delegation_state(delegation.requirement);
        }

        out.bytes(&self.checks);

        Ok(bytes)
    }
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
const DELEGATE_STATE_LEN: usize = 1 + KEY_LEN + 8;
const DELEGATION_LEN: usize = 2 * KEY_LEN + DELEGATE_STATE_LEN;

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

    /// The addresses that the checks read, which `end_intent` must be passed.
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
        let check = Check::decode(*kind, &mut reader)?;

        Ok(Some(Next { account, check, rest: reader.0 }))
    }
}

/// One check of a snapshot, and the checks after it.
struct Next<'a> {
    account: &'a [u8; KEY_LEN],
    check: Check<'a>,
    rest: &'a [u8],
}

/// Appends a check's payload. Each method writes what the same method of [`Reader`] reads.
struct Writer<'v>(&'v mut Vec<u8>);

impl Writer<'_> {
    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);

        self
    }

    fn identity(&mut self, identity: TokenIdentity) -> &mut Self {
        let program = match identity.program {
            TokenProgram::Spl => 0,
            TokenProgram::Token2022 => 1,
        };

        self.bytes(&[program]).bytes(&identity.mint.0).bytes(&identity.authority.0)
    }

    fn delegation_state(&mut self, state: DelegationState) -> &mut Self {
        match state {
            DelegationState::None => self.bytes(&[0; DELEGATE_STATE_LEN]),
            DelegationState::Some(delegation) => {
                self.bytes(&[1]).bytes(&delegation.delegate.0).u64(delegation.allowance)
            }
        }
    }

    fn i128(&mut self, value: i128) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn field(&mut self, bytes: &[u8]) -> Result<&mut Self, GuardError> {
        let len = u16::try_from(bytes.len()).map_err(|_| GuardError::Overflow)?;

        Ok(self.u16(len).bytes(bytes))
    }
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

    fn empty() -> Vec<u8> {
        SnapshotWriter::new(&[], &[], &[]).unwrap().finish().unwrap()
    }

    fn holds(check: Check<'_>, account: &GuardedAccount<'_>) -> bool {
        let empty = empty();

        check.holds(account, &SnapshotView::parse(&empty).unwrap(), &[*account])
    }

    const IDENTITY: TokenIdentity =
        TokenIdentity { program: TokenProgram::Spl, mint: Address([0; 32]), authority: Address([0; 32]) };

    /// One check of each variant.
    fn every_check() -> [Check<'static>; 15] {
        let delegate = DelegationState::Some(Delegation { delegate: Address([5; 32]), allowance: 9 });

        [
            Check::LamportsAtLeast { floor: -7 },
            Check::NoLamports,
            Check::SystemFrame { data_len: 80 },
            Check::TokenHolding { identity: IDENTITY, floor: 3 },
            Check::TokenBytes { offset: 72, bytes: &[1, 0, 0, 0] },
            Check::TokenAtMost { offset: 36, max: 11 },
            Check::NewTokenAccount { min: 4, identity: TokenIdentity { program: TokenProgram::Token2022, ..IDENTITY } },
            Check::Bytes { offset: 4, bytes: &[5; 3] },
            Check::LamportSumAtLeast { floor: 12, others: &[0] },
            Check::FreshAccount { kept_owner: None, supply: 2 },
            Check::FreshAccount { kept_owner: Some(Address([6; 32])), supply: 0 },
            Check::DelegateWithin { before: delegate },
            Check::CoveredNative,
            Check::CoveredDeclared { owner: Address([8; 32]), data_len: 40, discriminator: &[1, 2] },
            Check::CoveredLabels { lamports: 10, identity: &[3; 4] },
        ]
    }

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

        let emptied = account(0, &[]);
        assert!(holds(Check::TokenBytes { offset: 32, bytes: &[9; 32] }, &emptied));
        assert!(!holds(Check::Bytes { offset: 32, bytes: &[9; 32] }, &emptied));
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

    /// A wrapped SOL account's lamports include its token amount. The single-account floor reads
    /// the raw lamports, and the sum reads only the SOL outside the token amount.
    #[test]
    fn the_lamport_floor_and_the_lamport_sum_read_wrapped_sol_differently() {
        let mut native = token_data();
        native[109] = 1;
        let wrapped = account(600, &native);

        assert!(holds(Check::LamportsAtLeast { floor: 600 }, &wrapped));
        assert!(!holds(Check::LamportSumAtLeast { floor: 600, others: &[] }, &wrapped));
        assert!(holds(Check::LamportSumAtLeast { floor: 100, others: &[] }, &wrapped));
    }

    /// Every check that encodes decodes to the same check, in order, with its account.
    #[test]
    fn every_check_reads_back_as_written() {
        let delegations = [DelegationRule {
            owner: Address([2; 32]),
            mint: Address([3; 32]),
            requirement: DelegationState::Some(Delegation { delegate: Address([4; 32]), allowance: 1 }),
        }];
        let owners = [Address([9; 32])];
        let mut writer = SnapshotWriter::new(&owners, &delegations, &[]).unwrap();

        for (check, account) in every_check().into_iter().zip(1u8..) {
            writer.push(&Address([account; 32]), check).unwrap();
        }

        let bytes = writer.finish().unwrap();
        let view = SnapshotView::parse(&bytes).unwrap();
        let mut rest = view.checks;

        for (check, account) in every_check().into_iter().zip(1u8..) {
            let next = view.next(rest).unwrap().unwrap();
            assert_eq!((next.account, next.check), (&[account; 32], check));
            rest = next.rest;
        }

        assert!(view.next(rest).unwrap().is_none());
        assert_eq!(view.owners().collect::<Vec<_>>(), owners);
        assert_eq!(view.delegations().collect::<Result<Vec<_>, _>>().unwrap(), delegations);
    }

    /// With a delegation rule, the table holds every account before the span, even one with no
    /// check, so an account that ends delegated meets the rule.
    #[test]
    fn a_delegation_rule_indexes_every_account() {
        let rule =
            DelegationRule { owner: Address([2; 32]), mint: Address([3; 32]), requirement: DelegationState::None };
        let before = [account(1, &[]), GuardedAccount { address: Address([7; 32]), ..account(1, &[]) }];
        let bytes = SnapshotWriter::new(&[], &[rule], &before).unwrap().finish().unwrap();
        let view = SnapshotView::parse(&bytes).unwrap();

        assert_eq!(view.addresses().collect::<Vec<_>>(), [Address([1; 32]), Address([7; 32])]);
        assert!(SnapshotView::parse(&empty()).unwrap().addresses().next().is_none());
    }

    #[test]
    fn an_unknown_kind_a_bad_tag_or_a_short_check_does_not_parse() {
        let mut writer = SnapshotWriter::new(&[], &[], &[]).unwrap();
        writer.push(&Address([1; 32]), Check::FreshAccount { kept_owner: None, supply: 1 }).unwrap();
        let bytes = writer.finish().unwrap();
        let view = |bytes: &[u8]| SnapshotView::parse(bytes).unwrap().holds(&[account(0, &[])]);
        let checks_at = bytes.len() - 11;

        assert_eq!(view(&bytes), Ok(()));
        assert_eq!(view(&bytes[..bytes.len() - 1]), Err(GuardError::BadSnapshot));

        for (at, byte) in [(checks_at, 5), (checks_at, 16), (checks_at + 1, 1), (checks_at + 2, 2)] {
            let mut changed = bytes.clone();
            changed[at] = byte;
            assert_eq!(view(&changed), Err(GuardError::BadSnapshot));
        }
    }

    /// Arbitrary bytes never panic.
    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut writer = SnapshotWriter::new(&[], &[], &[]).unwrap();

        for check in every_check() {
            writer.push(&Address([1; 32]), check).unwrap();
        }

        let bytes = writer.finish().unwrap();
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
