//! Kani harnesses for the signer rule, under which a built instruction names a signer only from the
//! allowed list, for the role rule and the guarded write rule of a direct op, and for the write of a
//! chained input.
//! Run them from `programs` with `cargo kani -p registry -Z stubbing`.

use intents_guards::Meta;
use intents_spec::{AccountRole, Address as SpecAddress};

use super::chained::{disjoint, write_amount};
use super::check_direct::writes_an_owner;
use super::span::{direct_role_matches, signers_allowed};

/// An address whose first byte is symbolic. Two such addresses are equal exactly when that byte is,
/// which keeps the compares small. The lists have fixed lengths, so each loop has a fixed bound. A
/// non-signer entry or a repeated allowed address stands for a shorter list.
fn any_address() -> SpecAddress {
    let first: u8 = kani::any();

    SpecAddress(core::array::from_fn(|position| if position == 0 { first } else { 0 }))
}

#[kani::proof]
#[kani::unwind(34)]
fn a_cpi_signer_is_an_allowed_signer() {
    let named: [Meta; 3] =
        core::array::from_fn(|_| Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) });
    let allowed: [SpecAddress; 2] = [any_address(), any_address()];

    let every_signer_allowed = named.iter().all(|meta| !meta.role.signer() || allowed.contains(&meta.address));

    assert_eq!(signers_allowed(&named, &allowed), every_signer_allowed);
}

/// A supplied role passes only when it is the built role, or the built role with more flags at the
/// authority. So only the authority gains the signer or writable flag, and no role drops.
#[kani::proof]
#[kani::unwind(34)]
fn direct_roles_raise_only_the_authority() {
    let built = Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) };
    let supplied = Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) };
    let authority = any_address();

    let same = supplied == built;
    let keeps_each_flag =
        (supplied.role.writable() || !built.role.writable()) && (supplied.role.signer() || !built.role.signer());
    let raised_at_authority = supplied.address == built.address && supplied.address == authority && keeps_each_flag;

    assert_eq!(direct_role_matches(built, supplied, &authority), same || raised_at_authority);
}

/// The guarded write rule of a direct op reads the roles that run. For any built and supplied role
/// that `direct_role_matches` accepts, a supplied role that passes the rule writes no owner, even
/// where the built role is readonly. `RunningCalls::compared` holds the supplied calls, so the rule
/// reads these roles.
#[kani::proof]
#[kani::unwind(34)]
fn a_guarded_direct_op_writes_no_owner_in_the_calls_that_run() {
    let built = Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) };
    let supplied = Meta { address: any_address(), role: AccountRole::new(kani::any(), kani::any()) };
    let authority = any_address();
    let owners = [any_address(), authority];

    kani::assume(direct_role_matches(built, supplied, &authority));

    if !writes_an_owner(&[supplied], &owners) {
        assert!(!supplied.role.writable() || !owners.contains(&supplied.address));
    }
}

/// The write of an amount changes only the eight bytes of its input. An input that is disjoint from
/// it keeps its bytes.
#[kani::proof]
#[kani::unwind(18)]
fn an_amount_replaces_only_its_input() {
    const INTENT: usize = 16;

    let stated: [u8; INTENT] = kani::any();
    let range = kani::any::<usize>()..kani::any();
    let other = kani::any::<usize>()..kani::any();
    let amount: u64 = kani::any();
    let mut filled = stated;
    let written = write_amount(&mut filled, range.clone(), amount);

    if written.is_none() {
        assert_eq!(filled, stated);
        return;
    }

    let position: usize = kani::any();
    kani::assume(position < INTENT);
    assert_eq!(filled[range.clone()], amount.to_le_bytes());
    assert!(range.contains(&position) || filled[position] == stated[position]);

    if disjoint(&range, &other) {
        assert!(!other.contains(&position) || filled[position] == stated[position]);
    }
}
