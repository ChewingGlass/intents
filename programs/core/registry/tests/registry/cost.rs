//! The heap and the compute units that a transaction needs, measured in LiteSVM.
//!
//! A transaction asks for a heap frame that is a multiple of 1 KiB from 32 KiB to 256 KiB. The check
//! is `(MIN_HEAP_FRAME_BYTES..=MAX_HEAP_FRAME_BYTES).contains(&bytes) && bytes.is_multiple_of(1024)`
//! in `solana-compute-budget-instruction`. So the frame search uses a step of 1 KiB. The peak heap
//! search sets the heap of the whole run, which can be smaller than the smallest frame.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "the searches add and halve sizes between 1 KiB and 256 KiB"
)]

use anchor_lang::solana_program::instruction::Instruction;
use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Keypair;
use intents_message::solana_address;
use intents_planner::{Plan, COMPUTE_BUDGET_PROGRAM};
use solana_compute_budget::compute_budget::ComputeBudget;

use crate::svm::{send, send_plan, Failure};

const KIB: u32 = 1024;
const SMALLEST_FRAME_KIB: u32 = 32;
const LARGEST_FRAME_KIB: u32 = 256;
const RUN_COMPUTE_UNIT_LIMIT: u64 = 1_400_000;
const REQUEST_HEAP_FRAME: u8 = 1;

/// What a transaction needs. `heap_kib` is the smallest heap in which it lands, in KiB. `frame_kib` is
/// the smallest frame that the runtime lets it request, which is 32 KiB at the least. `requested_kib`
/// is the frame that the transaction requests, and 32 KiB when it requests none.
#[derive(Clone, Copy, Debug)]
pub struct Cost {
    pub heap_kib: u32,
    pub frame_kib: u32,
    pub requested_kib: u32,
    pub compute_units: u64,
}

/// The cost of `plan`, sent as it is on `svm`. The units are those of the plan's own heap frame.
pub fn plan_cost(svm: &LiteSVM, plan: &Plan, signers: &[&Keypair]) -> Result<Cost, Failure> {
    let own_frame = plan.transaction.budget.heap_size;

    measured(svm, own_frame, |svm, heap_size| {
        let mut limited = plan.clone();
        limited.transaction.budget.heap_size = heap_size;

        send_plan(svm, &limited, signers)
    })
}

/// The cost of `instructions`, sent as they are on `svm`. The units are those of the heap frame that
/// the list requests, or of the default frame of 32 KiB when it requests none.
pub fn instructions_cost(svm: &LiteSVM, instructions: &[Instruction], signers: &[&Keypair]) -> Result<Cost, Failure> {
    let own_frame = instructions.iter().find_map(requested_heap).unwrap_or(SMALLEST_FRAME_KIB * KIB);

    framed_cost(svm, signers, own_frame, |heap_size| Ok(with_heap(instructions, heap_size)))
}

/// The cost of the transaction that `build` makes for a heap frame, sent on `svm`. A transaction that
/// binds its own heap request, such as a Vector transaction, builds again for each frame. The units
/// are those of `own_frame`, which is the frame that the transaction really uses.
pub fn framed_cost(
    svm: &LiteSVM,
    signers: &[&Keypair],
    own_frame: u32,
    build: impl Fn(u32) -> Result<Vec<Instruction>, Failure>,
) -> Result<Cost, Failure> {
    measured(svm, own_frame, |svm, heap_size| send(svm, &build(heap_size)?, signers))
}

/// Runs the transaction that `send_with` sends for a frame on a copy of `svm`: in each frame from the
/// smallest to the largest, and in each heap from 1 KiB, for which the copy ignores the request.
fn measured(
    svm: &LiteSVM,
    own_frame: u32,
    send_with: impl Fn(&mut LiteSVM, u32) -> Result<TransactionMetadata, Failure>,
) -> Result<Cost, Failure> {
    let in_frame = |frame_kib: u32| send_with(&mut svm.clone(), frame_kib * KIB);
    let with_heap = |heap_kib: u32| {
        let mut limited = svm.clone().with_compute_budget(ComputeBudget {
            compute_unit_limit: RUN_COMPUTE_UNIT_LIMIT,
            heap_size: heap_kib * KIB,
            ..ComputeBudget::new_with_defaults(true)
        });

        send_with(&mut limited, own_frame)
    };

    let frame_kib = smallest_kib(SMALLEST_FRAME_KIB, LARGEST_FRAME_KIB, &in_frame)?;
    let heap_kib = smallest_kib(1, LARGEST_FRAME_KIB, &with_heap)?;
    let sent = send_with(&mut svm.clone(), own_frame)?;

    Ok(Cost { heap_kib, frame_kib, requested_kib: own_frame / KIB, compute_units: sent.compute_units_consumed })
}

/// The smallest size from `smallest` to `largest` KiB for which `landing` succeeds. A transaction that
/// lands in a size lands in each larger one, so the search halves the range.
fn smallest_kib(
    smallest: u32,
    largest: u32,
    landing: &impl Fn(u32) -> Result<TransactionMetadata, Failure>,
) -> Result<u32, Failure> {
    landing(largest)?;

    let (mut below, mut lands) = (smallest - 1, largest);
    while lands - below > 1 {
        let middle = below + (lands - below) / 2;
        match landing(middle) {
            Ok(_) => lands = middle,
            Err(_) => below = middle,
        }
    }

    Ok(lands)
}

fn heap_request(heap_size: u32) -> Instruction {
    Instruction {
        program_id: solana_address(COMPUTE_BUDGET_PROGRAM),
        accounts: Vec::new(),
        data: [&[REQUEST_HEAP_FRAME][..], &heap_size.to_le_bytes()].concat(),
    }
}

/// The frame that `instruction` requests, when it is a request for a heap frame.
fn requested_heap(instruction: &Instruction) -> Option<u32> {
    let is_request = instruction.program_id == solana_address(COMPUTE_BUDGET_PROGRAM)
        && instruction.data.first() == Some(&REQUEST_HEAP_FRAME);
    let bytes = instruction.data.get(1..5)?.try_into().ok()?;

    is_request.then(|| u32::from_le_bytes(bytes))
}

/// `instructions` with the heap frame `heap_size`. A request that the list holds keeps its place, so
/// that the positions of the other instructions stay. A list without one gets a request at the front,
/// unless the frame is the default.
fn with_heap(instructions: &[Instruction], heap_size: u32) -> Vec<Instruction> {
    if instructions.iter().any(|instruction| requested_heap(instruction).is_some()) {
        return instructions
            .iter()
            .map(|instruction| match requested_heap(instruction) {
                Some(_) => heap_request(heap_size),
                None => instruction.clone(),
            })
            .collect();
    }

    let request = (heap_size > SMALLEST_FRAME_KIB * KIB).then(|| heap_request(heap_size));

    request.into_iter().chain(instructions.iter().cloned()).collect()
}
