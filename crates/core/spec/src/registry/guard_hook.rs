//! The guard hook ABI. In each `execute` call, the registry calls the before hook of each guard of
//! the scope ahead of the first step, and the after hook behind the last step. The executor PDA of
//! the guard signs both calls, so only the registry writes a claim.
//!
//! allow-verbose: a guard program builds its account list and its reads from this ABI.
//! The accounts of both hooks, in order: the executor PDA (signer), the scope, the guard's config,
//! the guard's counter (writable), the principal, `tracked_count` tracked accounts, and
//! `tail_count` tail accounts. All accounts but the counter are read-only.
//!
//! The before data is `GUARD_BEFORE_V1`, the head, `step_count` steps, then the `StepArgs` bytes of
//! each step after a `u16` length. The after data is `GUARD_AFTER_V1`, then the head.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use crate::invocation::cursor::ByteCursor;
use crate::invocation::execute_args::{ReadEntry, StepView};
use crate::wire::{DocumentIdV1, PodU16, PodU64, Reserved};
use crate::{Address, IntentVersions, SpecError, Versioned};

pub const GUARD_BEFORE_V1: [u8; 8] = [189, 89, 97, 249, 70, 129, 234, 80];
pub const GUARD_AFTER_V1: [u8; 8] = [82, 224, 97, 75, 34, 75, 15, 55];
pub const GUARD_CLAIM_VERSION: u8 = 1;
/// The executor PDA of a guard is `[EXECUTOR_SEED, guard_program]`, so a guard cannot replay its
/// executor signature into the hooks of another guard program.
pub const EXECUTOR_SEED: &[u8] = b"executor";

/// The seeds of the executor PDA of `guard_program` under the registry, before the bump.
pub fn executor_seeds(guard_program: &Address) -> [&[u8]; 2] {
    [EXECUTOR_SEED, &guard_program.0]
}

/// allow-verbose: a guard program builds its account lists from this ABI.
/// The guard calls that the registry makes for a step that schedules or cancels an action. The
/// executor PDA signs each one, as it signs the hooks. The data is the discriminator, then Borsh.
///
/// - `GUARD_SCHEDULE`, `action: Vec<u8>`: the executor, the wallet (signer), the scope, the counter
///   (writable), the rent payer (writable signer), then the System program.
/// - `GUARD_CANCEL`, `action: Vec<u8>`, and `GUARD_CANCEL_BY_VERSION`, the interface and the
///   implementation version accounts: the executor, the authority (signer), the scope, the wallet
///   (writable), then the counter (writable).
pub const GUARD_SCHEDULE: [u8; 8] = [0x95, 0xcb, 0xe5, 0xd1, 0x2f, 0x33, 0xdd, 0xce];
pub const GUARD_CANCEL: [u8; 8] = [0xe8, 0xdb, 0xdf, 0x29, 0xdb, 0xec, 0xdc, 0xbe];
pub const GUARD_CANCEL_BY_VERSION: [u8; 8] = [0xfa, 0xd3, 0x14, 0xea, 0xd2, 0xe6, 0x55, 0xc4];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct GuardClaimHeadV1 {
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
pub struct GuardStepV1 {
    /// The version accounts of the step's interface and implementation.
    pub versions: IntentVersions,
    pub interface: DocumentIdV1,
    pub implementation: DocumentIdV1,
}

const _: () = {
    use core::mem::size_of;

    assert!(size_of::<GuardClaimHeadV1>() == 144);

    assert!(size_of::<GuardStepV1>() == 204);
};

fn parse_head<'a>(
    cursor: &mut ByteCursor<'a, SpecError>,
    discriminator: [u8; 8],
) -> Result<&'a GuardClaimHeadV1, SpecError> {
    if cursor.take(8)? != discriminator {
        return Err(SpecError::WrongKind);
    }

    let head: &GuardClaimHeadV1 = cursor.fixed()?;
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
    head: &'a GuardClaimHeadV1,
    steps: &'a [GuardStepV1],
    step_args: &'a [u8],
}

impl<'a> BeforeClaim<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let head = parse_head(&mut cursor, GUARD_BEFORE_V1)?;
        let steps = cursor.entries(usize::from(head.step_count))?;
        let step_args = cursor.rest();
        let mut args = StepArgs { cursor: ByteCursor::new(step_args, SpecError::Truncated) };
        for _ in steps {
            args.next_args()?;
        }

        args.cursor.finish()?;

        Ok(Self { head, steps, step_args })
    }

    pub fn head(&self) -> &'a GuardClaimHeadV1 {
        self.head
    }

    /// Each step with its `StepArgs` bytes, in step order.
    pub fn steps(&self) -> impl Iterator<Item = ClaimedStep<'a>> {
        let args = StepArgs { cursor: ByteCursor::new(self.step_args, SpecError::Truncated) };

        self.steps.iter().zip(args).map(|(documents, args)| ClaimedStep { documents, args })
    }
}

/// A step of a before claim.
#[derive(Clone, Copy, Debug)]
pub struct ClaimedStep<'a> {
    pub documents: &'a GuardStepV1,
    /// The step's `StepArgs` in borsh, as `execute` received them.
    pub args: &'a [u8],
}

impl<'a> ClaimedStep<'a> {
    /// The action that a schedule must state for this step, or `None` for a step that reads an
    /// earlier step. Such a step's intent holds a zero for each chained amount, so no schedule names it.
    pub fn stated_action(&self) -> Result<Option<Versioned<'a>>, SpecError> {
        let step = StepView::read(&mut ByteCursor::new(self.args, SpecError::Truncated))?;
        let versions = self.documents.versions;

        Ok(step.chained.is_none_or(<[_]>::is_empty).then_some(Versioned { versions, bytes: step.intent }))
    }
}

struct StepArgs<'a> {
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
    head: &'a GuardClaimHeadV1,
}

impl<'a> AfterClaim<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let head = parse_head(&mut cursor, GUARD_AFTER_V1)?;
        cursor.finish()?;

        Ok(Self { head })
    }

    pub fn head(&self) -> &'a GuardClaimHeadV1 {
        self.head
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::bytes_of;
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::invocation::execute_args::{AccountCount, ChainedInputV1};
    use crate::wire::Index;

    fn head(step_count: u8, relay_fee: u64) -> GuardClaimHeadV1 {
        GuardClaimHeadV1 {
            version: GUARD_CLAIM_VERSION,
            step_count,
            tracked_count: 2,
            tail_count: 1,
            relay_fee: PodU64::new(relay_fee),
            principal: Address([1; 32]),
            scope: Address([2; 32]),
            bundle_hash: [3; 32],
            tracked_hash: [4; 32],
            ..GuardClaimHeadV1::zeroed()
        }
    }

    fn step(seed: u8) -> GuardStepV1 {
        let id = |byte| DocumentIdV1 { publisher: Address([byte; 32]), name_hash: [byte; 32], ..Default::default() };

        let versions = IntentVersions { interface: Address([seed; 32]), implementation: Address([seed ^ 0x80; 32]) };

        GuardStepV1 { versions, interface: id(seed), implementation: id(seed.wrapping_add(1)) }
    }

    fn before_bytes(head: &GuardClaimHeadV1, steps: &[GuardStepV1], args: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = [GUARD_BEFORE_V1.as_slice(), bytes_of(head)].concat();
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
            [("global:guard_before_v1", GUARD_BEFORE_V1), ("global:guard_after_v1", GUARD_AFTER_V1)]
        {
            assert_eq!(Sha256::digest(name).get(..8), Some(discriminator.as_slice()));
        }
    }

    #[test]
    fn the_executor_seed_and_the_head_bytes_are_pinned() {
        assert_eq!(EXECUTOR_SEED, b"executor");
        assert_eq!(executor_seeds(&Address([7; 32])), [b"executor".as_slice(), &[7; 32]]);

        let bytes = bytes_of(&head(1, 0x0102)).to_vec();
        assert_eq!(bytes.get(..12), Some(&[1, 1, 2, 1, 0, 0, 0, 0, 2, 1, 0, 0][..]));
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
        assert_eq!(bytes.get(32..64), Some(&[0x89; 32][..]));
        assert_eq!(bytes.get(64..96), Some(&[9; 32][..]));
        assert_eq!(bytes.get(134..166), Some(&[10; 32][..]));
    }

    fn step_args(intent: &[u8], chained: Option<&[ChainedInputV1]>) -> Vec<u8> {
        let view = StepView {
            intent,
            outputs: &[],
            builder_stated: &[],
            rent_cap: 0,
            accounts: &[],
            chain_len: AccountCount::new(0),
            supplied: &[],
            nested_calls: &[],
            builder_program_data: AccountCount::new(0),
            chained,
        };
        let mut bytes = Vec::new();
        view.write(&mut bytes).unwrap();

        bytes
    }

    /// The guard compares a schedule's action with this value, so a step that reads an earlier step
    /// states none: its intent holds a zero in place of each chained amount.
    #[test]
    fn a_step_states_its_versions_and_intent_unless_it_reads_an_earlier_step() {
        let ids = step(4);
        let chained = [ChainedInputV1 { input: Index::new(0), step: Index::new(0), output: Index::new(0) }];
        let stated =
            |args: &[u8]| ClaimedStep { documents: &ids, args }.stated_action().unwrap().map(|action| action.to_vec());
        let expected = Versioned { versions: ids.versions, bytes: b"intent" }.to_vec();

        let plain = step_args(b"intent", None);
        assert_eq!(stated(&plain), Some(expected.clone()));
        assert_eq!(stated(&step_args(b"intent", Some(&[]))), Some(expected));
        assert_eq!(stated(&step_args(b"intent", Some(&chained))), None);
        assert!(ClaimedStep { documents: &ids, args: &plain[..3] }.stated_action().is_err());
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
        version[8] = GUARD_CLAIM_VERSION + 1;
        assert_eq!(BeforeClaim::parse(&version).err(), Some(SpecError::UnsupportedVersion));
        let after = [GUARD_AFTER_V1.as_slice(), &valid[8..]].concat();
        assert_eq!(BeforeClaim::parse(&after).err(), Some(SpecError::WrongKind));
        let extra = [valid.as_slice(), &[0]].concat();
        assert_eq!(BeforeClaim::parse(&extra).err(), Some(SpecError::LengthMismatch));
    }

    #[test]
    fn an_after_claim_is_its_head_alone() {
        let bytes = [GUARD_AFTER_V1.as_slice(), bytes_of(&head(2, 7))].concat();

        assert_eq!(AfterClaim::parse(&bytes).map(|claim| *claim.head()), Ok(head(2, 7)));
        assert_eq!(AfterClaim::parse(&[bytes.as_slice(), &[0]].concat()).err(), Some(SpecError::LengthMismatch));
    }

    proptest! {
        #[test]
        fn before_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = BeforeClaim::parse(&bytes);
            let _ = BeforeClaim::parse(&[GUARD_BEFORE_V1.as_slice(), &bytes].concat());
        }

        #[test]
        fn after_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = AfterClaim::parse(&bytes);
            let _ = AfterClaim::parse(&[GUARD_AFTER_V1.as_slice(), &bytes].concat());
        }

        #[test]
        fn a_before_claim_round_trips(
            pairs in proptest::collection::vec((any::<u8>(), proptest::collection::vec(any::<u8>(), 0..40)), 0..5),
            relay_fee in any::<u64>(),
        ) {
            let steps: Vec<GuardStepV1> = pairs.iter().map(|(seed, _)| step(*seed)).collect();
            let args: Vec<Vec<u8>> = pairs.into_iter().map(|(_, args)| args).collect();
            let head = head(u8::try_from(steps.len()).unwrap(), relay_fee);
            let bytes = before_bytes(&head, &steps, &args);
            let claim = BeforeClaim::parse(&bytes).unwrap();

            prop_assert_eq!(claim.head(), &head);
            prop_assert!(claim.steps().map(|step| *step.documents).eq(steps.iter().copied()));
            prop_assert!(claim.steps().map(|step| step.args).eq(args.iter().map(Vec::as_slice)));
        }
    }
}
