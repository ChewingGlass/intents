//! The temporary `migrate_config` of a devnet build. The registry admin grows a config of the layout
//! before `pause_authority`, and moves the authority there from the old `DefinitionPauseV1` account.

use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::{Address, Discriminator, ToAccountMetas};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use registry::state::config::RegistryConfigV1;
use registry::RegistryError;
use sdp_intents_registry_client::ConfigView;
use solana_account::Account;

use crate::client;
use crate::svm::{
    failure, funded, lamports, load_devnet_registry, pause_authority, registry_admin, send, svm, Failure, SOL,
};

const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");

fn definition_pause_address() -> Address {
    Address::find_program_address(&[b"definition-pause"], &registry::ID).0
}

fn migrate_config(admin: &Address, definition_pause: &Address) -> Instruction {
    let discriminator = anchor_lang::sha256(b"global:migrate_config");
    let accounts = registry::accounts::MigrateConfig {
        config: client::config_address(),
        admin: *admin,
        definition_pause: *definition_pause,
        system_program: client::system_program(),
    };

    Instruction::new_with_bytes(
        registry::ID,
        discriminator.get(..8).unwrap_or_default(),
        accounts.to_account_metas(None),
    )
}

fn set_account(svm: &mut LiteSVM, address: Address, owner: Address, data: Vec<u8>) -> Result<(), Failure> {
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    let account = Account { lamports, data, owner, executable: false, rent_epoch: 0 };

    svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// The data of a config before `pause_authority`, with organizations not gated.
fn config_before_pause() -> Vec<u8> {
    [RegistryConfigV1::DISCRIMINATOR, registry_admin().pubkey().as_ref(), &[0]].concat()
}

fn definition_pause(discriminator: &[u8]) -> Vec<u8> {
    [discriminator, pause_authority().pubkey().as_ref()].concat()
}

fn old_definition_pause_discriminator() -> Vec<u8> {
    anchor_lang::sha256(b"account:DefinitionPauseV1").get(..8).unwrap_or_default().to_vec()
}

/// The registry accounts that devnet holds before the migration.
fn write_old_state(svm: &mut LiteSVM) -> Result<(), Failure> {
    set_account(svm, client::config_address(), registry::ID, config_before_pause())?;
    let pause = definition_pause(&old_definition_pause_discriminator());

    set_account(svm, definition_pause_address(), registry::ID, pause)
}

fn setup() -> Result<LiteSVM, Failure> {
    let mut svm = svm()?;
    load_devnet_registry(&mut svm)?;
    write_old_state(&mut svm)?;

    Ok(svm)
}

fn data(svm: &LiteSVM, address: &Address) -> Option<Vec<u8>> {
    svm.get_account(address).map(|account| account.data)
}

fn migrate(svm: &mut LiteSVM, signer: &Keypair) -> Result<(), Failure> {
    send(svm, &[migrate_config(&signer.pubkey(), &definition_pause_address())], &[signer]).map(drop)
}

#[test]
fn an_old_config_keeps_its_admin_and_gate_and_takes_the_pause_authority() {
    let mut svm = setup().unwrap();
    let admin = registry_admin();
    let admin_before = lamports(&svm, &admin.pubkey());
    let pause_rent = lamports(&svm, &definition_pause_address());
    let growth = svm.minimum_balance_for_rent_exemption(73) - lamports(&svm, &client::config_address());

    migrate(&mut svm, &admin).unwrap();

    let migrated = data(&svm, &client::config_address()).unwrap();
    let config = ConfigView::parse(&migrated).unwrap();
    assert_eq!(migrated.len(), 73);
    assert_eq!(config.admin().0, admin.pubkey().to_bytes());
    assert!(!config.organizations_gated());
    assert_eq!(config.pause_authority().0, pause_authority().pubkey().to_bytes());
    assert_eq!(svm.get_account(&definition_pause_address()), None);
    assert_eq!(lamports(&svm, &admin.pubkey()), admin_before + pause_rent - growth - 5_000);
}

#[test]
fn a_signer_that_is_not_the_admin_is_refused() {
    let mut svm = setup().unwrap();
    let stranger = funded(&mut svm, SOL).unwrap();

    let failed = migrate(&mut svm, &stranger).unwrap_err();

    assert!(failed.is(RegistryError::WrongAuthority), "{failed}");
    assert_eq!(data(&svm, &client::config_address()), Some(config_before_pause()));
}

/// The second call has a fresh definition pause account, so only the config's length refuses it.
#[test]
fn a_config_that_is_already_migrated_is_refused() {
    let mut svm = setup().unwrap();
    migrate(&mut svm, &registry_admin()).unwrap();
    let migrated = data(&svm, &client::config_address());
    let pause = definition_pause(&old_definition_pause_discriminator());
    set_account(&mut svm, definition_pause_address(), registry::ID, pause).unwrap();

    let failed = migrate(&mut svm, &registry_admin()).unwrap_err();

    assert!(failed.is(RegistryError::WrongAccount), "{failed}");
    assert_eq!(data(&svm, &client::config_address()), migrated);
}

#[test]
fn a_definition_pause_of_another_owner_or_kind_is_refused() {
    let wrong_accounts = [(SYSTEM_PROGRAM, old_definition_pause_discriminator()), (registry::ID, vec![9; 8])];

    for (owner, discriminator) in wrong_accounts {
        let mut svm = setup().unwrap();
        set_account(&mut svm, definition_pause_address(), owner, definition_pause(&discriminator)).unwrap();

        let failed = migrate(&mut svm, &registry_admin()).unwrap_err();

        assert!(failed.is(RegistryError::WrongAccount), "{failed}");
        assert_eq!(data(&svm, &client::config_address()), Some(config_before_pause()));
    }
}

#[test]
fn a_definition_pause_away_from_its_address_is_refused() {
    let mut svm = setup().unwrap();
    let elsewhere = Address::new_unique();
    let pause = definition_pause(&old_definition_pause_discriminator());
    set_account(&mut svm, elsewhere, registry::ID, pause).unwrap();
    let admin = registry_admin();

    let failed = send(&mut svm, &[migrate_config(&admin.pubkey(), &elsewhere)], &[&admin]).unwrap_err();

    assert!(failed.error.contains("InvalidSeeds"), "{failed}");
    assert_eq!(data(&svm, &client::config_address()), Some(config_before_pause()));
}

/// Before the migration, an instruction that reads the config fails. After it, the admin and the
/// pause authority that the old accounts named act through the config.
#[test]
fn the_config_instructions_read_the_migrated_config() {
    let mut svm = setup().unwrap();
    let admin = registry_admin();
    let pauser = pause_authority();
    let new_pauser = Address::new_unique();

    let gate = client::set_organizations_gated(&admin.pubkey(), true);
    assert!(send(&mut svm, std::slice::from_ref(&gate), &[&admin]).is_err());

    migrate(&mut svm, &admin).unwrap();
    send(&mut svm, &[gate], &[&admin]).unwrap();
    let hand_over = client::set_definition_pause_authority(&pauser.pubkey(), &new_pauser);
    send(&mut svm, &[hand_over], &[&admin, &pauser]).unwrap();

    let config = data(&svm, &client::config_address()).unwrap();
    let config = ConfigView::parse(&config).unwrap();
    assert!(config.organizations_gated());
    assert_eq!(config.pause_authority().0, new_pauser.to_bytes());
}

/// A build without `devnet` does not dispatch the instruction, so Anchor refuses its data.
#[test]
fn a_build_without_devnet_has_no_migrate_config() {
    let mut svm = svm().unwrap();
    write_old_state(&mut svm).unwrap();

    let failed = migrate(&mut svm, &registry_admin()).unwrap_err();

    assert!(failed.error.contains("InvalidInstructionData"), "{failed}");
    assert_eq!(data(&svm, &client::config_address()), Some(config_before_pause()));
}
