//! The intent does not name its documents. The signed text prints the implementation, and the
//! implementation and the index fix the interface version, so a relayer cannot swap either version
//! account of a signed step.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::wire::DocumentKind;

use super::*;
use crate::fixture::DocumentTarget;
use crate::intents::{catalog, report};

const OVERDRAWN_TRANSFER: &str = include_str!("../squads/overdrawn-transfer.json");

/// A signed 1 SOL send from a wallet that holds 3 SOL.
fn signed_send() -> (Setup, Vec<Instruction>) {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    (setup, transaction)
}

/// Each account of `transaction` at `from` moves to `to`.
fn swap(transaction: &mut [Instruction], from: Address, to: Address) {
    let metas = transaction.iter_mut().flat_map(|instruction| instruction.accounts.iter_mut());
    metas.filter(|meta| meta.pubkey == from).for_each(|meta| meta.pubkey = to);
}

/// The swapped send fails with `error`, and the honest one lands.
fn assert_refused(
    setup: &mut Setup,
    swapped: &[Instruction],
    honest: &[Instruction],
    error: impl Into<anchor_lang::Error>,
) {
    let failed = send(&mut setup.svm, swapped, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(error), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.wallet.system_address()), 3 * SOL);

    send(&mut setup.svm, honest, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.wallet.system_address()), 2 * SOL);
}

/// The relayer passes the index and the version of another approved implementation of the
/// interface, which builds the same instruction for an amount that the text does not state.
#[test]
fn a_swapped_implementation_version_fails_under_a_signed_text() {
    let (mut setup, honest) = signed_send();
    let mut transaction = honest.clone();
    let organization = &setup.published.organization;
    let mut compiled = catalog(organization);
    compiled.compile_interface(definitions::TOKEN_TRANSFER).map_err(report).unwrap();
    let document = compiled.compile_implementation(OVERDRAWN_TRANSFER).map_err(report).unwrap().bytes.clone();
    let name = "system.token.overdrawnTransfer";
    let interface_index = setup.published.accounts.interface_index;
    let version = organization.publish(&mut setup.svm, name, &document, Some(interface_index)).unwrap();
    let index = organization.index(DocumentKind::Implementation, name);
    let approval = organization.approval(&interface_index, &index);
    organization.approve(&mut setup.svm, &approval, &DocumentTarget::of(&document).unwrap().version).unwrap();

    let accounts = &setup.published.accounts;
    let [honest_index, honest_version] = [accounts.implementation_index, accounts.implementation_version];
    swap(&mut transaction, honest_index, index);
    swap(&mut transaction, honest_version, version);

    assert_refused(&mut setup, &transaction, &honest, VectorTextError::WrongSignature);
}

/// The relayer passes a newer version of the interface. The implementation's range admits it, but
/// the index resolves the range to the version that the step passed when the owner signed.
#[test]
fn a_swapped_interface_version_fails_under_a_signed_text() {
    let (mut setup, honest) = signed_send();
    let mut transaction = honest.clone();
    let organization = &setup.published.organization;
    let newer = definitions::TOKEN_TRANSFER.replacen(r#""version": "1.1.0""#, r#""version": "1.2.0""#, 1);
    let document = catalog(organization).compile_interface(&newer).map_err(report).unwrap().bytes.clone();
    let version = organization.publish(&mut setup.svm, "token.transfer", &document, None).unwrap();

    swap(&mut transaction, setup.published.accounts.interface_version, version);

    assert_refused(&mut setup, &transaction, &honest, registry::RegistryError::InterfaceNotResolved);
}
