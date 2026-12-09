//! A bunker whose owner is an ML-DSA-44 key runs the execute that the owner signed, with and
//! without a relay fee. `check-call` names the owner's key account after the fixed accounts, and the
//! bunker verifies the full text with the prepared key in it. The bunker's own tests cover the key
//! account (`programs/bunker/tests/ml_dsa_44.rs`). The measuring test prints the compute and the
//! size.

use anchor_lang::InstructionData;
use anchor_v2_testing::{Keypair, Signer};
use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes, Signer as _};
use sdp_intents_check_call::bunker::{MlDsa44, OwnerSignature, RelayFee, TextSignature};
use sdp_intents_planner::{AccountMeta, Transaction};
use sdp_intents_spec::AccountRole;
use sdp_intents_squads::VOTE;

use super::*;
use crate::intents::spec_address;
use crate::svm::units_consumed;

use sdp_intents_check_call::bunker::execute_accounts::OWNER_KEY;
const FEE: u64 = 1_000_000;

pub(super) struct KeyOwner {
    public_key: [u8; 1_312],
    signing_key: ml_dsa_44::PrivateKey,
}

impl KeyOwner {
    /// A fixed seed, so that each run measures the same key. It is a test fixture only.
    pub(super) fn new() -> Self {
        let (public_key, signing_key) = ml_dsa_44::KG::keygen_from_seed(&[42; 32]);

        Self { public_key: public_key.into_bytes(), signing_key }
    }

    pub(super) fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    pub(super) fn owner(&self) -> sdp_intents_spec::Address {
        sdp_intents_spec::Address(anchor_lang::sha256(&self.public_key))
    }

    fn key_account(&self) -> Result<sdp_intents_spec::Address, Failure> {
        bunker_call::owner_key_address::<MlDsa44>(&self.owner()).map_err(failure)
    }

    /// The three calls of `register_key`: the first writes the key, and the others grow the account.
    fn register_calls(&self, payer: &Address) -> Result<Vec<Instruction>, Failure> {
        let key_account = self.key_account()?;

        Ok([&self.public_key[..], &[], &[]]
            .into_iter()
            .map(|key| {
                let args = bunker::RegisterKeyArgs { kind: bunker::OWNER_ML_DSA_44, key_hash: self.owner().0, key };
                let accounts = vec![
                    sdp_intents_planner::AccountMeta {
                        address: spec_address(payer),
                        role: AccountRole::WritableSigner,
                    },
                    sdp_intents_planner::AccountMeta { address: key_account, role: AccountRole::Writable },
                    sdp_intents_planner::AccountMeta {
                        address: sdp_intents_spec::Address([0; 32]),
                        role: AccountRole::Readonly,
                    },
                ];

                Instruction {
                    program: sdp_intents_spec::Address(bunker::ID.to_bytes()),
                    accounts,
                    data: bunker::instruction::RegisterKey { args }.data(),
                }
            })
            .collect())
    }

    pub(super) fn sign(&self, text: &str) -> Result<[u8; 2_420], Failure> {
        self.signing_key.try_sign_with_seed(&[7; 32], text.as_bytes(), &[]).map_err(|error| failure(error.to_owned()))
    }
}

/// The multisig of [`setup`] with the vault of the ML-DSA-44 owner's bunker as its voter. The
/// relayer registers the key, opens the bunker with the owner's signature of the open text, and
/// registers its wallet.
pub(super) fn key_owner_setup(owner: &KeyOwner, permissions: u8) -> Result<(Setup, Keypair), Failure> {
    let addresses = bunker_call::addresses(&owner.owner()).map_err(failure)?;
    let mut setup = setup(&solana(&addresses.vault), permissions)?;
    setup.svm.add_program(bunker::ID, BUNKER).map_err(|error| failure(format!("{error:?}")))?;
    let relayer = funded(&mut setup.svm, SOL)?;
    setup.svm.airdrop(&solana(&addresses.vault), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;
    send(&mut setup.svm, &relayer, &owner.register_calls(&relayer.pubkey())?, &[&relayer])?;

    let signature = owner.sign(&bunker_call::open_text(&owner.owner(), "mainnet").map_err(failure)?)?;
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::MlDsa44,
        signature: TextSignature::of_text(OwnerSignature::new(bunker::OWNER_ML_DSA_44, &signature)),
    };
    let opening = bunker_call::wallet_registration(&spec_address(&relayer.pubkey()), &owner.owner(), Some(&open))
        .map_err(failure)?;
    send(&mut setup.svm, &relayer, &opening, &[&relayer])?;

    Ok((setup, relayer))
}

pub(super) fn state<'a>(setup: &Setup, owner: &'a sdp_intents_spec::Address) -> Result<BunkerState<'a>, Failure> {
    let bunker = bunker_call::addresses(owner).map_err(failure)?.bunker;

    Ok(BunkerState {
        owner,
        owner_kind: bunker_call::OwnerKind::MlDsa44,
        nonces: setup.svm.get_account(&solana(&bunker)).and_then(|account| bunker_call::nonces(&account.data)),
        lane: bunker_call::Lane::L0,
        cluster: "mainnet",
        issued_at: u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
            .map_err(|error| failure(error.to_string()))?,
        maximum: bunker_call::MessageAge::DEFAULT,
    })
}

/// The call's transaction with the owner's signature of its raw text. The execute names the
/// owner's key account.
fn signed_transaction(call: &BunkerCall, owner: &KeyOwner, relayer: &Keypair) -> Result<Transaction, Failure> {
    let signature = owner.sign(&call.text)?;
    let signed = TextSignature::of_text(OwnerSignature::new(bunker::OWNER_ML_DSA_44, &signature));
    let transaction =
        bunker_call::signed_transaction(call, &signed, &spec_address(&relayer.pubkey())).map_err(failure)?;
    let execute = transaction.instructions.last().ok_or_else(|| failure("no execute".to_owned()))?;
    let named = execute.accounts.get(OWNER_KEY).map(|meta| meta.address);
    if named != Some(owner.key_account()?) {
        return Err(failure("the execute names another key account".to_owned()));
    }

    Ok(transaction)
}

/// The plan of a 1 SOL send from the vault through `token.transfer`, which the relayer pays.
fn send_plan(setup: &Setup, relayer: &Keypair, to: &Address) -> Result<Plan, Failure> {
    let vault = setup.voter;
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/system.token.transfer@^1",
             "inputs": {{ "from": "{vault}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#
    );
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SYSTEM_TRANSFER,
        &intent,
        &relayer.pubkey(),
    )?;

    prepare_for_voter(setup, &documents, &[], &[])
}

#[test]
#[allow(clippy::print_stdout, reason = "the test reports the measured compute and size")]
fn a_key_owner_sends_from_the_vault() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    setup.svm.airdrop(&setup.voter, 2 * SOL).unwrap();
    let to = Address::new_unique();
    let plan = send_plan(&setup, &relayer, &to).unwrap();
    let call = BunkerCall::from_plan(&plan, &state(&setup, &owner.owner()).unwrap()).unwrap();
    let transaction = signed_transaction(&call, &owner, &relayer).unwrap();
    let size = sdp_intents_program_testing::v1_size(&transaction).unwrap();

    let sent = sdp_intents_program_testing::send_instructions(
        &mut setup.svm,
        &spec_address(&relayer.pubkey()),
        &transaction.instructions,
        &[&relayer],
    )
    .unwrap();
    setup.svm.expire_blockhash();
    assert_eq!(lamports(&setup.svm, &to), SOL);
    let bunker_units = units_consumed(&sent.logs, &bunker::ID).unwrap_or_default();
    println!(
        "MEASURE ML-DSA-44 bunker send: {} CU, {bunker_units} CU in the bunker, {size} bytes",
        sent.compute_units_consumed
    );

    let replayed = send(&mut setup.svm, &relayer, &transaction.instructions, &[&relayer]).unwrap_err();
    assert!(replayed.is(bunker::BunkerError::StaleNonce), "{replayed}");
}

/// The key owner's vote pays the relay fee that its text names, and a fee that the owner did not
/// sign fails the signature.
#[test]
fn a_key_owner_pays_the_relay_fee_that_it_signed() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let recipient = Address::new_unique();
    let fee = RelayFee {
        mint: sdp_intents_spec::Address([0; 32]),
        amount: core::num::NonZeroU64::new(FEE).unwrap(),
        recipient: spec_address(&recipient),
    };
    let owner_address = owner.owner();
    let state = state(&setup, &owner_address).unwrap();
    let call = BunkerCall::from_plan_with_fee(&plan, &state, Some(&fee), None).unwrap();
    let transaction = signed_transaction(&call, &owner, &relayer).unwrap();

    let mut more = transaction.clone();
    let amount = more.instructions.last_mut().and_then(|execute| execute.data.get_mut(9..17)).unwrap();
    amount.copy_from_slice(&(2 * FEE).to_le_bytes());
    let refused = send(&mut setup.svm, &relayer, &more.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongSignature), "{refused}");

    send(&mut setup.svm, &relayer, &transaction.instructions, &[&relayer]).unwrap();
    assert_eq!(lamports(&setup.svm, &recipient), FEE);
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// An execute without the owner's key account, or with the bunker program in its place, fails.
#[test]
fn an_execute_without_the_key_account_is_refused() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = BunkerCall::from_plan(&plan, &state(&setup, &owner.owner()).unwrap()).unwrap();
    let mut transaction = signed_transaction(&call, &owner, &relayer).unwrap();
    let execute = transaction.instructions.last_mut().unwrap();
    execute.accounts[OWNER_KEY] =
        AccountMeta { address: sdp_intents_spec::Address(bunker::ID.to_bytes()), role: AccountRole::Readonly };

    let refused = send(&mut setup.svm, &relayer, &transaction.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongKeyAccount), "{refused}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}
