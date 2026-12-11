//! An ML-DSA-44 owner. Its key registers in three calls of one v1 transaction, its bunker opens
//! over the full key account, and the bunker verifies its cancel text with the prepared key in that
//! account. The registry's tests run its execute
//! (`programs/registry/tests/registry/squads/ml_dsa_44.rs`). The measuring test prints the compute
//! and the sizes.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer, VersionedMessage, VersionedTransaction};
use bunker::{OwnerSignatureSource, OWNER_ED25519, OWNER_KEY_SEED, OWNER_ML_DSA_44};
use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes, Signer as _};
use sdp_intents_bunker_text::offchain::v1_wire;
use sdp_intents_bunker_text::{bunker_accept_owner_text, bunker_cancel_text, owned_bunkers, BunkerNonces, CancelScope};
use sdp_intents_owner_schemes::OwnerKind;
use solana_message::v1::{Message as V1Message, TransactionConfig};

mod support;

const SOL: u64 = 1_000_000_000;
const COMPUTE_LIMIT: u32 = 1_400_000;
/// A v1 transaction with no limit may load no account data.
const LOADED_DATA_LIMIT: u32 = 4 * 1_048_576;
const KEY_LEN: usize = 1_312;
const KEY_ACCOUNT_LEN: usize = 21_864;
const SIGNATURE_LEN: usize = 2_420;

const WRONG_SIGNATURE: u32 = 6002;
const BAD_ENVELOPE: u32 = 6013;
const WRONG_OWNER_KIND: u32 = 6014;
const WRONG_KEY_ACCOUNT: u32 = 6015;
const UNKNOWN_OWNER_KIND: u32 = 6016;

type Tested<T = ()> = Result<T, String>;

/// What a landed transaction cost, from LiteSVM's metadata.
struct Landed {
    compute_units: u64,
    /// The compute of each top-level bunker instruction, in order.
    bunker_compute_units: Vec<u64>,
    v1_size: usize,
}

struct KeyOwner {
    public_key: [u8; KEY_LEN],
    signing_key: ml_dsa_44::PrivateKey,
}

impl KeyOwner {
    /// A fixed seed, so that each run measures the same key. It is a test fixture only.
    fn new(seed: u8) -> Self {
        let (public_key, signing_key) = ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);

        Self { public_key: public_key.into_bytes(), signing_key }
    }

    fn owner(&self) -> Address {
        Address::new_from_array(anchor_lang::sha256(&self.public_key))
    }

    fn key_account(&self) -> Address {
        key_account(OWNER_ML_DSA_44, &self.owner())
    }

    /// The first call creates the account with the key. Each later call only grows it.
    fn register_call(&self, first: bool) -> Instruction {
        let key: &[u8] = if first { &self.public_key } else { &[] };
        let args = bunker::RegisterKeyArgs { kind: OWNER_ML_DSA_44, key_hash: self.owner().to_bytes(), key };

        register_instruction(&self.key_account(), args)
    }

    fn register_calls(&self) -> [Instruction; 3] {
        [self.register_call(true), self.register_call(false), self.register_call(false)]
    }

    fn sign(&self, message: &[u8]) -> Tested<[u8; SIGNATURE_LEN]> {
        self.signing_key.try_sign_with_seed(&[7; 32], message, &[]).map_err(debug)
    }
}

/// `open` of the first bunker of `owner` as `kind`, with a signature of the same kind and no
/// envelope. `open` writes the key account, so it goes writable.
fn open_of(owner: &Address, kind: u8, signature: &[u8], owner_key: AccountMeta) -> Instruction {
    let args = bunker::OpenArgs {
        owner: *owner,
        kind,
        envelope: Vec::new(),
        signature: bunker::OwnerSignatureArgs { kind, bytes: signature },
    };

    support::open_with(&payer(), args, AccountMeta { is_writable: true, ..owner_key })
}

fn key_account(kind: u8, owner: &Address) -> Address {
    Address::find_program_address(&[OWNER_KEY_SEED, &[kind], owner.as_ref()], &bunker::ID).0
}

fn register_instruction(key_account: &Address, args: bunker::RegisterKeyArgs<'_>) -> Instruction {
    let accounts = vec![
        AccountMeta::new(payer(), true),
        AccountMeta::new(*key_account, false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];

    Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::RegisterKey { args }.data() }
}

/// The relayer pays every transaction. Its key is fixed, so the instructions can name it.
fn payer() -> Address {
    relayer().pubkey()
}

fn relayer() -> Keypair {
    Keypair::new_from_array([3; 32])
}

/// A bunker of an ML-DSA-44 owner in LiteSVM, and the relayer that sends its calls.
struct Bunker {
    svm: LiteSVM,
    relayer: Keypair,
    owner: KeyOwner,
}

impl Bunker {
    fn new(seed: u8) -> Tested<Self> {
        let mut svm = support::svm()?;
        let relayer = relayer();
        svm.airdrop(&relayer.pubkey(), 10 * SOL).map_err(debug)?;

        Ok(Self { svm, relayer, owner: KeyOwner::new(seed) })
    }

    /// Registers the key, opens the bunker, and gives the vault rent for its scope.
    fn opened(seed: u8) -> Tested<Self> {
        let mut bunker = Self::new(seed)?;
        let calls = bunker.owner.register_calls();
        bunker.send(&calls).map_err(debug)?;
        bunker.send(&[bunker.open()?]).map_err(debug)?;
        bunker.svm.airdrop(&bunker.vault_address(), SOL).map_err(debug)?;

        Ok(bunker)
    }

    fn bunker_address(&self) -> Address {
        support::bunker_of(&self.owner.owner())
    }

    fn vault_address(&self) -> Address {
        support::vault_of(&self.owner.owner())
    }

    fn key_meta(&self) -> AccountMeta {
        AccountMeta::new_readonly(self.owner.key_account(), false)
    }

    /// `open` with the owner's signature of its open text.
    fn open(&self) -> Tested<Instruction> {
        let signature = self.owner.sign(support::open_text(&self.owner.owner()).as_bytes())?;

        Ok(open_of(&self.owner.owner(), OWNER_ML_DSA_44, &signature, self.key_meta()))
    }

    fn nonces(&self) -> Tested<BunkerNonces> {
        let account = self.svm.get_account(&self.bunker_address()).ok_or("no bunker")?;
        let epoch = *account.data.get(42..74).and_then(|bytes| bytes.first_chunk::<32>()).ok_or("no epoch")?;
        let (lanes, _) = account.data.get(74..330).ok_or("no lanes")?.as_chunks::<32>();

        Ok(BunkerNonces { epoch, lanes: <[[u8; 32]; 8]>::try_from(lanes).map_err(debug)? })
    }

    fn vault(&self) -> sdp_intents_spec::Address {
        sdp_intents_spec::Address(self.vault_address().to_bytes())
    }

    /// The raw cancel text of every text, as the bunker renders it.
    fn cancel_text(&self) -> Tested<String> {
        Ok(bunker_cancel_text("mainnet", &self.vault(), &CancelScope::All(self.nonces()?.epoch_nonce())))
    }

    fn cancel(&self, signature: &[u8]) -> Instruction {
        self.cancel_with(signature, OWNER_ML_DSA_44, Vec::new(), self.key_meta())
    }

    fn cancel_with(&self, signature: &[u8], kind: u8, envelope: Vec<u8>, owner_key: AccountMeta) -> Instruction {
        let args = bunker::CancelArgs {
            vault_index: 0,
            lane: None,
            envelope,
            signature: bunker::OwnerSignatureArgs { kind, bytes: signature },
        };
        let accounts = vec![
            AccountMeta::new(self.bunker_address(), false),
            AccountMeta::new_readonly(self.vault_address(), false),
            owner_key,
        ];

        Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::Cancel { args }.data() }
    }

    fn signed_cancel(&self) -> Tested<Instruction> {
        Ok(self.cancel(&self.owner.sign(self.cancel_text()?.as_bytes())?))
    }

    /// Sends `instructions` in one v1 transaction that the relayer pays and signs. A failure is the
    /// bunker's error code, or `None` for an error of another kind.
    fn send(&mut self, instructions: &[Instruction]) -> Result<Landed, Option<u32>> {
        self.send_or_refusal(instructions).map_err(|refusal| custom_code(&refusal))
    }

    fn send_or_refusal(&mut self, instructions: &[Instruction]) -> Result<Landed, String> {
        let create_keys = support::create_keys(instructions);

        self.send_signed(instructions, &create_keys.iter().collect::<Vec<_>>())
    }

    /// Sends `instructions` signed by the relayer and `signers`.
    fn send_signed(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> Result<Landed, String> {
        let config = TransactionConfig::empty()
            .with_compute_unit_limit(COMPUTE_LIMIT)
            .with_loaded_accounts_data_size_limit(LOADED_DATA_LIMIT);
        let message = V1Message::try_compile_with_config(&payer(), instructions, self.svm.latest_blockhash(), config)
            .map_err(debug)?;
        let message = VersionedMessage::V1(message);
        let v1_size = v1_size(&message);

        let signers: Vec<&Keypair> = core::iter::once(&self.relayer).chain(signers.iter().copied()).collect();
        let transaction = VersionedTransaction::try_new(message, &signers).map_err(debug)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(|meta| landed(&meta, v1_size)).map_err(|failed| debug(failed.err))
    }

    /// Writes the key account as `edit` changes it.
    fn edit_key_account(&mut self, edit: impl FnOnce(&mut solana_account::Account)) -> Tested {
        let address = self.owner.key_account();
        let mut account: solana_account::Account = self.svm.get_account(&address).ok_or("no key account")?;
        edit(&mut account);

        self.svm.set_account(address, account).map_err(debug)
    }
}

/// A v1 transaction writes one 64-byte signature for each required signer, with no length prefix.
fn v1_size(message: &VersionedMessage) -> usize {
    let signers = usize::from(message.header().num_required_signatures);

    message.serialize().len().saturating_add(signers.saturating_mul(64))
}

fn landed(meta: &TransactionMetadata, v1_size: usize) -> Landed {
    let prefix = format!("Program {} consumed ", bunker::ID);
    let bunker_compute_units =
        meta.logs.iter().filter_map(|line| line.strip_prefix(&prefix)?.split_once(' ')?.0.parse().ok()).collect();

    Landed { compute_units: meta.compute_units_consumed, bunker_compute_units, v1_size }
}

#[test]
#[allow(clippy::print_stdout, reason = "the test reports the measured compute and sizes")]
fn a_registered_key_signs_a_cancel() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let calls = bunker.owner.register_calls();
    let registered = bunker.send(&calls).map_err(debug)?;
    let opened = bunker.send(&[bunker.open()?]).map_err(debug)?;
    let ed25519_opened = bunker.send(&[support::open(&payer(), &Keypair::new())]).map_err(debug)?;
    let key_account = bunker.svm.get_account(&bunker.owner.key_account()).ok_or("no key account")?;
    assert_eq!(key_account.owner, bunker::ID);
    assert_eq!(key_account.data.len(), KEY_ACCOUNT_LEN + 32);
    assert_eq!(key_account.data.get(..8), Some([1, OWNER_ML_DSA_44, 0, 0, 0, 0, 0, 0].as_slice()));
    assert_eq!(key_account.data.get(8..1_320), Some(bunker.owner.public_key.as_slice()));

    let before = bunker.nonces()?;
    let cancel = bunker.signed_cancel()?;
    let cancelled = bunker.send(std::slice::from_ref(&cancel)).map_err(debug)?;
    assert_ne!(bunker.nonces()?.epoch, before.epoch);
    assert_eq!(bunker.send(&[cancel]).err(), Some(Some(WRONG_SIGNATURE)));

    println!(
        "MEASURE register_key: {:?} CU by call, {} CU in all, {} B as v1",
        registered.bunker_compute_units, registered.compute_units, registered.v1_size
    );
    println!(
        "MEASURE ML-DSA-44 cancel: {:?} CU in the bunker, {} CU in all, {} B as v1",
        cancelled.bunker_compute_units, cancelled.compute_units, cancelled.v1_size
    );
    println!(
        "MEASURE ML-DSA-44 open: {:?} CU in the bunker, {} CU in all, {} B as v1",
        opened.bunker_compute_units, opened.compute_units, opened.v1_size
    );
    println!(
        "MEASURE Ed25519 open: {:?} CU in the bunker, {} CU in all, {} B as v1",
        ed25519_opened.bunker_compute_units, ed25519_opened.compute_units, ed25519_opened.v1_size
    );

    Ok(())
}

#[test]
fn a_signature_of_another_key_or_text_is_refused() -> Tested {
    let mut bunker = Bunker::opened(42)?;
    let text = bunker.cancel_text()?;

    let other_key = KeyOwner::new(43).sign(text.as_bytes())?;
    assert_eq!(bunker.send(&[bunker.cancel(&other_key)]).err(), Some(Some(WRONG_SIGNATURE)));

    let mut flipped = bunker.owner.sign(text.as_bytes())?;
    flipped[100] ^= 1;
    assert_eq!(bunker.send(&[bunker.cancel(&flipped)]).err(), Some(Some(WRONG_SIGNATURE)));

    let other_text = bunker.owner.sign(format!("{text}.").as_bytes())?;
    assert_eq!(bunker.send(&[bunker.cancel(&other_text)]).err(), Some(Some(WRONG_SIGNATURE)));
    assert_eq!(bunker.send(&[bunker.cancel(&[0; 64])]).err(), Some(Some(WRONG_SIGNATURE)));

    Ok(())
}

/// Only the owner's signature of its own open text opens its bunker. A signature of another key,
/// of another bunker's open text, of another network's open text, or of another kind fails.
#[test]
fn an_open_needs_the_owners_signature_of_its_open_text() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let calls = bunker.owner.register_calls();
    bunker.send(&calls).map_err(debug)?;
    let owner = bunker.owner.owner();
    let other = KeyOwner::new(43);
    let signatures = [
        other.sign(support::open_text(&owner).as_bytes())?,
        bunker.owner.sign(support::open_text(&other.owner()).as_bytes())?,
        bunker.owner.sign(support::open_text_on("devnet", &owner).as_bytes())?,
    ];

    for signature in signatures {
        let open = open_of(&owner, OWNER_ML_DSA_44, &signature, bunker.key_meta());
        assert_eq!(bunker.send(&[open]).err(), Some(Some(WRONG_SIGNATURE)));
    }

    let signature = bunker.owner.sign(support::open_text(&owner).as_bytes())?;
    let args = bunker::OpenArgs {
        owner,
        kind: OWNER_ML_DSA_44,
        envelope: Vec::new(),
        signature: bunker::OwnerSignatureArgs { kind: OWNER_ED25519, bytes: &signature },
    };
    let as_ed25519 = support::open_with(&payer(), args, AccountMeta::new(bunker.owner.key_account(), false));
    assert_eq!(bunker.send(&[as_ed25519]).err(), Some(Some(WRONG_OWNER_KIND)));

    bunker.send(&[bunker.open()?]).map_err(debug)?;
    let account = bunker.svm.get_account(&bunker.bunker_address()).ok_or("no bunker")?;
    assert_eq!(account.data.get(8 + 33), Some(&OWNER_ML_DSA_44));

    Ok(())
}

/// The bunker of an ML-DSA-44 owner sits at the seed of the key's SHA-256. An Ed25519 open there
/// needs an Ed25519 signature by that hash as a key, which no one can make, so the address stays
/// the key owner's.
#[test]
fn an_ed25519_open_cannot_take_an_ml_dsa_44_owners_bunker() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let calls = bunker.owner.register_calls();
    bunker.send(&calls).map_err(debug)?;
    let owner = bunker.owner.owner();
    let squatter = Keypair::new();
    let signature = squatter.sign_message(support::open_text(&owner).as_bytes());

    let squatter_key = AccountMeta::new(support::owner_key(OWNER_ED25519, &owner), false);
    let squat = open_of(&owner, OWNER_ED25519, signature.as_ref(), squatter_key);
    assert_eq!(bunker.send(&[squat]).err(), Some(Some(WRONG_SIGNATURE)));
    assert!(bunker.svm.get_account(&bunker.bunker_address()).is_none());

    bunker.send(&[bunker.open()?]).map_err(debug)?;
    bunker.send(&[bunker.signed_cancel()?]).map_err(debug)?;

    Ok(())
}

/// A bunker opens only over a full key account, a call on a full account changes nothing, and a
/// key account that is not full refuses every verification.
#[test]
fn a_partial_key_account_opens_no_bunker_and_verifies_nothing() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let [first, second, third] = bunker.owner.register_calls();
    bunker.send(&[first, second]).map_err(debug)?;
    assert_eq!(bunker.send(&[bunker.open()?]).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    bunker.send(std::slice::from_ref(&third)).map_err(debug)?;
    let full = bunker.svm.get_account(&bunker.owner.key_account());
    bunker.send(&[third]).map_err(debug)?;
    assert_eq!(bunker.svm.get_account(&bunker.owner.key_account()), full);
    bunker.send(&[bunker.open()?]).map_err(debug)?;

    let cancel = bunker.signed_cancel()?;
    bunker.edit_key_account(|account| account.data.truncate(KEY_ACCOUNT_LEN - 64))?;
    assert_eq!(bunker.send(std::slice::from_ref(&cancel)).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    Ok(())
}

/// The key account must be the bunker's own. A copy that another program owns is refused at open
/// and at each verification.
#[test]
fn a_key_account_that_another_program_owns_is_refused() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let calls = bunker.owner.register_calls();
    bunker.send(&calls).map_err(debug)?;
    bunker.edit_key_account(|account| account.owner = support::REGISTRY)?;
    assert_eq!(bunker.send(&[bunker.open()?]).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    bunker.edit_key_account(|account| account.owner = bunker::ID)?;
    bunker.send(&[bunker.open()?]).map_err(debug)?;
    let cancel = bunker.signed_cancel()?;
    bunker.edit_key_account(|account| account.owner = support::REGISTRY)?;
    assert_eq!(bunker.send(std::slice::from_ref(&cancel)).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    Ok(())
}

/// The seeds of the key account come from the bunker's kind and owner. Another owner's full key
/// account is refused, and so is a bunker without its key account.
#[test]
fn a_key_account_at_another_seed_or_none_is_refused() -> Tested {
    let mut bunker = Bunker::opened(42)?;
    let other = KeyOwner::new(43);
    let calls = other.register_calls();
    bunker.send(&calls).map_err(debug)?;
    let signature = bunker.owner.sign(bunker.cancel_text()?.as_bytes())?;

    let other_key = AccountMeta::new_readonly(other.key_account(), false);
    let at_another_seed = bunker.cancel_with(&signature, OWNER_ML_DSA_44, Vec::new(), other_key);
    assert!(bunker.send_or_refusal(&[at_another_seed]).err().is_some_and(|refusal| refusal.contains("InvalidSeeds")));

    let without_key = bunker.cancel_with(&signature, OWNER_ML_DSA_44, Vec::new(), support::no_owner_key());
    assert_eq!(bunker.send(&[without_key]).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    let third = KeyOwner::new(44);
    let third_signature = third.sign(support::open_text(&third.owner()).as_bytes())?;
    let other_key = AccountMeta::new_readonly(other.key_account(), false);
    let other_open = open_of(&third.owner(), OWNER_ML_DSA_44, &third_signature, other_key);
    assert!(bunker.send_or_refusal(&[other_open]).err().is_some_and(|refusal| refusal.contains("InvalidSeeds")));
    bunker.send(&[bunker.cancel(&signature)]).map_err(debug)?;

    Ok(())
}

/// The kind of the signature must be the kind that the bunker records, and `open` takes the key
/// account only for a kind that stores its key.
#[test]
fn a_request_that_names_another_kind_is_refused() -> Tested {
    let mut bunker = Bunker::opened(42)?;
    let signature = bunker.owner.sign(bunker.cancel_text()?.as_bytes())?;
    let as_ed25519 = bunker.cancel_with(&signature, OWNER_ED25519, Vec::new(), bunker.key_meta());
    assert_eq!(bunker.send(&[as_ed25519]).err(), Some(Some(WRONG_OWNER_KIND)));

    let ed25519_owner = Keypair::new();
    let ed25519_open = support::open(&payer(), &ed25519_owner);
    bunker.send(&[ed25519_open]).map_err(debug)?;
    let ed25519_bunker = support::bunker_of(&ed25519_owner.pubkey());
    let vault = sdp_intents_spec::Address(support::vault_of(&ed25519_owner.pubkey()).to_bytes());
    let account = bunker.svm.get_account(&ed25519_bunker).ok_or("no Ed25519 bunker")?;
    let epoch = *account.data.get(42..74).and_then(|bytes| bytes.first_chunk::<32>()).ok_or("no epoch")?;
    let text = bunker_cancel_text("mainnet", &vault, &CancelScope::All(sdp_intents_bunker_text::EpochNonce(epoch)));
    let as_ml_dsa = bunker::CancelArgs {
        vault_index: 0,
        lane: None,
        envelope: Vec::new(),
        signature: bunker::OwnerSignatureArgs { kind: OWNER_ML_DSA_44, bytes: &bunker.owner.sign(text.as_bytes())? },
    };
    let accounts = vec![
        AccountMeta::new(ed25519_bunker, false),
        AccountMeta::new_readonly(support::vault_of(&ed25519_owner.pubkey()), false),
        support::no_owner_key(),
    ];
    let cancel =
        Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::Cancel { args: as_ml_dsa }.data() };
    assert_eq!(bunker.send(&[cancel]).err(), Some(Some(WRONG_OWNER_KIND)));

    let unregistered = KeyOwner::new(44);
    let signature = unregistered.sign(support::open_text(&unregistered.owner()).as_bytes())?;
    let absent_key = AccountMeta::new(unregistered.key_account(), false);
    let without_key = open_of(&unregistered.owner(), OWNER_ML_DSA_44, &signature, absent_key);
    assert_eq!(bunker.send(&[without_key]).err(), Some(Some(WRONG_KEY_ACCOUNT)));
    let unknown_key = AccountMeta::new(support::owner_key(2, &unregistered.owner()), false);
    let unknown = open_of(&unregistered.owner(), 2, &signature, unknown_key);
    assert_eq!(bunker.send(&[unknown]).err(), Some(Some(UNKNOWN_OWNER_KIND)));

    Ok(())
}

/// The off-chain message header names a 32-byte Ed25519 signer, so an ML-DSA-44 owner signs only
/// the raw text.
#[test]
fn an_offchain_envelope_is_refused_for_an_ml_dsa_44_owner() -> Tested {
    let mut bunker = Bunker::opened(42)?;
    let envelope = v1_wire(&[bunker.owner.owner().to_bytes()]);
    let signature = bunker.owner.sign(bunker.cancel_text()?.as_bytes())?;
    let enveloped = bunker.cancel_with(&signature, OWNER_ML_DSA_44, envelope, bunker.key_meta());

    assert_eq!(bunker.send(&[enveloped]).err(), Some(Some(BAD_ENVELOPE)));
    bunker.send(&[bunker.cancel(&signature)]).map_err(debug)?;

    Ok(())
}

/// `register_key` takes only a stored-key kind, and a first call only with the key that the seeds
/// name.
#[test]
fn a_registration_of_another_kind_or_key_is_refused() -> Tested {
    let mut bunker = Bunker::new(42)?;
    let owner = bunker.owner.owner();
    let ed25519 = bunker::RegisterKeyArgs { kind: OWNER_ED25519, key_hash: owner.to_bytes(), key: &[0; 32] };
    let ed25519 = register_instruction(&key_account(OWNER_ED25519, &owner), ed25519);
    assert_eq!(bunker.send(&[ed25519]).err(), Some(Some(UNKNOWN_OWNER_KIND)));

    let other = KeyOwner::new(43);
    let wrong_key =
        bunker::RegisterKeyArgs { kind: OWNER_ML_DSA_44, key_hash: owner.to_bytes(), key: &other.public_key };
    let wrong_key = register_instruction(&bunker.owner.key_account(), wrong_key);
    assert_eq!(bunker.send(&[wrong_key]).err(), Some(Some(WRONG_KEY_ACCOUNT)));
    assert_eq!(bunker.send(&[bunker.owner.register_call(false)]).err(), Some(Some(WRONG_KEY_ACCOUNT)));

    Ok(())
}

/// A sender who sees the owner's key can send the first call before the owner, or every call. The
/// owner's own three calls then continue from the account's length, and the bunker opens.
#[test]
fn a_registration_that_another_sender_began_continues() -> Tested {
    for front_run in 1..=3 {
        let mut bunker = Bunker::new(42)?;
        let calls = bunker.owner.register_calls();
        bunker.send(calls.get(..front_run).ok_or("no calls")?).map_err(debug)?;

        bunker.send(&calls).map_err(debug)?;
        let account = bunker.svm.get_account(&bunker.owner.key_account()).ok_or("no key account")?;
        assert_eq!(account.data.len(), KEY_ACCOUNT_LEN);
        bunker.send(&[bunker.open()?]).map_err(debug)?;
        bunker.send(&[bunker.signed_cancel()?]).map_err(debug)?;
    }

    Ok(())
}

/// A first call that finds a key account must send the key that the account holds.
#[test]
fn a_first_call_with_another_key_than_the_stored_one_is_refused() -> Tested {
    let mut bunker = Bunker::new(42)?;
    bunker.send(&[bunker.owner.register_call(true)]).map_err(debug)?;
    let other = KeyOwner::new(43);
    let args = bunker::RegisterKeyArgs {
        kind: OWNER_ML_DSA_44,
        key_hash: bunker.owner.owner().to_bytes(),
        key: &other.public_key,
    };
    let other_key = register_instruction(&bunker.owner.key_account(), args);
    let before = bunker.svm.get_account(&bunker.owner.key_account());

    assert_eq!(bunker.send(&[other_key]).err(), Some(Some(WRONG_KEY_ACCOUNT)));
    assert_eq!(bunker.svm.get_account(&bunker.owner.key_account()), before);

    Ok(())
}

fn custom_code(error: &str) -> Option<u32> {
    let (_, rest) = error.split_once("Custom(")?;
    let (code, _) = rest.split_once(')')?;

    code.parse().ok()
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Each open of an ML-DSA-44 owner grows its key account by one bunker. The key still verifies.
#[test]
fn the_key_account_lists_each_bunker_that_the_key_opens() -> Tested {
    let mut bunker = Bunker::opened(42)?;
    let second_key = Keypair::new();
    let text = support::open_text_at(bunker::CLUSTER, &second_key.pubkey());
    let signature = bunker.owner.sign(text.as_bytes())?;
    let args = bunker::OpenArgs {
        owner: bunker.owner.owner(),
        kind: OWNER_ML_DSA_44,
        envelope: Vec::new(),
        signature: bunker::OwnerSignatureArgs { kind: OWNER_ML_DSA_44, bytes: &signature },
    };
    let key_meta = AccountMeta::new(bunker.owner.key_account(), false);
    let second = support::open_with_key(&payer(), &second_key.pubkey(), args, key_meta);
    bunker.send_signed(&[second], &[&second_key])?;

    let key_account = bunker.svm.get_account(&bunker.owner.key_account()).ok_or("no key account")?;
    let listed = owned_bunkers(&key_account.data, OwnerKind::MlDsa44).map_err(debug)?;
    let second_bunker = support::bunker_at(&second_key.pubkey());
    let spec = |address: Address| sdp_intents_spec::Address(address.to_bytes());
    assert_eq!(listed, [spec(bunker.bunker_address()), spec(second_bunker)]);
    assert_eq!(key_account.data.len(), KEY_ACCOUNT_LEN + 64);
    assert_eq!(key_account.lamports, bunker.svm.minimum_balance_for_rent_exemption(key_account.data.len()));
    bunker.send(&[bunker.signed_cancel()?]).map_err(debug)?;

    Ok(())
}

const NO_OWNER_PROPOSAL: u32 = 6026;

/// A rotation of an ML-DSA-44 bunker to the ML-DSA-44 key of `next`, which the config authority
/// `cold` proposes. The proposal expires in one hour.
struct Rotation {
    bunker: Bunker,
    next: KeyOwner,
    cold: Keypair,
    expires_at: u64,
}

impl Rotation {
    /// Opens the bunker, registers the next key when `register` says so, and proposes it.
    fn proposed(register: bool) -> Tested<Self> {
        let mut bunker = Bunker::opened(42)?;
        let next = KeyOwner::new(43);
        if register {
            bunker.send(&next.register_calls()).map_err(debug)?;
        }

        let cold = Keypair::new();
        let address = bunker.bunker_address();
        let mut account: solana_account::Account = bunker.svm.get_account(&address).ok_or("no bunker")?;
        let at = 8 + sdp_intents_bunker_text::BUNKER_CONFIG_AUTHORITY_OFFSET;
        account.data.get_mut(at..at + 32).ok_or("short bunker")?.copy_from_slice(cold.pubkey().as_ref());
        bunker.svm.set_account(address, account).map_err(debug)?;

        let now = u64::try_from(bunker.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).map_err(debug)?;
        let mut rotation = Self { bunker, next, cold, expires_at: now.saturating_add(3_600) };
        let cold = rotation.cold.insecure_clone();
        rotation.bunker.send_signed(&[rotation.propose()], &[&cold])?;

        Ok(rotation)
    }

    fn propose(&self) -> Instruction {
        let args = bunker::ProposeOwnerArgs {
            vault_index: 0,
            owner: self.next.owner(),
            owner_kind: OWNER_ML_DSA_44,
            expires_at: self.expires_at,
        };
        let accounts = vec![
            AccountMeta::new(self.bunker.bunker_address(), false),
            AccountMeta::new_readonly(self.cold.pubkey(), true),
        ];

        Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::ProposeOwner { args }.data() }
    }

    fn account(&self) -> Tested<sdp_intents_bunker_text::BunkerHeaderV1> {
        let data = self.bunker.svm.get_account(&self.bunker.bunker_address()).ok_or("no bunker")?.data;

        Ok(*sdp_intents_bunker_text::BunkerAccount::parse(&data).map_err(debug)?.header())
    }

    /// The accept text of the stored proposal of `bunker`.
    fn accept_text(&self, bunker: &Address) -> Tested<String> {
        let commitment = self.account()?.owner_proposal;

        Ok(bunker_accept_owner_text(bunker::CLUSTER, &sdp_intents_spec::Address(bunker.to_bytes()), &commitment))
    }

    fn accept(&self, signature: OwnerSignatureSource<'_>, buffer: Option<Address>) -> Instruction {
        let args = bunker::AcceptOwnerArgs {
            owner: self.next.owner(),
            owner_kind: OWNER_ML_DSA_44,
            expires_at: self.expires_at,
            signature: Some(signature),
        };
        let no_account = AccountMeta::new_readonly(bunker::ID, false);
        let accounts = vec![
            AccountMeta::new(self.bunker.bunker_address(), false),
            AccountMeta::new(payer(), true),
            AccountMeta::new(self.bunker.owner.key_account(), false),
            AccountMeta::new(self.next.key_account(), false),
            AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
            no_account.clone(),
            buffer.map_or(no_account, |buffer| AccountMeta::new(buffer, false)),
        ];

        Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::AcceptOwner { args }.data() }
    }

    fn accept_signed(&self, signature: &[u8]) -> Instruction {
        let source = OwnerSignatureSource::Args(bunker::OwnerSignatureArgs { kind: OWNER_ML_DSA_44, bytes: signature });

        self.accept(source, None)
    }

    fn listed(&self, owner: &KeyOwner) -> Tested<Vec<sdp_intents_spec::Address>> {
        let account = self.bunker.svm.get_account(&owner.key_account()).ok_or("no key account")?;

        Ok(owned_bunkers(&account.data, OwnerKind::MlDsa44).map_err(debug)?.to_vec())
    }
}

/// The proposed ML-DSA-44 key signs the accept text. The bunker moves to it from the old key's list,
/// and the proposal clears.
#[test]
fn an_ml_dsa_44_owner_accepts_with_its_signature_of_the_accept_text() -> Tested {
    let mut rotation = Rotation::proposed(true)?;
    let bunker = rotation.bunker.bunker_address();
    let signature = rotation.next.sign(rotation.accept_text(&bunker)?.as_bytes())?;

    rotation.bunker.send(&[rotation.accept_signed(&signature)]).map_err(debug)?;

    let header = rotation.account()?;
    assert_eq!((header.owner, header.owner_kind), (rotation.next.owner().to_bytes(), OWNER_ML_DSA_44));
    assert_eq!(header.owner_proposal, [0; 32]);
    let listed = sdp_intents_spec::Address(bunker.to_bytes());
    assert_eq!(rotation.listed(&rotation.next)?, [listed]);
    assert_eq!(rotation.listed(&rotation.bunker.owner)?, []);

    Ok(())
}

/// The payer writes the 2,420-byte signature to its buffer first, and the accept reads and closes it.
#[test]
fn an_ml_dsa_44_accept_reads_its_signature_from_the_payers_buffer() -> Tested {
    let mut rotation = Rotation::proposed(true)?;
    let bunker = rotation.bunker.bunker_address();
    let signature = rotation.next.sign(rotation.accept_text(&bunker)?.as_bytes())?;
    let buffer = support::signature_buffer_of(&bunker, &payer());

    let write = support::write_signature_buffer(&bunker, &payer(), OWNER_ML_DSA_44, &signature);
    rotation.bunker.send(&[write]).map_err(debug)?;
    rotation.bunker.send(&[rotation.accept(OwnerSignatureSource::Buffer, Some(buffer))]).map_err(debug)?;

    assert_eq!(rotation.account()?.owner, rotation.next.owner().to_bytes());
    assert!(rotation.bunker.svm.get_account(&buffer).is_none_or(|account| account.lamports == 0));

    Ok(())
}

/// A signature of the accept text of another bunker is refused. The commitment clears on accept, so
/// the same accept sent again, with the new owner's key account in the old one's place, finds no
/// proposal.
#[test]
fn an_accept_text_for_another_bunker_or_replayed_after_accept_fails() -> Tested {
    let mut rotation = Rotation::proposed(true)?;
    let bunker = rotation.bunker.bunker_address();

    let other_bunker = rotation.next.sign(rotation.accept_text(&Keypair::new().pubkey())?.as_bytes())?;
    let refused = rotation.bunker.send(&[rotation.accept_signed(&other_bunker)]).err();
    assert_eq!(refused, Some(Some(WRONG_SIGNATURE)));

    let signature = rotation.next.sign(rotation.accept_text(&bunker)?.as_bytes())?;
    let accept = rotation.accept_signed(&signature);
    rotation.bunker.send(std::slice::from_ref(&accept)).map_err(debug)?;
    let mut replay = accept;
    replay.accounts.get_mut(2).ok_or("no previous key")?.pubkey = rotation.next.key_account();
    let replayed = rotation.bunker.send_or_refusal(&[replay]).err();
    assert_eq!(replayed.as_deref().and_then(custom_code), Some(NO_OWNER_PROPOSAL), "{replayed:?}");

    Ok(())
}

/// The accept verifies with the complete key account of the proposed owner. A key that is not
/// registered, or only partly, accepts nothing.
#[test]
fn an_ml_dsa_44_accept_needs_the_complete_key_account() -> Tested {
    let mut rotation = Rotation::proposed(false)?;
    let bunker = rotation.bunker.bunker_address();
    let signature = rotation.next.sign(rotation.accept_text(&bunker)?.as_bytes())?;
    let accept = rotation.accept_signed(&signature);
    assert!(rotation.bunker.send(std::slice::from_ref(&accept)).is_err());

    let [first, second, _] = rotation.next.register_calls();
    rotation.bunker.send(&[first, second]).map_err(debug)?;
    assert_eq!(rotation.bunker.send(&[accept]).err(), Some(Some(WRONG_KEY_ACCOUNT)));
    assert_eq!(rotation.account()?.owner, rotation.bunker.owner.owner().to_bytes());

    Ok(())
}
