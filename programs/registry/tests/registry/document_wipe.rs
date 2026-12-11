//! The temporary `close_document_account` of a devnet build. The registry admin closes index,
//! version and buffer accounts by their discriminator, and every other account stays. A build
//! without `devnet` has no such instruction.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Discriminator};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use registry::state::version::CircuitV1;
use registry::RegistryError;
use sdp_intents_program_testing::definitions;
use sdp_intents_registry_client::LabelEntry;
use sdp_intents_spec::labels::LABELS_DISCRIMINATOR;
use sdp_intents_spec::scratch::INTENT_SCRATCH_DISCRIMINATOR;
use solana_account::Account;

use crate::client;
use crate::fixture::write_buffer;
use crate::intents::{publish_transfer, spec_address, Published};
use crate::labels::add;
use crate::svm::{failure, funded, lamports, load_devnet_registry, registry_admin, send, svm, Failure, SOL};

const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");

fn close_document_account(admin: &Address, account: &Address, recipient: &Address) -> Instruction {
    let discriminator = anchor_lang::sha256(b"global:close_document_account");
    let accounts = vec![
        AccountMeta::new_readonly(client::config_address(), false),
        AccountMeta::new_readonly(*admin, true),
        AccountMeta::new(*account, false),
        AccountMeta::new(*recipient, false),
    ];

    Instruction::new_with_bytes(registry::ID, discriminator.get(..8).unwrap_or_default(), accounts)
}

/// Writes an account of `owner` that holds `data`, for a kind that the fixture does not create.
fn set_account(svm: &mut LiteSVM, owner: Address, data: Vec<u8>) -> Result<Address, Failure> {
    let address = Address::new_unique();
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    let account = Account { lamports, data, owner, executable: false, rent_epoch: 0 };
    svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))?;

    Ok(address)
}

fn with_discriminator(discriminator: &[u8]) -> Vec<u8> {
    [discriminator, &[1; 64]].concat()
}

/// The registry build that runs after the setup.
enum Build {
    Default,
    Devnet,
}

struct Setup {
    svm: LiteSVM,
    published: Published,
    book: Address,
}

/// The token transfer documents of `chewing.glass`, and a label book of a user. A devnet build
/// refuses an implementation for mainnet, so the default build publishes them first.
fn setup(build: Build) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true)?;
    let user = funded(&mut svm, SOL)?;
    let entry = LabelEntry { address: spec_address(&Address::new_unique()), label: "USDC".into(), kind: "mint".into() };
    add(&mut svm, &user, &user.pubkey(), "", &[entry])?;
    let book = sdp_intents_registry_client::labels_address(&spec_address(&user.pubkey()), "")
        .map_err(|error| failure(error.to_string()))?;

    match build {
        Build::Default => {}
        Build::Devnet => load_devnet_registry(&mut svm)?,
    }

    Ok(Setup { svm, published, book: Address::new_from_array(book.0) })
}

impl Setup {
    /// One account of each kind that `close_document_account` closes.
    fn document_accounts(&mut self) -> Result<[Address; 6], Failure> {
        let accounts = &self.published.accounts;
        let buffer = write_buffer(&mut self.svm, &self.published.organization.authority, b"a document")?;
        let circuit = set_account(&mut self.svm, registry::ID, with_discriminator(CircuitV1::DISCRIMINATOR))?;

        Ok([
            accounts.interface_index,
            accounts.implementation_index,
            accounts.interface_version,
            accounts.implementation_version,
            circuit,
            buffer,
        ])
    }

    fn close(&mut self, signer: &Keypair, account: &Address) -> Result<(), Failure> {
        let close = close_document_account(&signer.pubkey(), account, &Address::new_unique());

        send(&mut self.svm, &[close], &[signer]).map(drop)
    }
}

#[test]
fn the_admin_takes_the_rent_of_each_document_account_and_the_organization_and_the_book_stay() {
    let mut setup = setup(Build::Devnet).unwrap();
    let documents = setup.document_accounts().unwrap();
    let kept = [setup.published.organization.address, setup.book, client::config_address()];
    let before = kept.map(|address| setup.svm.get_account(&address));
    let rent: u64 = documents.iter().map(|address| lamports(&setup.svm, address)).sum();

    let admin = registry_admin().pubkey();
    let admin_before = lamports(&setup.svm, &admin);
    let closes = documents.map(|account| close_document_account(&admin, &account, &admin));
    send(&mut setup.svm, &closes, &[&registry_admin()]).unwrap();

    assert_eq!(documents.map(|address| setup.svm.get_account(&address)), [None, None, None, None, None, None]);
    assert_eq!(lamports(&setup.svm, &admin), admin_before + rent - 5_000);
    assert_eq!(kept.map(|address| setup.svm.get_account(&address)), before);
}

#[test]
fn every_other_kind_of_account_is_refused() {
    let mut setup = setup(Build::Devnet).unwrap();
    let scratch = set_account(&mut setup.svm, registry::ID, with_discriminator(&INTENT_SCRATCH_DISCRIMINATOR)).unwrap();
    let unknown = set_account(&mut setup.svm, registry::ID, with_discriminator(&[9; 8])).unwrap();
    let empty = set_account(&mut setup.svm, registry::ID, Vec::new()).unwrap();
    let index_bytes = setup.svm.get_account(&setup.published.accounts.interface_index).unwrap().data;
    let foreign_index = set_account(&mut setup.svm, SYSTEM_PROGRAM, index_bytes).unwrap();
    let book_data = setup.svm.get_account(&setup.book).unwrap().data;
    assert_eq!(book_data.get(..8), Some(&LABELS_DISCRIMINATOR[..]));

    let refused = [
        client::config_address(),
        setup.published.organization.address,
        setup.book,
        scratch,
        unknown,
        empty,
        foreign_index,
    ];
    for account in refused {
        let before = setup.svm.get_account(&account);
        let failed = setup.close(&registry_admin(), &account).unwrap_err();

        assert!(failed.is(RegistryError::WrongAccount), "{account}: {failed}");
        assert_eq!(setup.svm.get_account(&account), before);
    }
}

#[test]
fn a_signer_that_is_not_the_admin_is_refused() {
    let mut setup = setup(Build::Devnet).unwrap();
    let stranger = funded(&mut setup.svm, SOL).unwrap();
    let index = setup.published.accounts.interface_index;

    let failed = setup.close(&stranger, &index).unwrap_err();

    assert!(failed.is(RegistryError::WrongAuthority), "{failed}");
    assert!(setup.svm.get_account(&index).is_some());
}

/// A build without `devnet` does not dispatch the instruction, so Anchor refuses its data.
#[test]
fn a_build_without_devnet_has_no_close_document_account() {
    let mut setup = setup(Build::Default).unwrap();
    let index = setup.published.accounts.interface_index;

    let failed = setup.close(&registry_admin(), &index).unwrap_err();

    assert!(failed.error.contains("InvalidInstructionData"), "{failed}");
    assert!(setup.svm.get_account(&index).is_some());
}
