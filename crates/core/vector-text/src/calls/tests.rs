extern crate std;

use alloc::vec;
use alloc::vec::Vec;
use std::format;

use intents_spec::builder::IndexedInstructions;
use proptest::prelude::*;

use super::*;
use crate::transaction::{Transaction, INSTRUCTIONS_SYSVAR};
use crate::vector::{CLOSE, PASSTHROUGH, WITHDRAW};

/// The `IndexedInstructions` that each kind of calls holds.
fn indexed(passed: &PassedCalls) -> &[u8] {
    match passed {
        PassedCalls::Execute(call) => call.indexed(),
        PassedCalls::NotOneExecute { indexed } | PassedCalls::Direct { indexed, .. } => indexed,
    }
}

/// The authority and the close flag of a direct op, or `None` for calls that `check_render` reads.
#[derive(Debug, PartialEq, Eq)]
struct DirectOp {
    authority: Address,
    closes_vector: bool,
}

fn direct_op(passed: &PassedCalls) -> Option<DirectOp> {
    match passed {
        PassedCalls::Direct { authority, closes_vector, .. } => {
            Some(DirectOp { authority: *authority, closes_vector: *closes_vector })
        }
        PassedCalls::Execute(_) | PassedCalls::NotOneExecute { .. } => None,
    }
}

const VECTOR_PROGRAM: Address = Address::new_from_array([9; 32]);
const WALLET: Address = Address::new_from_array([8; 32]);
const SYSTEM_WALLET: Address = Address::new_from_array([3; 32]);
const POOL: [Address; 5] = [
    Address::new_from_array([1; 32]),
    Address::new_from_array([2; 32]),
    SYSTEM_WALLET,
    Address::new_from_array([4; 32]),
    Address::new_from_array([5; 32]),
];

const SIGNER: u8 = 0b01;
const WRITABLE: u8 = 0b10;

/// One call of a test `Passthrough`: its program, its accounts with their flags, and its data.
struct TestCall {
    program: Address,
    accounts: Vec<(Address, u8)>,
    data: Vec<u8>,
}

/// The instructions sysvar of a transaction whose only instruction is the `Passthrough` of `calls`.
fn passthrough_sysvar(mode: u8, calls: &[TestCall], extra: &[(Address, u8)]) -> Vec<u8> {
    let head = [(INSTRUCTIONS_SYSVAR, 0), (WALLET, WRITABLE)];
    let call_metas = calls.iter().flat_map(|call| core::iter::once((call.program, 0)).chain(call.accounts.clone()));
    let metas: Vec<(Address, u8)> = head.into_iter().chain(call_metas).chain(extra.iter().copied()).collect();
    let call_bytes = calls.iter().flat_map(|call| {
        let len = u16::try_from(call.data.len()).unwrap().to_le_bytes();
        [&[u8::try_from(call.accounts.len()).unwrap()][..], &len, &call.data].concat()
    });
    let data: Vec<u8> =
        [PASSTHROUGH, 1, mode, u8::try_from(calls.len()).unwrap()].into_iter().chain(call_bytes).collect();

    let meta_bytes = metas.iter().flat_map(|(key, flags)| [&[*flags][..], key.as_ref()].concat());
    let instruction = [
        &u16::try_from(metas.len()).unwrap().to_le_bytes()[..],
        &meta_bytes.collect::<Vec<_>>(),
        VECTOR_PROGRAM.as_ref(),
        &u16::try_from(data.len()).unwrap().to_le_bytes(),
        &data,
    ]
    .concat();

    [&1u16.to_le_bytes()[..], &4u16.to_le_bytes(), &instruction, &0u16.to_le_bytes()].concat()
}

fn extract(sysvar: &[u8], lane_book: Option<Address>, tail: &[&Address]) -> Result<PassedCalls, ProgramError> {
    let operation = Transaction::read(sysvar)?.at(0)?;
    let wallet = WalletAddresses { vector: &WALLET, system: &SYSTEM_WALLET, lane_book };

    PassedCalls::of_operation(&operation, &wallet, tail)
}

fn call(program: Address, accounts: &[(Address, u8)], data: &[u8]) -> TestCall {
    TestCall { program, accounts: accounts.to_vec(), data: data.to_vec() }
}

fn tail_with(extra: &[Address]) -> Vec<&Address> {
    POOL.iter().chain([&WALLET, &VECTOR_PROGRAM, &REGISTRY]).chain(extra).collect()
}

proptest! {
    #[test]
    fn each_valid_call_list_extracts_the_passthrough_roles(
        calls in proptest::collection::vec(
            (0usize..5, proptest::collection::vec((0usize..5, 0u8..4), 0..4), proptest::collection::vec(any::<u8>(), 0..8)),
            1..4,
        )
    ) {
        let calls: Vec<TestCall> = calls
            .into_iter()
            .map(|(program, accounts, data)| TestCall {
                program: POOL[program],
                accounts: accounts.into_iter().map(|(key, flags)| (POOL[key], flags)).collect(),
                data,
            })
            .collect();
        let sysvar = passthrough_sysvar(1, &calls, &[]);
        let tail: Vec<&Address> = POOL.iter().rev().chain(POOL.iter()).collect();

        let passed = extract(&sysvar, None, &tail).unwrap();
        let written: Vec<_> = IndexedInstructions::parse(indexed(&passed)).unwrap().map(Result::unwrap).collect();
        let operation = Transaction::read(&sysvar).unwrap().at(0).unwrap();
        prop_assert!(indexed(&passed).len() <= indexed_len_bound(&operation));

        prop_assert_eq!(direct_op(&passed), Some(DirectOp { authority: SYSTEM_WALLET, closes_vector: false }));
        prop_assert_eq!(written.len(), calls.len());
        for (written, expected) in written.iter().zip(&calls) {
            prop_assert_eq!(tail[written.program.position()], &expected.program);
            prop_assert_eq!(written.data, &expected.data[..]);
            prop_assert_eq!(written.accounts.len(), expected.accounts.len());

            for (meta, (key, flags)) in written.accounts.iter().zip(&expected.accounts) {
                let role = AccountRole::new(flags & WRITABLE != 0, flags & SIGNER != 0 || *key == SYSTEM_WALLET);

                prop_assert_eq!(tail[meta.account.position()], key);
                prop_assert!(meta.account.position() < POOL.len(), "the first tail account with the address");
                prop_assert_eq!(meta.role().unwrap(), role);
            }
        }
    }
}

#[test]
fn a_call_account_outside_the_tail_fails() {
    let outside = Address::new_from_array([7; 32]);
    let sysvar = passthrough_sysvar(1, &[call(POOL[0], &[(outside, 0)], &[])], &[]);

    assert_eq!(extract(&sysvar, None, &tail_with(&[])).err(), Some(ProgramError::NotEnoughAccountKeys));
    assert!(extract(&sysvar, None, &tail_with(&[outside])).is_ok());
}

#[test]
fn the_calls_use_every_passthrough_account() {
    let sysvar = passthrough_sysvar(1, &[call(POOL[0], &[], &[])], &[(POOL[1], 0)]);

    assert_eq!(extract(&sysvar, None, &tail_with(&[])).err(), Some(ProgramError::InvalidInstructionData));
}

/// Only one call, the registry's `execute`, is an [`ExecuteCall`]. It holds the calls as written.
#[test]
fn only_one_registry_execute_is_an_execute_call() {
    let execute = || call(REGISTRY, &[(POOL[0], WRITABLE)], &[&EXECUTE[..], &[1]].concat());
    let tail = tail_with(&[]);
    let sysvar = passthrough_sysvar(1, &[execute()], &[]);
    let passed = extract(&sysvar, None, &tail).unwrap();
    let PassedCalls::Execute(call_of) = &passed else { panic!("{passed:?}") };
    let written: Vec<_> = IndexedInstructions::parse(call_of.indexed()).unwrap().map(Result::unwrap).collect();
    assert_eq!(written.len(), 1);
    assert_eq!(tail[written[0].program.position()], &REGISTRY);
    assert_eq!(written[0].data, &execute().data[..]);
    assert_eq!(tail[written[0].accounts[0].account.position()], &POOL[0]);

    let not_one_execute = [
        vec![call(REGISTRY, &[], &[1])],
        vec![call(REGISTRY, &[], &EXECUTE[..7])],
        vec![execute(), execute()],
        vec![execute(), call(POOL[0], &[], &[])],
    ];
    for calls in not_one_execute {
        let passed = extract(&passthrough_sysvar(1, &calls, &[]), None, &tail).unwrap();
        assert!(matches!(passed, PassedCalls::NotOneExecute { .. }), "{passed:?}");
    }

    let other_first = extract(&passthrough_sysvar(1, &[call(POOL[0], &[], &[]), execute()], &[]), None, &tail);
    assert!(other_first.is_ok_and(|passed| direct_op(&passed).is_some()));
}

#[test]
fn a_vector_mode_call_is_a_wallet_instruction_of_vector() {
    let withdraw = call(VECTOR_PROGRAM, &[(WALLET, WRITABLE), (POOL[0], WRITABLE)], &[WITHDRAW]);
    let close = call(VECTOR_PROGRAM, &[(WALLET, WRITABLE)], &[CLOSE]);
    let tail = tail_with(&[]);
    let kind = |calls: &[TestCall], mode| {
        extract(&passthrough_sysvar(mode, calls, &[]), None, &tail).map(|passed| direct_op(&passed))
    };

    assert_eq!(kind(&[withdraw], 0), Ok(Some(DirectOp { authority: WALLET, closes_vector: false })));
    assert_eq!(kind(&[close], 0), Ok(Some(DirectOp { authority: WALLET, closes_vector: true })));

    let refused = [
        kind(&[call(VECTOR_PROGRAM, &[], &[PASSTHROUGH])], 0),
        kind(&[call(VECTOR_PROGRAM, &[], &[WITHDRAW]), call(POOL[0], &[], &[])], 0),
        kind(&[call(VECTOR_PROGRAM, &[], &[WITHDRAW])], 1),
        kind(&[call(POOL[0], &[], &[]), call(VECTOR_PROGRAM, &[], &[WITHDRAW])], 1),
        kind(&[call(POOL[0], &[], &[])], 0),
    ];

    assert!(refused.iter().all(|kind| *kind == Err(ProgramError::InvalidInstructionData)));
}

#[test]
fn a_lane_text_that_writes_the_own_book_fails() {
    let book = POOL[4];
    let tail = tail_with(&[]);
    let writes = passthrough_sysvar(1, &[call(POOL[0], &[(book, WRITABLE)], &[])], &[]);
    let reads = passthrough_sysvar(1, &[call(POOL[0], &[(book, 0)], &[])], &[]);

    assert_eq!(extract(&writes, Some(book), &tail).err(), Some(VectorTextError::LaneWritesOwnBook.into()));
    assert!(extract(&reads, Some(book), &tail).is_ok());
    assert!(extract(&writes, None, &tail).is_ok());
}

/// A seed longer than 32 bytes makes the search fail, as an exhausted bump search does.
#[test]
fn a_failed_lane_book_search_is_an_error() {
    let too_long: &[u8] = &[0; 33];

    assert_eq!(lane_book(true, &[too_long]), Err(ProgramError::InvalidSeeds));
    assert_eq!(lane_book(false, &[too_long]), Ok(None));
    assert!(lane_book(true, &[LABELS_SEED]).is_ok_and(|book| book.is_some()));
}
