//! The account types of `Verify` refuse an account of another program in each slot.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the helpers panic like the tests that call them")]

use anchor_lang::ErrorCode;

use super::*;

/// The position of the registry in the accounts of an inline `Verify`, after the pause.
const REGISTRY_SLOT: usize = 5;

/// A signed SOL transfer, on a lane when `with_lane`.
struct SignedSend {
    setup: Setup,
    transaction: Vec<Instruction>,
    lane: Option<Address>,
}

impl SignedSend {
    fn new(with_lane: bool) -> Self {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        let source = setup.wallet.system_address();
        setup.svm.airdrop(&source, 3 * SOL).unwrap();
        let lane = with_lane.then(|| initialize_lane(&mut setup, &Keypair::new()).unwrap());
        let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
        let transaction = setup.signed_at(&plan, None, lane.as_ref()).unwrap();

        Self { setup, transaction, lane }
    }

    fn give_away(&mut self, address: Address) {
        let mut account = self.setup.svm.get_account(&address).unwrap();
        account.owner = Address::new_from_array([0x99; 32]);
        self.setup.svm.set_account(address, account).unwrap();
    }

    fn assert_refused(&mut self, error: impl Into<anchor_lang::Error>) {
        let failed = send(&mut self.setup.svm, &self.transaction, &[&self.setup.payer]).unwrap_err();
        assert_eq!(failed.error, verify_error(error), "{failed}");
        assert_eq!(lamports(&self.setup.svm, &self.setup.wallet.system_address()), 3 * SOL);
    }
}

#[test]
fn a_vector_account_that_vector_does_not_own_fails() {
    let mut signed = SignedSend::new(false);
    signed.give_away(signed.setup.wallet.address());

    signed.assert_refused(ProgramError::InvalidAccountData);
}

#[test]
fn a_lane_that_vector_does_not_own_fails() {
    let mut signed = SignedSend::new(true);
    signed.give_away(signed.lane.unwrap());

    signed.assert_refused(ProgramError::InvalidAccountData);
}

#[test]
fn a_program_other_than_the_registry_in_the_registry_slot_fails() {
    let mut signed = SignedSend::new(false);
    let verify = &mut signed.transaction[verify_position()];
    assert_eq!(verify.accounts[REGISTRY_SLOT].pubkey, registry::ID);
    verify.accounts[REGISTRY_SLOT].pubkey = VERIFIER;

    signed.assert_refused(ProgramError::IncorrectProgramId);
}

#[test]
fn an_account_that_is_no_program_in_the_registry_slot_fails() {
    let mut signed = SignedSend::new(false);
    signed.transaction[verify_position()].accounts[REGISTRY_SLOT].pubkey = signed.setup.recipient;

    signed.assert_refused(ErrorCode::ConstraintExecutable);
}
