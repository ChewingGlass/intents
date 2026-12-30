extern crate std;

use proptest::prelude::*;
use std::vec::Vec;

use super::*;
use crate::invocation::execute_args::{
    AccountCount, AccountSlot, ChainedInputV1, ExecuteArgsView, GuardView, LabelHintsView,
};
use crate::{AccountRole, Address, Index};

fn step<'a>() -> StepView<'a> {
    StepView {
        intent: b"intent",
        outputs: &[],
        builder_stated: &[],
        rent_cap: 7,
        accounts: &[1],
        chain_len: AccountCount::default(),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::default(),
        chained: None,
    }
}

fn args<'a>() -> ExecuteArgsView<'a> {
    ExecuteArgsView {
        steps: std::vec![step()],
        expires_at: 30,
        issued_at: 0,
        principal: None,
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    }
}

fn stored(args: &ExecuteArgsView<'_>) -> Result<(), SpecError> {
    StoredExecute::parse(&args.instruction_data().unwrap()).map(drop)
}

#[test]
fn a_stored_execute_states_one_step_and_nothing_else() {
    let data = args().instruction_data().unwrap();
    let read = StoredExecute::parse(&data).unwrap();

    assert_eq!((read.step(), read.expires_at()), (&step(), 30));
    assert_eq!(StoredExecute::parse(&data[1..]), Err(SpecError::WrongKind));
    assert_eq!(StoredExecute::parse(&[data.as_slice(), &[0]].concat()), Err(SpecError::LengthMismatch));

    let chained = [ChainedInputV1 { input: Index::new(0), step: Index::new(0), output: Index::new(0) }];
    let refused = [
        ExecuteArgsView { steps: Vec::new(), ..args() },
        ExecuteArgsView { steps: std::vec![step(), step()], ..args() },
        ExecuteArgsView { steps: std::vec![StepView { nested_calls: &[1], ..step() }], ..args() },
        ExecuteArgsView { steps: std::vec![StepView { supplied: &[1], ..step() }], ..args() },
        ExecuteArgsView { steps: std::vec![StepView { chained: Some(&chained), ..step() }], ..args() },
        ExecuteArgsView { issued_at: 1, ..args() },
        ExecuteArgsView { principal: Some(AccountSlot::new(0)), ..args() },
        ExecuteArgsView { relay_fee: Some(0), ..args() },
        ExecuteArgsView { guards: std::vec![GuardView { counter: AccountSlot::new(0), tail: &[] }], ..args() },
        ExecuteArgsView { labels: Some(LabelHintsView { book: Address([7; 32]), entries: &[] }), ..args() },
    ];

    for args in refused {
        assert_eq!(stored(&args), Err(SpecError::BadRecipe), "{args:?}");
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..160)) {
        let _ = NestedCallView::parse(&bytes);
        let _ = NestedCallView::list(&bytes);
        let _ = StoredExecute::parse(&[&EXECUTE[..], &bytes].concat());
    }

    #[test]
    fn a_written_call_reads_back(
        data in proptest::collection::vec(any::<u8>(), 0..40),
        addresses in proptest::collection::vec(any::<[u8; 32]>(), 0..4),
    ) {
        let accounts: Vec<_> = addresses
            .into_iter()
            .map(|address| AccountMetaV1 { address: Address(address), role: AccountRole::Writable.into() })
            .collect();
        let call = NestedCallView { data: &data, accounts: &accounts };
        let bytes = call.bytes().unwrap();

        prop_assert_eq!(NestedCallView::parse(&bytes), Ok(call));
        prop_assert_eq!(NestedCallView::list(&bytes), Ok(std::vec![call]));

        let repeated = bytes.repeat(3);
        prop_assert_eq!(NestedCallView::list(&repeated), Ok(std::vec![call; 3]));
        prop_assert_eq!(NestedCalls::parse(&repeated).map(|calls| calls.len()), Ok(3));

        let longer = [bytes.as_slice(), &[0]].concat();
        prop_assert_eq!(NestedCallView::parse(&longer), Err(SpecError::LengthMismatch));
        prop_assert_eq!(NestedCallView::list(&longer), Err(SpecError::Truncated));
    }
}

#[test]
fn the_version_indexes_follow_the_fixed_accounts() {
    let named = ExecuteArgsView { steps: std::vec![StepView { accounts: &[4, 5, 6, 7, 8], ..step() }], ..args() };
    let data = named.instruction_data().unwrap();

    assert_eq!(StoredExecute::parse(&data).unwrap().version_indexes(), Some([9, 10]));
    assert_eq!(StoredExecute::parse(&args().instruction_data().unwrap()).unwrap().version_indexes(), None);
}

#[test]
fn a_call_of_an_intent_alone_states_nothing_else() {
    let data = StoredExecute::of_intent(b"intent").unwrap();
    let bare = StoredExecute::parse(&data).unwrap();
    assert!(bare.states_only_its_intent());
    assert_eq!(bare.step().intent, b"intent");

    let with_outputs = ExecuteArgsView { steps: std::vec![StepView { outputs: &[1], ..step() }], ..args() };
    let stored = with_outputs.instruction_data().unwrap();
    assert!(!StoredExecute::parse(&stored).unwrap().states_only_its_intent());
    let expiring = ExecuteArgsView { expires_at: 5, ..args() }.instruction_data().unwrap();
    assert!(!StoredExecute::parse(&expiring).unwrap().states_only_its_intent());
}
