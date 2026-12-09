//! The bunker and the registry in LiteSVM, and the `open` that labels the vault in its book.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id};
use anchor_v2_testing::litesvm::LiteSVM;
use bunker::{BUNKER_SEED, VAULT_SEED};
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};

const BUNKER: &[u8] = include_bytes!("../../../target/deploy/bunker.so");
const REGISTRY_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/registry.so");
pub const REGISTRY: Address = Address::new_from_array(sdp_intents_spec::REGISTRY_PROGRAM.0);
pub const SLOT_HASHES: Address = Address::from_str_const("SysvarS1otHashes111111111111111111111111111");

/// LiteSVM with the bunker, and the registry that `open` calls.
pub fn svm() -> Result<LiteSVM, String> {
    let mut svm = LiteSVM::new();
    svm.add_program(bunker::ID, BUNKER).map_err(|error| format!("{error:?}"))?;
    svm.add_program(REGISTRY, REGISTRY_PROGRAM).map_err(|error| format!("{error:?}"))?;

    Ok(svm)
}

pub fn pda(seed: &[u8], owner: &Address) -> Address {
    Address::find_program_address(&[seed, owner.as_ref()], &bunker::ID).0
}

/// The vault's own book: the registry's list of the empty name.
pub fn book(owner: &Address) -> Address {
    let vault = pda(VAULT_SEED, owner);

    Address::find_program_address(&[LABELS_SEED, vault.as_ref(), &OWN_BOOK_NAME_HASH], &REGISTRY).0
}

/// The account in the place of the owner's key account, for an owner kind that stores no key.
pub fn no_owner_key() -> AccountMeta {
    AccountMeta::new_readonly(bunker::ID, false)
}

/// `open` of an Ed25519 owner.
pub fn open(payer: &Address, owner: &Address) -> Instruction {
    open_of_kind(payer, owner, bunker::OWNER_ED25519, no_owner_key())
}

pub fn open_of_kind(payer: &Address, owner: &Address, kind: u8, owner_key: AccountMeta) -> Instruction {
    let accounts = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new(pda(BUNKER_SEED, owner), false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
        AccountMeta::new_readonly(SLOT_HASHES, false),
        AccountMeta::new_readonly(pda(VAULT_SEED, owner), false),
        AccountMeta::new(book(owner), false),
        AccountMeta::new_readonly(REGISTRY, false),
        owner_key,
    ];
    let data = [&discriminator("open")[..], owner.as_ref(), &[kind]].concat();

    Instruction { program_id: bunker::ID, accounts, data }
}

pub fn discriminator(name: &str) -> [u8; 8] {
    let digest = anchor_lang::sha256(format!("global:{name}").as_bytes());
    let [discriminator, ..] = digest.as_chunks::<8>().0 else { return [0; 8] };

    *discriminator
}
