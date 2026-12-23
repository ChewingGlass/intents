//! A stored message that names a signer other than the vault. Squads takes that signature from the
//! transaction that executes the message, and passes it on to the calls that the message holds. The
//! approvals do not bind that signature, so the builder refuses such a message.

use anchor_v2_testing::{Keypair, Signer};
use intents_message::MessageKey;
use intents_spec::AccountRole;
use intents_squads::ALL_PERMISSIONS;
use registry::RegistryError;

use super::batch::{Action, BATCH};
use super::batch_attacks::open_batch;
use super::checked::{execute_directly, store_and_approve, Compact, CompactInstruction};
use super::raw_batch::batch_transaction;
use super::*;

/// What a stored message moves out of the account that it names as a signer.
const TAKEN: u64 = 100_000_000;
const REFUSAL: &str = "foreignSigner";
/// `BuildError::Refused`. Onchain, a builder returns no reason for its refusal.
const REFUSED_ONCHAIN: u32 = 0x5d1b_0005;

/// How the multisig stores the message.
#[derive(Clone, Copy, Debug)]
enum Stored {
    Transaction,
    InBatch,
}

impl Stored {
    const ALL: [Self; 2] = [Self::Transaction, Self::InBatch];

    /// The proposer stores `message` and approves it.
    fn approved(self, setup: &mut Setup, message: &Compact) -> Result<(), Failure> {
        match self {
            Self::Transaction => store_and_approve(setup, NEXT_INDEX, message),
            Self::InBatch => {
                open_batch(setup, core::slice::from_ref(message))?;
                let proposer = setup.proposer.insecure_clone();
                let approve = squads::approve(&spec_address(&setup.multisig), BATCH, &spec_address(&proposer.pubkey()));

                send(&mut setup.svm, &proposer, &[approve.map_err(failure)?], &[&proposer])
            }
        }
    }

    fn execution(self, setup: &Setup, fee_payer: &Address) -> Result<Plan, Failure> {
        match self {
            Self::Transaction => vote_plan(setup, Vote::Execute, NEXT_INDEX, fee_payer),
            Self::InBatch => Action::execute(setup, 1)?.plan(setup, fee_payer),
        }
    }

    /// The account that holds the message.
    fn address(self, setup: &Setup) -> Result<Address, Failure> {
        let multisig = spec_address(&setup.multisig);

        match self {
            Self::Transaction => {
                squads::transaction_address(&multisig, NEXT_INDEX).map(|address| solana(&address)).map_err(failure)
            }
            Self::InBatch => Ok(batch_transaction(&multisig, 1)),
        }
    }
}

/// A System transfer of [`TAKEN`] from `from`, with no `execute` around it.
fn raw_transfer(from: &Address, to: &Address) -> Compact {
    let key = |address: &Address, role| MessageKey { address: spec_address(address), role };
    let data = [&2u32.to_le_bytes()[..], &TAKEN.to_le_bytes()].concat();

    Compact {
        keys: vec![
            key(from, AccountRole::WritableSigner),
            key(to, AccountRole::Writable),
            key(&Address::default(), AccountRole::Readonly),
        ],
        instructions: vec![CompactInstruction { program: 2, accounts: vec![0, 1], data }],
    }
}

/// The registry's `execute` of a transfer of [`TAKEN`] from `from`, which the vault pays for. It has
/// the form that a proposal stores.
fn stored_execute_of_transfer(setup: &Setup, from: &Address) -> Result<Compact, Failure> {
    let inputs = format!(
        r#"{{ "from": "{from}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{TAKEN}" }}"#,
        setup.to,
    );
    let intent = crate::intents::intent_text("token.transfer", "system.token.transfer", &inputs);
    let documents =
        compile(&setup.organization, definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, &intent, &setup.vault)?;
    let plan =
        intents_program_testing::prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;

    let position = plan.intents.first().and_then(|intent| intent.verify);

    position
        .and_then(|position| plan.transaction.instructions.get(position))
        .and_then(Compact::of_instruction)
        .ok_or_else(|| failure("the plan has no execute".to_owned()))
}

/// The reason for the refusal: Squads passes on the signature of the member that executes.
#[test]
fn squads_runs_a_transfer_from_the_member_that_executes_it() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let raw = raw_transfer(&member.pubkey(), &setup.to);
    let checked = stored_execute_of_transfer(&setup, &member.pubkey()).unwrap();

    for (index, message) in (NEXT_INDEX..).zip([raw, checked]) {
        store_and_approve(&mut setup, index, &message).unwrap();
        let before = lamports(&setup.svm, &setup.to);

        execute_directly(&mut setup, index, &message, &member).unwrap();
        assert_eq!(lamports(&setup.svm, &setup.to) - before, TAKEN);
    }
}

#[test]
fn an_execution_that_takes_the_signature_of_the_member_or_the_fee_payer_is_refused() {
    for stored in Stored::ALL {
        for checked in [false, true] {
            for pays in [false, true] {
                let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
                let relayer = Keypair::new();
                setup.svm.airdrop(&relayer.pubkey(), SOL).unwrap();
                let signer = if pays { relayer.pubkey() } else { member.pubkey() };
                let message = match checked {
                    true => stored_execute_of_transfer(&setup, &signer).unwrap(),
                    false => raw_transfer(&signer, &setup.to),
                };
                stored.approved(&mut setup, &message).unwrap();

                let refused = stored.execution(&setup, &relayer.pubkey()).unwrap_err();
                assert!(refused.error.contains(REFUSAL), "{stored:?} {checked} {pays}: {refused}");
            }
        }
    }
}

/// The planned message pays the member from the vault. Then the stored message names the member as a
/// second signer and reverses the transfer. The execution names the same accounts, and the builder that
/// the check runs refuses it.
#[test]
fn the_check_of_a_vector_execution_refuses_the_signature_of_the_member() {
    for stored in Stored::ALL {
        let mut member = Member::new(Scoping::Open).unwrap();
        let (vault, voter) = (member.squads.vault, member.squads.voter);
        stored.approved(&mut member.squads, &raw_transfer(&vault, &voter)).unwrap();
        let fee_payer = member.payer().pubkey();
        let plan = stored.execution(&member.squads, &fee_payer).unwrap();
        let signed = member.signed(&plan).unwrap();

        let address = stored.address(&member.squads).unwrap();
        let mut account = member.squads.svm.get_account(&address).unwrap();
        let header = |counts: [u8; 3]| [&counts[..], &3u32.to_le_bytes(), vault.as_ref()].concat();
        let accounts = |positions: [u8; 2]| [&2u32.to_le_bytes()[..], &positions, &12u32.to_le_bytes()].concat();
        assert_eq!(replace_all(&mut account.data, &header([1, 1, 1]), &header([2, 2, 0])), 1);
        assert_eq!(replace_all(&mut account.data, &accounts([0, 1]), &accounts([1, 0])), 1);
        member.squads.svm.set_account(address, account).unwrap();
        let before = lamports(&member.squads.svm, &voter);

        let refused = member.send(&signed).unwrap_err();
        assert_eq!(refused.custom_code(), Some(REFUSED_ONCHAIN), "{stored:?}: {refused}");
        assert_eq!(lamports(&member.squads.svm, &voter), before);

        let reason = stored.execution(&member.squads, &fee_payer).unwrap_err();
        assert!(reason.error.contains(REFUSAL), "{stored:?}: {reason}");
    }
}

/// The multisig approved the message, and it takes only the vault's signature. No text of a Vector
/// account states an unchecked message, so another member executes it.
#[test]
fn a_vector_member_executes_no_approved_message_of_another_form() {
    for stored in Stored::ALL {
        let mut member = Member::new(Scoping::Open).unwrap();
        let message = raw_transfer(&member.squads.vault, &member.squads.to);
        stored.approved(&mut member.squads, &message).unwrap();
        let fee_payer = member.payer().pubkey();
        let plan = stored.execution(&member.squads, &fee_payer).unwrap();
        assert!(member.text(&plan).unwrap().contains(NOT_CHECKED), "{stored:?}");

        let refused = member.land(&plan).unwrap_err();
        assert!(refused.is(RegistryError::UncheckedOutput), "{stored:?}: {refused}");
        assert_eq!(member.transferred(), 0, "{stored:?}");
    }
}
