//! The registry verifies a bunker owner's text raw or inside a Solana off-chain message, as a wallet
//! signs it for a Ledger. The request carries the message's header, and the registry rebuilds the
//! message around the text that it renders.

use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_check_call::bunker::offchain::{v0_wire, v1_wire, MessageFormat};
use sdp_intents_check_call::bunker::{SignedForm, TextSignature};
use sdp_intents_squads::VOTE;

use super::*;
use crate::intents::spec_address;

/// The bunker's vote for `call`, which `owner` signed as `signed_text` in the off-chain message that
/// `envelope` heads.
fn send_enveloped(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    call: &BunkerCall,
    envelope: &[u8],
    signed_text: &str,
) -> Result<(), Failure> {
    let form = SignedForm::parse(envelope).map_err(|error| failure(error.to_string()))?;
    let content = [signed_text.as_bytes()];
    let signers = match form {
        SignedForm::OffchainV0(header) => header.signers().keys(),
        SignedForm::OffchainV1(header) => header.signers().keys(),
        SignedForm::Text => &[],
    };
    let named = signers.first().ok_or_else(|| failure("the envelope names no signer".to_owned()))?;
    let message = form.preamble(named, &content).map_err(|error| failure(error.to_string()))?.message(&content);
    let signature: [u8; 64] = owner.sign_message(&message).into();
    let signed = TextSignature { form, ..TextSignature::ed25519_text(&signature) };
    let transaction =
        bunker_call::signed_transaction(call, &signed, &spec_address(&relayer.pubkey())).map_err(failure)?;

    send(&mut setup.svm, relayer, &transaction.instructions, &[relayer])
}

/// A bunker whose vault votes, its owner and relayer, and the call of its approval.
struct VotingBunker {
    setup: Setup,
    owner: Keypair,
    relayer: Keypair,
    call: BunkerCall,
}

fn voting_bunker() -> Result<VotingBunker, Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE)?;
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey())?;
    let call = bunker_call(&mut setup, &plan, &owner)?;

    Ok(VotingBunker { setup, owner, relayer, call })
}

#[test]
fn a_bunker_runs_a_text_signed_raw_or_in_an_offchain_message() {
    let VotingBunker { mut setup, owner, relayer, call } = voting_bunker().unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));

    for version in ["v0 format 1", "v0 format 0", "v1"] {
        let VotingBunker { mut setup, owner, relayer, call } = voting_bunker().unwrap();
        let key = owner.pubkey().to_bytes();
        let envelope = match version {
            "v0 format 1" => v0_wire(&[2; 32], MessageFormat::LimitedUtf8, &[key, [0xff; 32]]),
            "v0 format 0" => v0_wire(&[2; 32], MessageFormat::RestrictedAscii, &[key]),
            _ => v1_wire(&[key]),
        };

        send_enveloped(&mut setup, &owner, &relayer, &call, &envelope, &call.text).unwrap();
        assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED), "{version}");
    }
}

#[test]
fn an_offchain_message_of_another_text_is_refused() {
    let VotingBunker { mut setup, owner, relayer, call } = voting_bunker().unwrap();
    let envelope = v0_wire(&[2; 32], MessageFormat::LimitedUtf8, &[owner.pubkey().to_bytes()]);
    let other = call.text.replacen("transfer 1 SOL", "transfer 2 SOL", 1);

    let failed = send_enveloped(&mut setup, &owner, &relayer, &call, &envelope, &other).unwrap_err();
    assert!(failed.is(RegistryError::WrongAuthorization), "{failed}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

#[test]
fn an_offchain_message_that_does_not_name_the_owner_is_refused() {
    let VotingBunker { mut setup, owner, relayer, call } = voting_bunker().unwrap();
    let envelope = v1_wire(&[[0xff; 32]]);

    let failed = send_enveloped(&mut setup, &owner, &relayer, &call, &envelope, &call.text).unwrap_err();
    assert!(failed.is(RegistryError::BadEnvelope), "{failed}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}
