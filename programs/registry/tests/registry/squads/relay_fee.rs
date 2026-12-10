//! A bunker's execute that pays a relay fee, with a Squads vote as the intent.

use anchor_v2_testing::{Keypair, Signer};
use bunker::BunkerError;
use sdp_intents_check_call::bunker::{RelayFee, RelayTokenAccounts};
use sdp_intents_squads::VOTE;

use super::*;
use crate::intents::spec_address;
use crate::svm::lamports;
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount, TOKEN_PROGRAM};

const FEE: u64 = 1_000_000;

/// The bunker's call for `plan` on lane 0 that pays `fee` to the relay.
fn paid_call(setup: &Setup, plan: &Plan, owner: &Keypair, fee: &RelayFee) -> Result<BunkerCall, Failure> {
    token_paid_call(setup, plan, owner, fee, None)
}

/// `paid_call` for a token fee, which moves between `tokens`.
fn token_paid_call(
    setup: &Setup,
    plan: &Plan,
    owner: &Keypair,
    fee: &RelayFee,
    tokens: Option<&RelayTokenAccounts>,
) -> Result<BunkerCall, Failure> {
    let owner = spec_address(&owner.pubkey());
    let addresses = bunker_addresses(&owner)?;
    let bunker = addresses.bunker();
    let state = BunkerState {
        owner: &owner,
        addresses,
        owner_kind: bunker_call::OwnerKind::Ed25519,
        nonces: setup.svm.get_account(&solana(&bunker)).and_then(|account| bunker_call::nonces(&account.data)),
        lane: bunker_call::Lane::L0,
        cluster: "mainnet",
        issued_at: u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
            .map_err(|error| failure(error.to_string()))?,
        maximum: bunker_call::MessageAge::DEFAULT,
    };

    BunkerCall::from_plan_with_fee(plan, &state, Some(fee), tokens).map_err(failure)
}

/// The signed transaction's instructions, with `edit` applied to the execute instruction.
fn signed_instructions(
    call: &BunkerCall,
    owner: &Keypair,
    relayer: &Keypair,
    edit: impl FnOnce(&mut Instruction),
) -> Result<Vec<Instruction>, Failure> {
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let transaction = bunker_call::signed_transaction(
        call,
        &bunker_call::TextSignature::ed25519_text(&signature),
        &spec_address(&relayer.pubkey()),
    )
    .map_err(failure)?;
    let mut instructions = transaction.instructions;
    edit(instructions.last_mut().ok_or_else(|| failure("no execute".to_owned()))?);

    Ok(instructions)
}

/// The relay fee runs end to end, and the owner's signature binds its amount and its recipient.
/// The fee is paid once.
#[test]
fn the_relay_fee_is_paid_once_and_bound_to_the_text() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let recipient = Address::new_unique();
    let fee = RelayFee {
        mint: sdp_intents_spec::Address([0; 32]),
        amount: core::num::NonZeroU64::new(FEE).unwrap(),
        recipient: spec_address(&recipient),
    };
    let call = paid_call(&setup, &plan, &owner, &fee).unwrap();
    assert!(call.text.contains(&format!("\nRelay: 0.001 SOL to {recipient}\n")), "{}", call.text);

    let more = signed_instructions(&call, &owner, &relayer, |execute| {
        execute.data[10..18].copy_from_slice(&(2 * FEE).to_le_bytes());
    })
    .unwrap();
    let failed = send(&mut setup.svm, &relayer, &more, &[&relayer]).unwrap_err();
    assert!(failed.is(BunkerError::WrongSignature), "{failed}");

    let thief = Address::new_unique();
    let elsewhere = signed_instructions(&call, &owner, &relayer, |execute| {
        let at = execute.accounts.iter().position(|meta| meta.address == spec_address(&recipient)).unwrap();
        execute.accounts[at].address = spec_address(&thief);
    })
    .unwrap();
    let failed = send(&mut setup.svm, &relayer, &elsewhere, &[&relayer]).unwrap_err();
    assert!(failed.is(BunkerError::WrongSignature), "{failed}");

    let vault_before = lamports(&setup.svm, &setup.voter);
    let paid = signed_instructions(&call, &owner, &relayer, |_| {}).unwrap();
    send(&mut setup.svm, &relayer, &paid, &[&relayer]).unwrap();
    assert_eq!(lamports(&setup.svm, &recipient), FEE);
    assert_eq!(lamports(&setup.svm, &thief), 0);
    assert_eq!(vault_before - lamports(&setup.svm, &setup.voter), FEE);
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));

    let execute = paid.last().cloned().unwrap();
    let failed = send(&mut setup.svm, &relayer, &[execute], &[&relayer]).unwrap_err();
    assert!(failed.is(BunkerError::StaleNonce), "{failed}");
    assert_eq!(lamports(&setup.svm, &recipient), FEE);
}

/// A token fee moves from the vault's associated token account to the recipient's. The text names
/// only the mint and the recipient, so the bunker refuses any other account, even one that the
/// vault owns and that the owner's signature covers.
#[test]
fn a_token_relay_fee_moves_only_between_associated_token_accounts() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();

    let (mint, recipient, other_source) = (Address::new_unique(), Address::new_unique(), Address::new_unique());
    let [source, destination] = [setup.voter, recipient].map(|holder| associated_token_account(&holder, &mint));
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.voter, FEE).unwrap();
    set_token_account(&mut setup.svm, &other_source, &mint, &setup.voter, FEE).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &recipient, 0).unwrap();

    let fee = RelayFee {
        mint: spec_address(&mint),
        amount: core::num::NonZeroU64::new(FEE).unwrap(),
        recipient: spec_address(&recipient),
    };
    let tokens = |source: &Address| RelayTokenAccounts {
        source: spec_address(source),
        destination: spec_address(&destination),
        token_program: spec_address(&TOKEN_PROGRAM),
    };

    let elsewhere = token_paid_call(&setup, &plan, &owner, &fee, Some(&tokens(&other_source))).unwrap();
    let instructions = signed_instructions(&elsewhere, &owner, &relayer, |_| {}).unwrap();
    let failed = send(&mut setup.svm, &relayer, &instructions, &[&relayer]).unwrap_err();
    assert!(failed.is(BunkerError::WrongAccount), "{failed}");

    let call = token_paid_call(&setup, &plan, &owner, &fee, Some(&tokens(&source))).unwrap();
    let instructions = signed_instructions(&call, &owner, &relayer, |_| {}).unwrap();
    send(&mut setup.svm, &relayer, &instructions, &[&relayer]).unwrap();
    assert_eq!(token_amount(&setup.svm, &destination), Some(FEE));
    assert_eq!(token_amount(&setup.svm, &other_source), Some(FEE));
}
