//! The owner changes in two steps. An admin call proposes a new owner, and the bunker lists itself
//! under the new key only when that key accepts with its own proof. Here the config authority
//! proposes. The registry's tests propose through the vault's admin intent
//! (`programs/registry/tests/registry/squads/admin.rs`), and `ml_dsa_44.rs` accepts with an
//! ML-DSA-44 key.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::{OwnerSignatureArgs, OwnerSignatureSource, OWNER_ED25519, OWNER_ML_DSA_44};
use sdp_intents_bunker_text::{owned_bunkers, BunkerAccount, BUNKER_CONFIG_AUTHORITY_OFFSET, LONGEST_PROPOSAL_SECONDS};
use sdp_intents_owner_schemes::OwnerKind;

mod support;

const SOL: u64 = 1_000_000_000;
const WRONG_SIGNATURE_BUFFER: u32 = 6017;
const NO_OWNER_CHANGE: u32 = 6018;
const WRONG_AUTHORITY: u32 = 6021;
const NEW_OWNER_UNPROVEN: u32 = 6025;
const NO_OWNER_PROPOSAL: u32 = 6026;
const PROPOSAL_EXPIRY: u32 = 6027;

type Tested<T = ()> = Result<T, String>;

/// A bunker whose config authority `cold` proposes each owner.
struct Rotation {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    relayer: Keypair,
    owner: Keypair,
    cold: Keypair,
}

/// The owner, the kind and the expiry that a proposal names.
#[derive(Clone, Copy)]
struct Proposal {
    owner: Address,
    kind: u8,
    expires_at: u64,
}

impl Rotation {
    fn new() -> Tested<Self> {
        let mut svm = support::svm()?;
        let (relayer, owner, cold) = (Keypair::new(), Keypair::new(), Keypair::new());
        svm.airdrop(&relayer.pubkey(), 10 * SOL).map_err(debug)?;
        svm.airdrop(&cold.pubkey(), SOL).map_err(debug)?;
        let mut rotation = Self { svm, relayer, owner, cold };

        let open = support::open(&rotation.relayer.pubkey(), &rotation.owner);
        let create_key = support::create_key(&rotation.owner.pubkey());
        rotation.send(open, &[&create_key])?;
        rotation.give_config_to_cold()?;

        Ok(rotation)
    }

    fn bunker(&self) -> Address {
        support::bunker_of(&self.owner.pubkey())
    }

    fn now(&self) -> u64 {
        u64::try_from(self.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).unwrap_or_default()
    }

    fn warp_to(&mut self, unix_timestamp: u64) -> Tested {
        let mut clock = self.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = i64::try_from(unix_timestamp).map_err(debug)?;
        self.svm.set_sysvar(&clock);

        Ok(())
    }

    /// An Ed25519 proposal of `owner` that expires in one hour.
    fn proposal_of(&self, owner: &Address) -> Proposal {
        Proposal { owner: *owner, kind: OWNER_ED25519, expires_at: self.now().saturating_add(3_600) }
    }

    /// Writes `cold` as the bunker's config authority, as an earlier `set_config_authority` would.
    fn give_config_to_cold(&mut self) -> Tested {
        let mut account = self.svm.get_account(&self.bunker()).ok_or("no bunker")?;
        let at = 8 + BUNKER_CONFIG_AUTHORITY_OFFSET;
        account.data.get_mut(at..at + 32).ok_or("short bunker")?.copy_from_slice(self.cold.pubkey().as_ref());

        self.svm.set_account(self.bunker(), account).map_err(debug)
    }

    fn admin_call(&self, authority: &Address, data: Vec<u8>) -> Instruction {
        let accounts = vec![AccountMeta::new(self.bunker(), false), AccountMeta::new_readonly(*authority, true)];

        Instruction { program_id: bunker::ID, accounts, data }
    }

    fn propose_by(&self, authority: &Address, proposal: &Proposal) -> Instruction {
        let args = bunker::ProposeOwnerArgs {
            vault_index: 0,
            owner: proposal.owner,
            owner_kind: proposal.kind,
            expires_at: proposal.expires_at,
        };

        self.admin_call(authority, bunker::instruction::ProposeOwner { args }.data())
    }

    fn propose(&self, proposal: &Proposal) -> Instruction {
        self.propose_by(&self.cold.pubkey(), proposal)
    }

    fn cancel_proposal(&self) -> Instruction {
        let args = bunker::CancelOwnerProposalArgs { vault_index: 0 };

        self.admin_call(&self.cold.pubkey(), bunker::instruction::CancelOwnerProposal { args }.data())
    }

    fn configure(&self, seconds: u32) -> Instruction {
        let args = bunker::ConfigureArgs { vault_index: 0, max_message_age_seconds: seconds };

        self.admin_call(&self.cold.pubkey(), bunker::instruction::Configure { args }.data())
    }

    /// `accept_owner` of `proposal`, paid by `payer`, with `signer` as the transaction's new owner.
    fn accept(&self, payer: &Address, proposal: &Proposal, signer: Option<&Address>) -> Tested<Instruction> {
        let current = self.account()?;
        let args = bunker::AcceptOwnerArgs {
            owner: proposal.owner,
            owner_kind: proposal.kind,
            expires_at: proposal.expires_at,
            signature: None,
        };
        let no_account = AccountMeta::new_readonly(bunker::ID, false);
        let accounts = vec![
            AccountMeta::new(self.bunker(), false),
            AccountMeta::new(*payer, true),
            AccountMeta::new(support::owner_key(current.kind.get(), &current.owner), false),
            AccountMeta::new(support::owner_key(proposal.kind, &proposal.owner), false),
            AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
            signer.map_or(no_account.clone(), |signer| AccountMeta::new_readonly(*signer, true)),
            no_account,
        ];

        Ok(Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::AcceptOwner { args }.data() })
    }

    /// Sends `instruction`, which `payer` pays, signed also by `signers`.
    fn send_paid(&mut self, instruction: Instruction, payer: &Keypair, signers: &[&Keypair]) -> Tested {
        let message = Message::new_with_blockhash(&[instruction], Some(&payer.pubkey()), &self.svm.latest_blockhash());
        let signers: Vec<&Keypair> = core::iter::once(payer).chain(signers.iter().copied()).collect();
        let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(debug)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| format!("{:?}", failed.err))
    }

    fn send(&mut self, instruction: Instruction, signers: &[&Keypair]) -> Tested {
        let relayer = self.relayer.insecure_clone();

        self.send_paid(instruction, &relayer, signers)
    }

    fn send_as_cold(&mut self, instruction: Instruction) -> Tested {
        let cold = self.cold.insecure_clone();

        self.send(instruction, &[&cold])
    }

    fn account(&self) -> Tested<Header> {
        let data = self.svm.get_account(&self.bunker()).ok_or("no bunker")?.data;
        let account = BunkerAccount::parse(&data).map_err(debug)?;

        Ok(Header {
            owner: Address::new_from_array(account.owner().0),
            kind: account.owner_kind(),
            proposal: account.owner_proposal(),
            epoch: account.nonces().epoch,
        })
    }

    /// The bunkers that the Ed25519 key account of `owner` lists, or none when it does not exist.
    fn listed_under(&self, owner: &Address) -> Tested<Vec<Address>> {
        let Some(account) = self.svm.get_account(&support::owner_key(OWNER_ED25519, owner)) else {
            return Ok(Vec::new());
        };
        let listed = owned_bunkers(&account.data, OwnerKind::Ed25519).map_err(debug)?;

        Ok(listed.iter().map(|bunker| Address::new_from_array(bunker.0)).collect())
    }
}

/// The fields of the bunker's header that a rotation changes.
#[derive(Debug, PartialEq, Eq)]
struct Header {
    owner: Address,
    kind: OwnerKind,
    proposal: Option<[u8; 32]>,
    epoch: [u8; 32],
}

fn refused_with(refused: Tested, code: u32) -> bool {
    refused.is_err_and(|error| error.contains(&format!("Custom({code})")))
}

/// A funded new key accepts the proposal, pays its own fee, and owns the bunker. The bunker moves
/// from the old key's list to the new key's, the proposal clears, and the epoch moves.
#[test]
fn proposing_then_accepting_moves_the_bunker_to_a_funded_ed25519_key() -> Tested {
    let mut rotation = Rotation::new()?;
    let new_owner = Keypair::new();
    rotation.svm.airdrop(&new_owner.pubkey(), SOL).map_err(debug)?;
    let proposal = rotation.proposal_of(&new_owner.pubkey());

    rotation.send_as_cold(rotation.propose(&proposal))?;
    let proposed = rotation.account()?;
    assert!(proposed.proposal.is_some());
    assert_eq!(proposed.owner, rotation.owner.pubkey());

    let accept = rotation.accept(&new_owner.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    rotation.send_paid(accept, &new_owner, &[])?;

    let accepted = rotation.account()?;
    assert_eq!((accepted.owner, accepted.kind, accepted.proposal), (new_owner.pubkey(), OwnerKind::Ed25519, None));
    assert_ne!(accepted.epoch, proposed.epoch);
    assert_eq!(rotation.listed_under(&new_owner.pubkey())?, [rotation.bunker()]);
    assert_eq!(rotation.listed_under(&rotation.owner.pubkey())?, Vec::<Address>::new());

    Ok(())
}

/// A config authority that proposes a victim's key never lists the bunker under it. An accept that
/// another key signs fails, and the victim's key account does not exist. Only the victim's own
/// accept lists the bunker.
#[test]
fn listing_a_bunker_under_a_key_that_did_not_sign_fails_at_accept_owner() -> Tested {
    let mut rotation = Rotation::new()?;
    let (victim, attacker) = (Keypair::new(), Keypair::new());
    let proposal = rotation.proposal_of(&victim.pubkey());

    rotation.send_as_cold(rotation.propose(&proposal))?;
    assert_eq!(rotation.listed_under(&victim.pubkey())?, Vec::<Address>::new());
    let before = rotation.account()?;

    let in_place = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&attacker.pubkey()))?;
    assert!(refused_with(rotation.send(in_place, &[&attacker]), NEW_OWNER_UNPROVEN));
    let unsigned = rotation.accept(&rotation.relayer.pubkey(), &proposal, None)?;
    assert!(refused_with(rotation.send(unsigned, &[]), NEW_OWNER_UNPROVEN));

    assert!(rotation.svm.get_account(&support::owner_key(OWNER_ED25519, &victim.pubkey())).is_none());
    assert_eq!(rotation.account()?, before);

    let signed = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&victim.pubkey()))?;
    rotation.send(signed, &[&victim])?;
    assert_eq!(rotation.listed_under(&victim.pubkey())?, [rotation.bunker()]);

    Ok(())
}

/// An accept that names a key other than the proposed one finds no proposal, even when that key
/// signs.
#[test]
fn an_accept_by_another_key_than_the_proposed_one_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let (proposed, other) = (Keypair::new(), Keypair::new());
    let proposal = rotation.proposal_of(&proposed.pubkey());
    rotation.send_as_cold(rotation.propose(&proposal))?;

    let as_other = Proposal { owner: other.pubkey(), ..proposal };
    let accept = rotation.accept(&rotation.relayer.pubkey(), &as_other, Some(&other.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&other]), NO_OWNER_PROPOSAL));

    let other_expiry = Proposal { expires_at: proposal.expires_at.saturating_add(1), ..proposal };
    let accept = rotation.accept(&rotation.relayer.pubkey(), &other_expiry, Some(&proposed.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&proposed]), NO_OWNER_PROPOSAL));
    assert_eq!(rotation.account()?.owner, rotation.owner.pubkey());

    Ok(())
}

/// A proposal stops at its expiry. A proposal may not expire later than seven days after it, or
/// before it.
#[test]
fn an_accept_after_the_expiry_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let new_owner = Keypair::new();
    let now = rotation.now();

    let too_long = Proposal {
        expires_at: now.saturating_add(LONGEST_PROPOSAL_SECONDS + 1),
        ..rotation.proposal_of(&new_owner.pubkey())
    };
    assert!(refused_with(rotation.send_as_cold(rotation.propose(&too_long)), PROPOSAL_EXPIRY));
    let past = Proposal { expires_at: now, ..too_long };
    assert!(refused_with(rotation.send_as_cold(rotation.propose(&past)), PROPOSAL_EXPIRY));

    let proposal = Proposal { expires_at: now.saturating_add(LONGEST_PROPOSAL_SECONDS), ..too_long };
    rotation.send_as_cold(rotation.propose(&proposal))?;
    rotation.warp_to(proposal.expires_at)?;
    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&new_owner]), PROPOSAL_EXPIRY));

    rotation.warp_to(proposal.expires_at.saturating_sub(1))?;
    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    rotation.send(accept, &[&new_owner])?;

    Ok(())
}

/// Each admin call moves the epoch that the proposal binds, so it cancels the proposal.
#[test]
fn an_accept_after_another_admin_call_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let new_owner = Keypair::new();
    let proposal = rotation.proposal_of(&new_owner.pubkey());
    rotation.send_as_cold(rotation.propose(&proposal))?;

    rotation.send_as_cold(rotation.configure(86_400))?;
    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&new_owner]), NO_OWNER_PROPOSAL));

    Ok(())
}

/// A cancel clears the proposal. A cancel with no proposal is refused.
#[test]
fn an_accept_after_a_cancel_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let new_owner = Keypair::new();
    let proposal = rotation.proposal_of(&new_owner.pubkey());
    assert!(refused_with(rotation.send_as_cold(rotation.cancel_proposal()), NO_OWNER_PROPOSAL));
    rotation.send_as_cold(rotation.propose(&proposal))?;

    rotation.send_as_cold(rotation.cancel_proposal())?;
    assert_eq!(rotation.account()?.proposal, None);
    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&new_owner]), NO_OWNER_PROPOSAL));

    Ok(())
}

/// A second proposal replaces the first, so only the second accepts.
#[test]
fn a_new_proposal_replaces_the_old_one() -> Tested {
    let mut rotation = Rotation::new()?;
    let (first, second) = (Keypair::new(), Keypair::new());
    let [proposed_first, proposed_second] = [&first, &second].map(|key| rotation.proposal_of(&key.pubkey()));
    rotation.send_as_cold(rotation.propose(&proposed_first))?;
    rotation.send_as_cold(rotation.propose(&proposed_second))?;

    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposed_first, Some(&first.pubkey()))?;
    assert!(refused_with(rotation.send(accept, &[&first]), NO_OWNER_PROPOSAL));
    let accept = rotation.accept(&rotation.relayer.pubkey(), &proposed_second, Some(&second.pubkey()))?;
    rotation.send(accept, &[&second])?;

    Ok(())
}

/// Only the admin authority proposes, and a proposal of the current owner is refused.
#[test]
fn a_propose_that_no_admin_signs_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let stranger = Keypair::new();
    let proposal = rotation.proposal_of(&stranger.pubkey());

    let by_stranger = rotation.propose_by(&stranger.pubkey(), &proposal);
    assert!(refused_with(rotation.send(by_stranger, &[&stranger]), WRONG_AUTHORITY));
    let same_owner = rotation.proposal_of(&rotation.owner.pubkey());
    assert!(refused_with(rotation.send_as_cold(rotation.propose(&same_owner)), NO_OWNER_CHANGE));
    assert_eq!(rotation.account()?.proposal, None);

    Ok(())
}

/// The accept closes a named signature buffer to its payer. An Ed25519 accept reads no buffer, so
/// it refuses one, and a buffer of another writer keeps its lamports.
#[test]
fn an_ed25519_accept_that_names_a_signature_buffer_fails() -> Tested {
    let mut rotation = Rotation::new()?;
    let (new_owner, writer) = (Keypair::new(), Keypair::new());
    rotation.svm.airdrop(&writer.pubkey(), SOL).map_err(debug)?;
    let buffer = support::signature_buffer_of(&rotation.bunker(), &writer.pubkey());
    let write = support::write_signature_buffer(&rotation.bunker(), &writer.pubkey(), OWNER_ED25519, &[1; 64]);
    rotation.send_paid(write, &writer, &[])?;
    let proposal = rotation.proposal_of(&new_owner.pubkey());
    rotation.send_as_cold(rotation.propose(&proposal))?;

    let mut accept = rotation.accept(&rotation.relayer.pubkey(), &proposal, Some(&new_owner.pubkey()))?;
    *accept.accounts.last_mut().ok_or("no buffer")? = AccountMeta::new(buffer, false);
    let lamports = rotation.svm.get_account(&buffer).ok_or("no buffer")?.lamports;
    assert!(refused_with(rotation.send(accept, &[&new_owner]), WRONG_SIGNATURE_BUFFER));
    assert_eq!(rotation.svm.get_account(&buffer).map(|account| account.lamports), Some(lamports));

    Ok(())
}

/// An ML-DSA-44 proposal takes the accept text's signature. An accept that only signs the
/// transaction with the 32 bytes of the owner refuses it, and so does one that sends a text
/// signature for an Ed25519 proposal.
#[test]
fn each_kind_proves_only_with_its_own_proof() -> Tested {
    let mut rotation = Rotation::new()?;
    let key = Keypair::new();
    let as_ml_dsa_44 = Proposal { kind: OWNER_ML_DSA_44, ..rotation.proposal_of(&key.pubkey()) };
    rotation.send_as_cold(rotation.propose(&as_ml_dsa_44))?;
    let ed25519_owner_key = support::owner_key(OWNER_ED25519, &key.pubkey());

    let mut signed = rotation.accept(&rotation.relayer.pubkey(), &as_ml_dsa_44, Some(&key.pubkey()))?;
    signed.accounts.get_mut(3).ok_or("no owner key")?.pubkey = ed25519_owner_key;
    assert!(rotation.send(signed, &[&key]).is_err());
    let signed = rotation.accept(&rotation.relayer.pubkey(), &as_ml_dsa_44, Some(&key.pubkey()))?;
    assert!(rotation.send(signed, &[&key]).is_err());

    let as_ed25519 = rotation.proposal_of(&key.pubkey());
    rotation.send_as_cold(rotation.propose(&as_ed25519))?;
    let mut by_text = rotation.accept(&rotation.relayer.pubkey(), &as_ed25519, None)?;
    let source = OwnerSignatureSource::Args(OwnerSignatureArgs { kind: OWNER_ED25519, bytes: &[1; 64] });
    let args = bunker::AcceptOwnerArgs {
        owner: as_ed25519.owner,
        owner_kind: as_ed25519.kind,
        expires_at: as_ed25519.expires_at,
        signature: Some(source),
    };
    by_text.data = bunker::instruction::AcceptOwner { args }.data();
    assert!(refused_with(rotation.send(by_text, &[]), NEW_OWNER_UNPROVEN));
    assert_eq!(rotation.account()?.owner, rotation.owner.pubkey());

    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
