//! Kani harness for the signer rule: a built instruction names a signer only from the allowed list.
//! Run it from `programs` with `cargo kani -p registry -Z stubbing`.

use intents_guards::Meta;
use intents_spec::{AccountRole, Address as SpecAddress};

use super::inner::signers_allowed;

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
