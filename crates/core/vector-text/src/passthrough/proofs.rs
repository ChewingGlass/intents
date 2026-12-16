use super::*;

#[kani::proof]
fn call_reader_stays_in_bounds() {
    let bytes: [u8; 16] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let (slice, _) = bytes.split_at(len);
    let mut calls = Calls { count: 1, bytes: slice };

    if let Some(Ok(call)) = calls.next() {
        assert!(call.accounts <= usize::from(MAX_INNER_ACCOUNTS));
        assert_eq!(slice.len(), calls.bytes.len() + 3 + call.data.len());
    }
}
