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
//! each step after a `u16` length. The after data is `GUARD_AFTER_V2`, the head, then the measured
//! results in step order.

use bytemuck::{Pod, Zeroable};

use crate::wire::region::Cursor;
use crate::wire::{Checked, DocumentIdV1, GuardSteps, Index, LandedOutputs, PodU16, PodU64, Reserved};
use crate::{Address, ResultValueV1, SpecError, RESULT_VALUE_LEN};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct GuardStepV2 {
    /// The SHA-256 of the step encoding, with each chained input as a reference.
    pub digest: [u8; 32],
    pub interface: DocumentIdV1,
    pub implementation: DocumentIdV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct GuardResultV2 {
    pub step: Index<GuardSteps>,
    pub landed: Index<LandedOutputs>,
    pub reserved: Reserved<6>,
    pub value: Checked<ResultValueV1, RESULT_VALUE_LEN>,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};

    assert!(size_of::<GuardClaimHeadV2>() == 144 && align_of::<GuardClaimHeadV2>() == 1);
    assert!(offset_of!(GuardClaimHeadV2, step_count) == 1);
    assert!(offset_of!(GuardClaimHeadV2, tracked_count) == 2);
    assert!(offset_of!(GuardClaimHeadV2, tail_count) == 3);
    assert!(offset_of!(GuardClaimHeadV2, reserved) == 4);
    assert!(offset_of!(GuardClaimHeadV2, relay_fee) == 8);
    assert!(offset_of!(GuardClaimHeadV2, principal) == 16);
    assert!(offset_of!(GuardClaimHeadV2, scope) == 48);
    assert!(offset_of!(GuardClaimHeadV2, bundle_hash) == 80);
    assert!(offset_of!(GuardClaimHeadV2, tracked_hash) == 112);

    assert!(size_of::<GuardStepV2>() == 172 && align_of::<GuardStepV2>() == 1);
    assert!(offset_of!(GuardStepV2, interface) == 32);
    assert!(offset_of!(GuardStepV2, implementation) == 102);

    assert!(size_of::<GuardResultV2>() == 41 && align_of::<GuardResultV2>() == 1);
    assert!(offset_of!(GuardResultV2, landed) == 1);
    assert!(offset_of!(GuardResultV2, reserved) == 2);
    assert!(offset_of!(GuardResultV2, value) == 8);
};

fn parse_head<'a>(cursor: &mut Cursor<'a>, discriminator: [u8; 8]) -> Result<&'a GuardClaimHeadV2, SpecError> {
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
        let mut cursor = Cursor::new(data);
        let head = parse_head(&mut cursor, GUARD_BEFORE_V2)?;
        let steps = cursor.entries(usize::from(head.step_count))?;
        let step_args = cursor.rest();
        let mut args = StepArgs { cursor: Cursor::new(step_args) };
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
        StepArgs { cursor: Cursor::new(self.step_args) }
    }
}

pub struct StepArgs<'a> {
    cursor: Cursor<'a>,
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
    results: &'a [GuardResultV2],
}

impl<'a> AfterClaim<'a> {
    /// Each result names a step of the claim, in ascending order of step and then landed output.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = Cursor::new(data);
        let head = parse_head(&mut cursor, GUARD_AFTER_V2)?;
        let results: &[GuardResultV2] =
            bytemuck::try_cast_slice(cursor.rest()).map_err(|_| SpecError::LengthMismatch)?;

        for result in results {
            if u8::from(result.step) >= head.step_count {
                return Err(SpecError::BadIndex);
            }

            if !result.reserved.is_zero() {
                return Err(SpecError::NotCanonical);
            }

            result.value.get()?;
        }

        let ordered = results.windows(2).all(|pair| match pair {
            [left, right] => (left.step, left.landed) < (right.step, right.landed),
            _ => true,
        });
        if !ordered {
            return Err(SpecError::BadIndex);
        }

        Ok(Self { head, results })
    }

    pub fn head(&self) -> &'a GuardClaimHeadV2 {
        self.head
    }

    pub fn results(&self) -> &'a [GuardResultV2] {
        self.results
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

    fn result(step: u8, landed: u8, value: ResultValueV1) -> GuardResultV2 {
        GuardResultV2 {
            step: Index::new(step),
            landed: Index::new(landed),
            reserved: Reserved::ZERO,
            value: Checked::new(value),
        }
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

    fn after_bytes(head: &GuardClaimHeadV2, results: &[GuardResultV2]) -> Vec<u8> {
        let mut bytes = [GUARD_AFTER_V2.as_slice(), bytes_of(head)].concat();
        results.iter().for_each(|result| bytes.extend_from_slice(bytes_of(result)));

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
    fn the_step_and_result_bytes_are_pinned() {
        let step = step(9);
        let bytes = bytes_of(&step);
        assert_eq!(bytes.get(..32), Some(&[9; 32][..]));
        assert_eq!(bytes.get(32..64), Some(&[9; 32][..]));
        assert_eq!(bytes.get(102..134), Some(&[10; 32][..]));

        let result = result(1, 2, ResultValueV1::amount(5));
        assert_eq!(bytes_of(&result).get(..10), Some(&[1, 2, 0, 0, 0, 0, 0, 0, 2, 5][..]));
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
    fn an_after_claim_refuses_a_result_out_of_order_or_past_the_steps() {
        let amount = ResultValueV1::amount(1);
        let parse = |results: &[GuardResultV2]| AfterClaim::parse(&after_bytes(&head(2, 0), results)).err();

        assert_eq!(parse(&[result(0, 0, amount), result(1, 0, amount)]), None);
        assert_eq!(parse(&[result(1, 0, amount), result(0, 0, amount)]), Some(SpecError::BadIndex));
        assert_eq!(parse(&[result(0, 1, amount), result(0, 1, amount)]), Some(SpecError::BadIndex));
        assert_eq!(parse(&[result(2, 0, amount)]), Some(SpecError::BadIndex));

        let mut partial = after_bytes(&head(2, 0), &[result(0, 0, amount)]);
        partial.pop();
        assert_eq!(AfterClaim::parse(&partial).err(), Some(SpecError::LengthMismatch));
    }

    fn arb_value() -> impl Strategy<Value = ResultValueV1> {
        prop_oneof![
            any::<i128>().prop_map(ResultValueV1::token_balance_change),
            any::<u64>().prop_map(ResultValueV1::amount),
            any::<[u8; 32]>().prop_map(|bytes| ResultValueV1::Address(Address(bytes))),
        ]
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

        #[test]
        fn an_after_claim_round_trips(values in proptest::collection::vec(arb_value(), 0..6)) {
            let results: Vec<GuardResultV2> = values
                .iter()
                .enumerate()
                .map(|(index, value)| result(u8::try_from(index).unwrap(), 0, *value))
                .collect();
            let head = head(6, 0);
            let bytes = after_bytes(&head, &results);
            let claim = AfterClaim::parse(&bytes).unwrap();

            prop_assert_eq!(claim.head(), &head);
            prop_assert_eq!(claim.results(), results.as_slice());
            prop_assert!(claim.results().iter().zip(&values).all(|(result, value)| result.value.get() == Ok(*value)));
        }
    }
}
