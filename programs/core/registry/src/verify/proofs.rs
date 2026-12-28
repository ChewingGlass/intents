//! Kani harnesses for the role rule of a direct op, for the write of a chained input, and for the
//! read of a measured field. Run them from `programs` with `cargo kani -p registry -Z stubbing`.

use intents_engine::AccountField;
use intents_guards::Meta;
use intents_spec::{AccountRole, Address as SpecAddress, Index};

use super::chained::{disjoint, write_value};
use super::span::direct_role_matches;

/// An address whose first byte is symbolic. Two such addresses are equal exactly when that byte is,
/// which keeps the compares small.
fn any_address() -> SpecAddress {
    let first: u8 = kani::any();

    SpecAddress(core::array::from_fn(|position| if position == 0 { first } else { 0 }))
}

fn any_meta() -> Meta {
    Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) }
}

/// A supplied role passes only when it is the built role, or the built role with more flags at the
/// authority. So only the authority gains the signer or writable flag, and no role drops.
#[kani::proof]
#[kani::unwind(34)]
fn direct_roles_raise_only_the_authority() {
    let built = any_meta();
    let supplied = any_meta();
    let authority = any_address();

    let same = supplied == built;
    let keeps_each_flag =
        (supplied.role.writable() || !built.role.writable()) && (supplied.role.signer() || !built.role.signer());
    let raised_at_authority = supplied.address == built.address && supplied.address == authority && keeps_each_flag;

    assert_eq!(direct_role_matches(built, supplied, &authority), same || raised_at_authority);
}

/// The write of a value of 1 to 16 bytes changes only the bytes of its input. An input that is
/// disjoint from it keeps its bytes.
#[kani::proof]
#[kani::unwind(18)]
fn a_value_replaces_only_its_input() {
    const INTENT: usize = 16;

    let stated: [u8; INTENT] = kani::any();
    let range = kani::any::<usize>()..kani::any();
    let other = kani::any::<usize>()..kani::any();
    let bytes: [u8; 16] = kani::any();
    let width: usize = kani::any();
    kani::assume((1..=16).contains(&width));
    let value = &bytes[..width];
    let mut filled = stated;
    let written = write_value(&mut filled, range.clone(), value);

    if written.is_none() {
        assert_eq!(filled, stated);
        return;
    }

    let position: usize = kani::any();
    kani::assume(position < INTENT);
    assert_eq!(&filled[range.clone()], value);
    assert!(range.contains(&position) || filled[position] == stated[position]);

    if disjoint(&range, &other) {
        assert!(!other.contains(&position) || filled[position] == stated[position]);
    }
}

/// A field that reads is `len` bytes of the data at `offset`, and the owner is the named one.
#[kani::proof]
#[kani::unwind(34)]
fn a_field_read_stays_inside_the_data() {
    const DATA: usize = 16;

    let data: [u8; DATA] = kani::any();
    let size: usize = kani::any();
    kani::assume(size <= DATA);
    let data = &data[..size];
    let owner = any_address();
    let named = any_address();
    let field = AccountField { account: Index::new(0), owner: &named, offset: kani::any(), len: kani::any() };

    if let Ok(bytes) = field.read(data, &owner) {
        assert!(owner == named);
        assert!(field.offset.checked_add(field.len).is_some_and(|end| end <= data.len()));
        assert_eq!(bytes, &data[field.offset..field.offset + field.len]);
    }
}
