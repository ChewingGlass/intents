extern crate std;

use proptest::prelude::*;
use std::vec::Vec;

use super::*;
use crate::{Index, EXECUTE};

fn step<'a>(
    fields: &'a [Vec<u8>; 5],
    rent_cap: u64,
    chain_len: u8,
    chained: Option<&'a [ChainedInputV1]>,
) -> StepView<'a> {
    let [intent, outputs, builder_stated, accounts, supplied] = fields;

    StepView {
        intent,
        outputs,
        builder_stated,
        rent_cap,
        accounts,
        chain_len: AccountCount::new(chain_len),
        supplied,
        nested_calls: &[],
        builder_program_data: AccountCount::default(),
        chained,
    }
}

fn chained([input, step, output]: [u8; 3]) -> ChainedInputV1 {
    ChainedInputV1 { input: Index::new(input), step: Index::new(step), output: Index::new(output) }
}

#[test]
fn the_tail_fields_follow_the_steps_in_order() {
    let fields = [b"i".to_vec(), Vec::new(), Vec::new(), std::vec![3, 4], Vec::new()];
    let entries = [PodU16::new(9)];
    let chain = [chained([3, 0, 1])];
    let args = ExecuteArgsView {
        steps: std::vec![step(&fields, 7, 1, Some(&chain))],
        expires_at: 0x0102,
        issued_at: 0x0304,
        principal: Some(AccountSlot::new(5)),
        relay_fee: Some(6),
        guards: std::vec![GuardView { counter: AccountSlot::new(8), tail: &[1, 2] }],
        labels: Some(LabelHintsView { book: Address([7; 32]), entries: &entries }),
    };
    let data = args.instruction_data().unwrap();
    let steps_end = 8 + 4 + (4 + 1) + 2 * 4 + 8 + (4 + 2) + 1 + 4 + (4 + 1) + (1 + 4 + 3);
    let tail = &data[steps_end..];

    assert_eq!(&data[..8], &EXECUTE);
    assert_eq!(&data[steps_end - 8..steps_end], &[1, 1, 0, 0, 0, 3, 0, 1]);
    assert_eq!(&tail[..16], &[2, 1, 0, 0, 0, 0, 0, 0, 4, 3, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&tail[16..28], &[1, 5, 1, 6, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(&tail[28..39], &[0, 0, 0, 8, 2, 0, 0, 0, 1, 2, 1]);
    assert_eq!(&tail[39 + 32..], &[1, 0, 0, 0, 9, 0]);

    assert_eq!(ExecuteArgsView::parse(&data[8..]), Ok(args));
    assert_eq!(ExecuteArgsView::parse(&[&data[8..], &[0]].concat()), Err(SpecError::LengthMismatch));
}

/// A send's `execute`: one static step that states no build, a principal, and nothing else. A change
/// of these bytes is a change of the wire of `execute`.
#[test]
fn a_send_keeps_its_bytes() {
    let fields = [std::vec![9, 9, 9], Vec::new(), Vec::new(), std::vec![1, 2, 3, 4, 5, 6, 7], Vec::new()];
    let args = ExecuteArgsView {
        steps: std::vec![step(&fields, 0, 3, None)],
        expires_at: 1_798_000_060,
        issued_at: 1_798_000_000,
        principal: Some(AccountSlot::new(5)),
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    };
    let data = args.instruction_data().unwrap();
    let hex: std::string::String = data.iter().map(|byte| std::format!("{byte:02x}")).collect();

    assert_eq!(
        hex,
        "82ddf29a0dc1bd1d0100000003000000090909000000000000000000000000000000000700000001020304050607\
         0300000000000000000000bc4d2b6b00000000804d2b6b000000000105000000000000"
    );
    assert_eq!(ExecuteArgsView::parse(&data[8..]), Ok(args));
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(any::<u8>(), 0..12)
}

fn chains() -> impl Strategy<Value = Option<Vec<ChainedInputV1>>> {
    proptest::option::of(proptest::collection::vec(any::<[u8; 3]>().prop_map(chained), 0..4))
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..160)) {
        let _ = ExecuteArgsView::parse(&data);
    }

    #[test]
    fn written_args_read_back(
        steps in proptest::collection::vec((proptest::array::uniform5(bytes()), any::<u64>(), any::<u8>(), chains()), 0..3),
        times in any::<[u64; 2]>(),
        principal in proptest::option::of(any::<u8>()),
        relay_fee in proptest::option::of(any::<u64>()),
        guards in proptest::collection::vec((any::<u8>(), bytes()), 0..4),
        labels in proptest::option::of((any::<[u8; 32]>(), proptest::collection::vec(any::<u16>(), 0..4))),
    ) {
        let entries: Vec<PodU16> = labels.iter().flat_map(|(_, entries)| entries).copied().map(PodU16::new).collect();
        let args = ExecuteArgsView {
            steps: steps.iter().map(|(fields, rent_cap, chain_len, chained)| step(fields, *rent_cap, *chain_len, chained.as_deref())).collect(),
            expires_at: times[0],
            issued_at: times[1],
            principal: principal.map(AccountSlot::new),
            relay_fee,
            guards: guards.iter().map(|(counter, tail)| GuardView { counter: AccountSlot::new(*counter), tail }).collect(),
            labels: labels.as_ref().map(|(book, _)| LabelHintsView { book: Address(*book), entries: &entries }),
        };
        let data = args.instruction_data().unwrap();

        prop_assert_eq!(ExecuteArgsView::parse(&data[8..]), Ok(args));
    }
}
