extern crate std;

use proptest::prelude::*;
use std::{format, vec};

use super::*;

proptest! {
    #[test]
    fn arbitrary_data_does_not_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        if let Ok(passthrough) = Passthrough::try_from(bytes.as_slice()) {
            prop_assert!(passthrough.calls().all(|call| call.is_ok()));
        }
    }

    #[test]
    fn each_valid_call_list_round_trips(
        mode in 0u8..=1,
        calls in proptest::collection::vec((0u8..=64, proptest::collection::vec(any::<u8>(), 0..128)), 1..32)
    ) {
        let mut bytes = vec![PASSTHROUGH, 1, mode, u8::try_from(calls.len()).unwrap()];

        for (accounts, data) in &calls {
            bytes.extend_from_slice(&[*accounts]);
            bytes.extend_from_slice(&u16::try_from(data.len()).unwrap().to_le_bytes());
            bytes.extend_from_slice(data);
        }

        let parsed = Passthrough::try_from(bytes.as_slice()).unwrap();
        let expected = calls.iter().map(|(accounts, data)| Call { accounts: usize::from(*accounts), data });
        prop_assert!(parsed.calls().map(Result::unwrap).eq(expected));
        bytes.push(0);
        prop_assert!(Passthrough::try_from(bytes.as_slice()).is_err());
    }
}

#[test]
fn rejects_two_authorities_and_calls_over_the_account_limit() {
    for data in [&[PASSTHROUGH, 2, 0, 1, 1, 0, 0, 0][..], &[PASSTHROUGH, 1, 0, 1, 65, 0, 0][..]] {
        assert!(Passthrough::try_from(data).is_err());
    }
}
