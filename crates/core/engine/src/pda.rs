//! Derives program addresses with one SHA-256 and one curve check for each bump, as the runtime
//! does. In a program, both are syscalls that cost far less than the 1,500 compute units of the
//! runtime's address syscalls. A program takes the bump that the plan states. Only the canonical
//! bump is supported: a stated bump derives an address only when the search finds that bump. Any
//! other bump derives nothing, so the plan fails.

use intents_spec::Address;

use crate::value::Bytes;

/// The runtime allows 16 seeds, and the bump takes one of them.
pub(crate) const MAX_SEEDS: usize = 16;

/// `ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL`.
pub const ASSOCIATED_TOKEN_PROGRAM: Address = Address([
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218, 255, 16, 132, 4, 142,
    123, 216, 219, 233, 248, 89,
]);

/// The longest seed that the runtime allows.
const MAX_SEED_LEN: usize = 32;
const PDA_MARKER: &[u8] = b"ProgramDerivedAddress";

/// A program address and its canonical bump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramAddress {
    pub address: Address,
    pub bump: u8,
}

/// The highest bump whose address is off the curve, as the runtime's `try_find_program_address`.
/// `None` when the seeds break a runtime limit or no bump gives an address off the curve.
pub(crate) fn find<S: AsRef<[u8]>>(seeds: &[S], program: &Address) -> Option<ProgramAddress> {
    (0..=u8::MAX).rev().find_map(|bump| Some(ProgramAddress { address: create(seeds, bump, program)?, bump }))
}

/// The address of `seeds` with any `bump`, as the runtime's `create_program_address`. `None` when
/// the seeds break a runtime limit or the address is on the curve.
fn create<S: AsRef<[u8]>>(seeds: &[S], bump: u8, program: &Address) -> Option<Address> {
    if seeds.len() >= MAX_SEEDS || seeds.iter().any(|seed| seed.as_ref().len() > MAX_SEED_LEN) {
        return None;
    }

    let address = candidate(seeds, bump, program);

    (!solana_address::bytes_are_curve_point(address.0)).then_some(address)
}

/// `with_bump` for seeds as byte slices, as a builder holds them.
pub fn program_address(seeds: &[&[u8]], bump: u8, program: &Address) -> Option<Address> {
    with_bump(seeds, bump, program)
}

/// `create` for seeds as byte slices. Like the runtime, it accepts a bump that is not canonical.
pub fn create_program_address(seeds: &[&[u8]], bump: u8, program: &Address) -> Option<Address> {
    create(seeds, bump, program)
}

/// The address of `seeds` under `program` with the canonical bump, which a search finds.
pub fn find_program_address(seeds: &[&[u8]], program: &Address) -> Option<Address> {
    find(seeds, program).map(|found| found.address)
}

/// [`find_program_address`] with the canonical bump, for a program that signs with the seeds.
pub fn find_program_address_and_bump(seeds: &[&[u8]], program: &Address) -> Option<ProgramAddress> {
    find(seeds, program)
}

/// The address of `seeds` with `bump` under `program`, when `bump` is the canonical bump. It costs
/// the same hashes as the search, because a canonical bump needs each higher bump on the curve.
pub(crate) fn with_bump<S: AsRef<[u8]>>(seeds: &[S], bump: u8, program: &Address) -> Option<Address> {
    find(seeds, program).filter(|found| found.bump == bump).map(|found| found.address)
}

/// The SHA-256 of the seeds, the bump, the program, and the marker, as the runtime derives an
/// address.
fn candidate<S: AsRef<[u8]>>(seeds: &[S], bump: u8, program: &Address) -> Address {
    let mut storage: [&[u8]; MAX_SEEDS + 3] = [&[]; MAX_SEEDS + 3];
    let bump = [bump];
    let tail: [&[u8]; 3] = [&bump, &program.0, PDA_MARKER];
    let parts = seeds.iter().map(AsRef::as_ref).chain(tail);
    let used = storage.iter_mut().zip(parts).map(|(part, seed)| *part = seed).count();

    Address(solana_sha256_hasher::hashv(storage.get(..used).unwrap_or_default()).to_bytes())
}

/// The seeds of the associated token account of `owner` for `mint`.
pub(crate) fn ata_seeds<'s>(owner: &'s Address, mint: &'s Address, token_program: &'s Address) -> [Bytes<'s>; 3] {
    [Bytes::from_address(owner), Bytes::from_address(token_program), Bytes::from_address(mint)]
}

/// The associated token account of `owner` for `mint`, under `token_program`.
pub fn associated_token_account(owner: &Address, mint: &Address, token_program: &Address) -> Option<Address> {
    find(&ata_seeds(owner, mint, token_program), &ASSOCIATED_TOKEN_PROGRAM).map(|found| found.address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{self, address};

    #[test]
    fn the_constant_is_the_associated_token_program() {
        assert_eq!(ASSOCIATED_TOKEN_PROGRAM, address(test_support::ASSOCIATED_TOKEN_PROGRAM));
    }

    #[test]
    fn refuses_seventeen_seeds() {
        let seeds = [Bytes::EMPTY; 17];

        assert_eq!(find(&seeds, &Address([1; 32])), None);
        assert_eq!(with_bump(&seeds[..16], 255, &Address([1; 32])), None);
    }

    /// The canonical bump derives the address that the search finds.
    #[test]
    fn a_bump_derives_the_address_that_the_search_finds() {
        let owner = Address([3; 32]);
        let mint = Address([4; 32]);
        let token = address(test_support::TOKEN_PROGRAM);
        let seeds = ata_seeds(&owner, &mint, &token);
        let found = find(&seeds, &ASSOCIATED_TOKEN_PROGRAM).unwrap();

        assert_eq!(with_bump(&seeds, found.bump, &ASSOCIATED_TOKEN_PROGRAM), Some(found.address));
    }

    /// The search and the derivation give the runtime's address and bump for each bump and set of
    /// seeds, and the same refusals.
    #[test]
    fn derives_as_the_runtime() {
        let program = solana_address::Address::new_from_array([7; 32]);
        let long = [9; 33];
        let empty: &[u8] = &[];
        let seed_sets: [&[&[u8]]; 6] =
            [&[], &[b"vector"], &[b"intent_scratch", &[3; 32]], &[&[0; 32], &[255; 32]], &[&long], &[empty; 16]];

        for seeds in seed_sets {
            let runtime_find = solana_address::Address::try_find_program_address(seeds, &program);
            let found = find(seeds, &Address(program.to_bytes()));
            let found = found.map(|found| (found.address.0, found.bump));
            assert_eq!(found, runtime_find.map(|(address, bump)| (address.to_bytes(), bump)));

            for bump in 0..=u8::MAX {
                let bump_seed = [bump];
                let with_bump: alloc::vec::Vec<&[u8]> = seeds.iter().copied().chain([&bump_seed[..]]).collect();
                let runtime = solana_address::Address::create_program_address(&with_bump, &program).ok();
                let created = create(seeds, bump, &Address(program.to_bytes()));
                assert_eq!(created.map(|address| address.0), runtime.map(|address| address.to_bytes()));
            }
        }
    }

    /// A bump below the canonical one derives nothing, even when its hash is off the curve, and so
    /// does a bump above it.
    #[test]
    fn only_the_canonical_bump_derives_an_address() {
        let token = address(test_support::TOKEN_PROGRAM);
        let derivations = (0u8..64).map(|byte| {
            let owner = Address([byte; 32]);
            let mint = Address([4; 32]);
            let seeds = ata_seeds(&owner, &mint, &token);
            let found = find(&seeds, &ASSOCIATED_TOKEN_PROGRAM).unwrap();
            let others = (0u8..=255).filter(|bump| *bump != found.bump);

            others.filter(|bump| with_bump(&seeds, *bump, &ASSOCIATED_TOKEN_PROGRAM).is_some()).count()
        });

        assert_eq!(derivations.sum::<usize>(), 0);
    }
}
