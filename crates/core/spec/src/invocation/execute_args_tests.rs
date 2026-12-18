extern crate std;

use proptest::prelude::*;
use std::vec::Vec;

use super::*;
use crate::EXECUTE;

const NO_NESTED: &[u8] = &[0, 0, 0, 0, 0];

fn step<'a>(fields: &'a [Vec<u8>; 6], rent_cap: u64, chain_len: u8) -> StepView<'a> {
    let [intent, outputs, bumps, builder_bumps, accounts, supplied] = fields;

    StepView {
        intent,
        outputs,
        bumps,
        builder_bumps,
        rent_cap,
        accounts,
        chain_len: AccountCount::new(chain_len),
        supplied,
        nested: NO_NESTED,
    }
}

#[test]
fn the_tail_fields_follow_the_steps_in_order() {
    let fields = [b"i".to_vec(), Vec::new(), Vec::new(), Vec::new(), std::vec![3, 4], Vec::new()];
    let entries = [PodU16::new(9)];
    let writer = ExecuteArgsWriter {
        steps: std::vec![step(&fields, 7, 1)],
        expires_at: 0x0102,
        issued_at: 0x0304,
        principal: Some(AccountSlot::new(5)),
        relay_fee: Some(6),
        guards: std::vec![GuardView { counter: AccountSlot::new(8), tail: &[1, 2] }],
        labels: Some(LabelHintsView { book: Address([7; 32]), entries: &entries }),
    };
    let data = writer.instruction_data().unwrap();
    let steps_end = 8 + 4 + (4 + 1) + 3 * 4 + 8 + (4 + 2) + 1 + 4 + NO_NESTED.len();
    let tail = &data[steps_end..];

    assert_eq!(&data[..8], &EXECUTE);
    assert_eq!(&tail[..16], &[2, 1, 0, 0, 0, 0, 0, 0, 4, 3, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&tail[16..28], &[1, 5, 1, 6, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(&tail[28..39], &[0, 0, 0, 8, 2, 0, 0, 0, 1, 2, 1]);
    assert_eq!(&tail[39 + 32..], &[1, 0, 0, 0, 9, 0]);

    let view = ExecuteArgsView::parse(&data[8..]).unwrap();
    assert_eq!(view.steps().collect::<Result<Vec<_>, _>>().unwrap(), writer.steps);
    let nested = view.steps().next().map(|step| step.and_then(|step| step.nested()));
    assert_eq!(nested.map(|nested| nested.and_then(|nested| nested.accounts())), Some(Ok(0)));
    assert_eq!(ExecuteArgsView::parse(&[&data[8..], &[0]].concat()), Err(SpecError::LengthMismatch));
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(any::<u8>(), 0..12)
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..160)) {
        if let Ok(view) = ExecuteArgsView::parse(&data) {
            view.steps().for_each(|step| drop(step.map(|step| step.nested())));
            view.guards().for_each(drop);
        }
    }

    #[test]
    fn written_args_read_back(
        steps in proptest::collection::vec((proptest::array::uniform6(bytes()), any::<u64>(), any::<u8>()), 0..3),
        times in any::<[u64; 2]>(),
        principal in proptest::option::of(any::<u8>()),
        relay_fee in proptest::option::of(any::<u64>()),
        guards in proptest::collection::vec((any::<u8>(), bytes()), 0..4),
        labels in proptest::option::of((any::<[u8; 32]>(), proptest::collection::vec(any::<u16>(), 0..4))),
    ) {
        let entries: Vec<PodU16> = labels.iter().flat_map(|(_, entries)| entries).copied().map(PodU16::new).collect();
        let writer = ExecuteArgsWriter {
            steps: steps.iter().map(|(fields, rent_cap, chain_len)| step(fields, *rent_cap, *chain_len)).collect(),
            expires_at: times[0],
            issued_at: times[1],
            principal: principal.map(AccountSlot::new),
            relay_fee,
            guards: guards.iter().map(|(counter, tail)| GuardView { counter: AccountSlot::new(*counter), tail }).collect(),
            labels: labels.as_ref().map(|(book, _)| LabelHintsView { book: Address(*book), entries: &entries }),
        };
        let data = writer.instruction_data().unwrap();
        let view = ExecuteArgsView::parse(&data[8..]).unwrap();

        prop_assert_eq!(view.steps().collect::<Result<Vec<_>, _>>().unwrap(), writer.steps.clone());
        prop_assert_eq!(view.guards().collect::<Result<Vec<_>, _>>().unwrap(), writer.guards.clone());
        prop_assert_eq!([view.expires_at, view.issued_at], times);
        prop_assert_eq!(view.principal, writer.principal);
        prop_assert_eq!(view.relay_fee, relay_fee);
        prop_assert_eq!(view.labels, writer.labels);
    }
}
