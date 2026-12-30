//! The guard hook ABI. In each `execute` call, the registry calls the before hook of each guard of
//! the scope ahead of the first step, and the after hook behind the last step. The executor PDA of
//! the guard signs both calls, so only the registry writes a claim.
//!
//! allow-verbose: a guard program builds its account list and its reads from this ABI.
//! The accounts of both hooks, in order: the executor PDA (signer), the scope, the guard's config,
//! the guard's counter (writable), the principal, `tracked_count` tracked accounts, and
//! `tail_count` tail accounts. All accounts but the counter are read-only.
//!
//! The before data is `GUARD_BEFORE_V2`, the head, `step_count` steps, then the `StepArgs` bytes of
//! each step after a `u16` length. The after data is `GUARD_AFTER_V2`, then the head.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use crate::invocation::cursor::ByteCursor;
use crate::wire::{DocumentIdV1, PodU16, PodU64, Reserved};
use crate::{Address, IntentVersions, NameHasher, SpecError};

pub const GUARD_BEFORE_V2: [u8; 8] = [216, 229, 105, 5, 254, 242, 233, 60];
pub const GUARD_AFTER_V2: [u8; 8] = [48, 174, 185, 54, 59, 222, 251, 74];
pub const GUARD_CLAIM_VERSION: u8 = 2;
/// The executor PDA of a guard is `[EXECUTOR_SEED, guard_program]`, so a guard cannot replay its
/// executor signature into the hooks of another guard program.
pub const EXECUTOR_SEED: &[u8] = b"executor";

/// The seeds of the executor PDA of `guard_program` under the registry, before the bump.
pub fn executor_seeds(guard_program: &Address) -> [&[u8]; 2] {
    [EXECUTOR_SEED, &guard_program.0]
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct GuardClaimHeadV2 {
    pub version: u8,
    pub step_count: u8,
    pub tracked_count: u8,
    pub tail_count: u8,
    pub reserved: Reserved<4>,
    /// The `relay_fee` of the `execute` call, or zero. A spending limit counts it.
    pub relay_fee: PodU64,
    pub principal: Address,
    pub scope: Address,
    pub bundle_hash: [u8; 32],
    /// The SHA-256 of the addresses of the tracked accounts, in account order.
    pub tracked_hash: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct GuardStepV2 {
    /// The [`step_digest`] of the step.
    pub digest: [u8; 32],
    pub interface: DocumentIdV1,
    pub implementation: DocumentIdV1,
}

/// An input of a step that reads a measured output of an earlier step, and the digest of that step.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct ChainedSourceV1 {
    pub input: u8,
    pub output: u8,
    pub source_digest: [u8; 32],
}

const _: () = {
    use core::mem::size_of;

    assert!(size_of::<GuardClaimHeadV2>() == 144);

    assert!(size_of::<GuardStepV2>() == 172);

    assert!(size_of::<ChainedSourceV1>() == 34);
};

/// The digest that a delay schedules: the SHA-256 of the version accounts of the intent's interface
/// and implementation, the intent, then each chained source. A version account sits at the address
/// of its document's id, so a schedule covers the documents that run the intent and where its amount
/// comes from. Without a chained source, the bytes are a stated intent's value ([`crate::Versioned`]),
/// so the scope guard hashes the value that `guard.schedule` states. The registry, the guard and the
/// wallets compute it with this one function.
pub fn step_digest<H: NameHasher>(intent: &[u8], versions: &IntentVersions, sources: &[ChainedSourceV1]) -> [u8; 32] {
    H::sha256(&[bytemuck::bytes_of(versions), intent, bytemuck::cast_slice(sources)])
}

fn parse_head<'a>(
    cursor: &mut ByteCursor<'a, SpecError>,
    discriminator: [u8; 8],
) -> Result<&'a GuardClaimHeadV2, SpecError> {
    if cursor.take(8)? != discriminator {
        return Err(SpecError::WrongKind);
    }

    let head: &GuardClaimHeadV2 = cursor.fixed()?;
    if head.version != GUARD_CLAIM_VERSION {
        return Err(SpecError::UnsupportedVersion);
    }

    if !head.reserved.is_zero() {
        return Err(SpecError::NotCanonical);
    }

    Ok(head)
}

/// The data of a before hook.
#[derive(Clone, Copy, Debug)]
pub struct BeforeClaim<'a> {
    head: &'a GuardClaimHeadV2,
    steps: &'a [GuardStepV2],
    step_args: &'a [u8],
}

impl<'a> BeforeClaim<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let head = parse_head(&mut cursor, GUARD_BEFORE_V2)?;
        let steps = cursor.entries(usize::from(head.step_count))?;
        let step_args = cursor.rest();
        let mut args = StepArgs { cursor: ByteCursor::new(step_args, SpecError::Truncated) };
        for _ in steps {
            args.next_args()?;
        }

        args.cursor.finish()?;

        Ok(Self { head, steps, step_args })
    }

    pub fn head(&self) -> &'a GuardClaimHeadV2 {
        self.head
    }

    pub fn steps(&self) -> &'a [GuardStepV2] {
        self.steps
    }

    /// The `StepArgs` bytes of each step, in step order.
    pub fn step_args(&self) -> StepArgs<'a> {
        StepArgs { cursor: ByteCursor::new(self.step_args, SpecError::Truncated) }
    }
}

pub struct StepArgs<'a> {
    cursor: ByteCursor<'a, SpecError>,
}

impl<'a> StepArgs<'a> {
    fn next_args(&mut self) -> Result<&'a [u8], SpecError> {
        let len: &PodU16 = self.cursor.fixed()?;

        self.cursor.take(usize::from(len.get()))
    }
}

/// `BeforeClaim::parse` checked every length, so the walk ends exactly at the last step's bytes.
impl<'a> Iterator for StepArgs<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        self.next_args().ok()
    }
}

/// The data of an after hook.
#[derive(Clone, Copy, Debug)]
pub struct AfterClaim<'a> {
    head: &'a GuardClaimHeadV2,
}

impl<'a> AfterClaim<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let head = parse_head(&mut cursor, GUARD_AFTER_V2)?;
        cursor.finish()?;

        Ok(Self { head })
    }

    pub fn head(&self) -> &'a GuardClaimHeadV2 {
        self.head
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::bytes_of;
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};

    use super::*;

    fn head(step_count: u8, relay_fee: u64) -> GuardClaimHeadV2 {
        GuardClaimHeadV2 {
            version: GUARD_CLAIM_VERSION,
            step_count,
            tracked_count: 2,
            tail_count: 1,
            relay_fee: PodU64::new(relay_fee),
            principal: Address([1; 32]),
            scope: Address([2; 32]),
            bundle_hash: [3; 32],
            tracked_hash: [4; 32],
            ..GuardClaimHeadV2::zeroed()
        }
    }

    fn step(seed: u8) -> GuardStepV2 {
        let id = |byte| DocumentIdV1 { publisher: Address([byte; 32]), name_hash: [byte; 32], ..Default::default() };

        GuardStepV2 { digest: [seed; 32], interface: id(seed), implementation: id(seed.wrapping_add(1)) }
    }

    fn before_bytes(head: &GuardClaimHeadV2, steps: &[GuardStepV2], args: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = [GUARD_BEFORE_V2.as_slice(), bytes_of(head)].concat();
        steps.iter().for_each(|step| bytes.extend_from_slice(bytes_of(step)));
        for arg in args {
            bytes.extend_from_slice(&u16::try_from(arg.len()).unwrap().to_le_bytes());
            bytes.extend_from_slice(arg);
        }

        bytes
    }

    #[test]
    fn discriminators_match_their_names() {
        for (name, discriminator) in
            [("global:guard_before_v2", GUARD_BEFORE_V2), ("global:guard_after_v2", GUARD_AFTER_V2)]
        {
            assert_eq!(Sha256::digest(name).get(..8), Some(discriminator.as_slice()));
        }
    }

    #[test]
    fn the_executor_seed_and_the_head_bytes_are_pinned() {
        assert_eq!(EXECUTOR_SEED, b"executor");
        assert_eq!(executor_seeds(&Address([7; 32])), [b"executor".as_slice(), &[7; 32]]);

        let bytes = bytes_of(&head(1, 0x0102)).to_vec();
        assert_eq!(bytes.get(..12), Some(&[2, 1, 2, 1, 0, 0, 0, 0, 2, 1, 0, 0][..]));
        assert_eq!(bytes.get(16..17), Some(&[1][..]));
        assert_eq!(bytes.get(112..113), Some(&[4][..]));
    }

    #[test]
    fn the_executor_of_each_guard_program_differs() {
        let registry = solana_address::Address::new_from_array(crate::REGISTRY_PROGRAM.0);
        let executor =
            |guard: &Address| solana_address::Address::find_program_address(&executor_seeds(guard), &registry).0;

        assert_ne!(executor(&Address([5; 32])), executor(&Address([6; 32])));
    }

    #[test]
    fn the_step_bytes_are_pinned() {
        let step = step(9);
        let bytes = bytes_of(&step);
        assert_eq!(bytes.get(..32), Some(&[9; 32][..]));
        assert_eq!(bytes.get(32..64), Some(&[9; 32][..]));
        assert_eq!(bytes.get(102..134), Some(&[10; 32][..]));
    }

    struct Sha2;

    impl NameHasher for Sha2 {
        fn sha256(parts: &[&[u8]]) -> [u8; 32] {
            parts.iter().fold(Sha256::new(), |hasher, part| hasher.chain_update(part)).finalize().into()
        }
    }

    /// The registry's LiteSVM tests hash the same bytes by hand (`scheduled_digest`), and the
    /// wallet's review computes the digest with this function. A change of the digest fails here first.
    #[test]
    fn the_step_digest_is_pinned() {
        let versions = IntentVersions { interface: Address([1; 32]), implementation: Address([2; 32]) };
        let plain = step_digest::<Sha2>(b"intent", &versions, &[]);
        let source = ChainedSourceV1 { input: 2, output: 0, source_digest: plain };
        let chained = step_digest::<Sha2>(b"intent", &versions, &[source]);

        let stated = crate::Versioned { versions, bytes: b"intent" }.to_vec();
        assert_eq!(plain, <[u8; 32]>::from(Sha256::digest(&stated)));
        let concatenated = [stated.as_slice(), &[2, 0], &plain].concat();
        assert_eq!(chained, <[u8; 32]>::from(Sha256::digest(&concatenated)));
        assert_eq!(hex(&plain), "601a311e4084c2621649dd947405ada3e4120ff71c2090ef3e311c02be9d04f5");
        assert_eq!(hex(&chained), "6ab9b64aeb18e78d478e16776f6eed7b1a69da356bbb57610acec620830dd381");
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn a_before_claim_refuses_a_bad_head_or_extra_bytes() {
        let steps = [step(1)];
        let args = [vec![7, 8]];
        let valid = before_bytes(&head(1, 0), &steps, &args);
        assert!(BeforeClaim::parse(&valid).is_ok());

        let mut nonzero = valid.clone();
        nonzero[12] = 1;
        assert_eq!(BeforeClaim::parse(&nonzero).err(), Some(SpecError::NotCanonical));
        let mut version = valid.clone();
        version[8] = 1;
        assert_eq!(BeforeClaim::parse(&version).err(), Some(SpecError::UnsupportedVersion));
        let after = [GUARD_AFTER_V2.as_slice(), &valid[8..]].concat();
        assert_eq!(BeforeClaim::parse(&after).err(), Some(SpecError::WrongKind));
        let extra = [valid.as_slice(), &[0]].concat();
        assert_eq!(BeforeClaim::parse(&extra).err(), Some(SpecError::LengthMismatch));
    }

    #[test]
    fn an_after_claim_is_its_head_alone() {
        let bytes = [GUARD_AFTER_V2.as_slice(), bytes_of(&head(2, 7))].concat();

        assert_eq!(AfterClaim::parse(&bytes).map(|claim| *claim.head()), Ok(head(2, 7)));
        assert_eq!(AfterClaim::parse(&[bytes.as_slice(), &[0]].concat()).err(), Some(SpecError::LengthMismatch));
    }

    proptest! {
        #[test]
        fn before_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = BeforeClaim::parse(&bytes);
            let _ = BeforeClaim::parse(&[GUARD_BEFORE_V2.as_slice(), &bytes].concat());
        }

        #[test]
        fn after_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = AfterClaim::parse(&bytes);
            let _ = AfterClaim::parse(&[GUARD_AFTER_V2.as_slice(), &bytes].concat());
        }

        #[test]
        fn a_before_claim_round_trips(
            pairs in proptest::collection::vec((any::<u8>(), proptest::collection::vec(any::<u8>(), 0..40)), 0..5),
            relay_fee in any::<u64>(),
        ) {
            let steps: Vec<GuardStepV2> = pairs.iter().map(|(seed, _)| step(*seed)).collect();
            let args: Vec<Vec<u8>> = pairs.into_iter().map(|(_, args)| args).collect();
            let head = head(u8::try_from(steps.len()).unwrap(), relay_fee);
            let bytes = before_bytes(&head, &steps, &args);
            let claim = BeforeClaim::parse(&bytes).unwrap();

            prop_assert_eq!(claim.head(), &head);
            prop_assert_eq!(claim.steps(), steps.as_slice());
            prop_assert!(claim.step_args().eq(args.iter().map(Vec::as_slice)));
        }
    }
}
