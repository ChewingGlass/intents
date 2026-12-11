//! The bunker and the registry in LiteSVM, and the `open` that labels the vault in its book.
//!
//! A test opens an owner's first bunker with the create key of [`create_key`], which derives from
//! the owner. So a test finds the bunker of an owner, and [`create_keys`] finds the keys that sign.

#![allow(dead_code, reason = "each test file uses a part of the support")]

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use bunker::{OpenArgs, OwnerSignatureArgs, BUNKER_SEED, OWNER_ED25519, OWNER_KEY_SEED, VAULT_SEED};
use sdp_intents_bunker_text::bunker_open_text;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};

const BUNKER: &[u8] = include_bytes!("../../../target/deploy/bunker.so");
const REGISTRY_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/registry.so");
pub const REGISTRY: Address = Address::new_from_array(sdp_intents_spec::REGISTRY_PROGRAM.0);
pub const SLOT_HASHES: Address = Address::from_str_const("SysvarS1otHashes111111111111111111111111111");

/// LiteSVM with the bunker, its unpaused pause account, and the registry that `open` calls.
pub fn svm() -> Result<LiteSVM, String> {
    let mut svm = LiteSVM::new();
    svm.add_program(bunker::ID, BUNKER).map_err(|error| format!("{error:?}"))?;
    svm.add_program(REGISTRY, REGISTRY_PROGRAM).map_err(|error| format!("{error:?}"))?;
    set_pause(&mut svm, &pause_authority().pubkey(), false)?;

    Ok(svm)
}

/// The pause authority of every test's pause account.
pub fn pause_authority() -> Keypair {
    Keypair::new_from_array([9; 32])
}

/// Writes the pause account, as `initialize_pause` and the pause authority would.
pub fn set_pause(svm: &mut LiteSVM, authority: &Address, paused: bool) -> Result<(), String> {
    use anchor_lang::Discriminator;

    let data = [bunker::BunkerPauseV1::DISCRIMINATOR, authority.as_ref(), &[u8::from(paused)]].concat();
    let account = solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: bunker::ID,
        executable: false,
        rent_epoch: 0,
    };

    svm.set_account(pause_address(), account).map_err(|error| format!("{error:?}"))
}

pub fn pause_address() -> Address {
    Address::new_from_array(sdp_intents_bunker_text::BUNKER_PAUSE.0)
}

/// The create key of the first bunker of `owner` in a test.
pub fn create_key(owner: &Address) -> Keypair {
    Keypair::new_from_array(anchor_lang::sha256(&[b"test create key".as_slice(), owner.as_ref()].concat()))
}

/// The bunker that `create_key` opens.
pub fn bunker_at(create_key: &Address) -> Address {
    Address::find_program_address(&[BUNKER_SEED, create_key.as_ref()], &bunker::ID).0
}

/// The vault of `bunker` at `index`.
pub fn vault_at(bunker: &Address, index: u8) -> Address {
    Address::find_program_address(&[VAULT_SEED, bunker.as_ref(), &[index]], &bunker::ID).0
}

/// The first bunker of `owner`.
pub fn bunker_of(owner: &Address) -> Address {
    bunker_at(&create_key(owner).pubkey())
}

/// Vault 0 of the first bunker of `owner`.
pub fn vault_of(owner: &Address) -> Address {
    vault_at(&bunker_of(owner), 0)
}

/// The key account of an owner of `kind`.
pub fn owner_key(kind: u8, owner: &Address) -> Address {
    Address::find_program_address(&[OWNER_KEY_SEED, &[kind], owner.as_ref()], &bunker::ID).0
}

/// The wallet lookup of `vault`.
pub fn lookup_of(vault: &Address) -> Address {
    Address::find_program_address(&[bunker::WALLET_LOOKUP_SEED, vault.as_ref()], &bunker::ID).0
}

/// The book of `vault`: the registry's list of the empty name.
pub fn book_at(vault: &Address) -> Address {
    Address::find_program_address(&[LABELS_SEED, vault.as_ref(), &OWN_BOOK_NAME_HASH], &REGISTRY).0
}

/// The book of vault 0 of the first bunker of `owner`.
pub fn book(owner: &Address) -> Address {
    book_at(&vault_of(owner))
}

/// The account in the place of the owner's key account, for an owner kind that stores no key.
pub fn no_owner_key() -> AccountMeta {
    AccountMeta::new_readonly(bunker::ID, false)
}

/// The text that the owner signs to open the bunker of `create_key` on `cluster`.
pub fn open_text_at(cluster: &str, create_key: &Address) -> String {
    let spec = |address: Address| sdp_intents_spec::Address(address.to_bytes());
    let bunker = bunker_at(create_key);

    bunker_open_text(cluster, &spec(bunker), &spec(vault_at(&bunker, 0)))
}

/// The text that the owner signs to open its first bunker on `cluster`.
pub fn open_text_on(cluster: &str, owner: &Address) -> String {
    open_text_at(cluster, &create_key(owner).pubkey())
}

/// The open text on the cluster of the tested build.
pub fn open_text(owner: &Address) -> String {
    open_text_on(bunker::CLUSTER, owner)
}

/// `open` of the first bunker of an Ed25519 owner, which signs the raw open text.
pub fn open(payer: &Address, owner: &Keypair) -> Instruction {
    open_at(payer, &create_key(&owner.pubkey()).pubkey(), owner)
}

/// `open` of the bunker of `create_key` for an Ed25519 owner, which signs the raw open text.
pub fn open_at(payer: &Address, create_key: &Address, owner: &Keypair) -> Instruction {
    let signature = owner.sign_message(open_text_at(bunker::CLUSTER, create_key).as_bytes());
    let args = OpenArgs {
        owner: owner.pubkey(),
        kind: OWNER_ED25519,
        envelope: Vec::new(),
        signature: OwnerSignatureArgs { kind: OWNER_ED25519, bytes: signature.as_ref() },
    };
    let owner_key = AccountMeta::new(self::owner_key(OWNER_ED25519, &owner.pubkey()), false);

    open_with_key(payer, create_key, args, owner_key)
}

/// `open` of the first bunker of `args.owner`. `owner_key` is the owner's key account.
pub fn open_with(payer: &Address, args: OpenArgs<'_>, owner_key: AccountMeta) -> Instruction {
    let create_key = create_key(&args.owner).pubkey();

    open_with_key(payer, &create_key, args, owner_key)
}

/// `open` of the bunker of `create_key` with `args`.
pub fn open_with_key(payer: &Address, create_key: &Address, args: OpenArgs<'_>, owner_key: AccountMeta) -> Instruction {
    let bunker = bunker_at(create_key);
    let vault = vault_at(&bunker, 0);
    let accounts = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(*create_key, true),
        AccountMeta::new(bunker, false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
        AccountMeta::new_readonly(SLOT_HASHES, false),
        AccountMeta::new_readonly(vault, false),
        AccountMeta::new(book_at(&vault), false),
        AccountMeta::new_readonly(REGISTRY, false),
        owner_key,
        AccountMeta::new(lookup_of(&vault), false),
    ];
    Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::Open { args }.data() }
}

/// The create keys of [`create_key`] that `instructions` need as signers: one for each `open` of the
/// first bunker of its owner.
pub fn create_keys(instructions: &[Instruction]) -> Vec<Keypair> {
    let open = discriminator("open");

    instructions
        .iter()
        .filter(|instruction| instruction.program_id == bunker::ID && instruction.data.starts_with(&open))
        .filter_map(|instruction| {
            let owner = instruction.data.get(8..40)?;
            let key = create_key(&Address::new_from_array(owner.try_into().ok()?));
            let signer = instruction.accounts.get(1)?;

            (signer.is_signer && signer.pubkey == key.pubkey()).then_some(key)
        })
        .collect()
}

pub fn discriminator(name: &str) -> [u8; 8] {
    let digest = anchor_lang::sha256(format!("global:{name}").as_bytes());
    let [discriminator, ..] = digest.as_chunks::<8>().0 else { return [0; 8] };

    *discriminator
}

/// The signature buffer that `writer` writes for `bunker`.
pub fn signature_buffer_of(bunker: &Address, writer: &Address) -> Address {
    let seeds: [&[u8]; 3] = [sdp_intents_bunker_text::SIGNATURE_BUFFER_SEED, bunker.as_ref(), writer.as_ref()];

    Address::find_program_address(&seeds, &bunker::ID).0
}

/// `write_signature_buffer` of `signature`, of `kind`, by `writer` for `bunker`.
pub fn write_signature_buffer(bunker: &Address, writer: &Address, kind: u8, signature: &[u8]) -> Instruction {
    let accounts = vec![
        AccountMeta::new(*writer, true),
        AccountMeta::new_readonly(*bunker, false),
        AccountMeta::new(signature_buffer_of(bunker, writer), false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];
    let signature = OwnerSignatureArgs { kind, bytes: signature };

    Instruction {
        program_id: bunker::ID,
        accounts,
        data: bunker::instruction::WriteSignatureBuffer { signature }.data(),
    }
}
