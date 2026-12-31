//! The own scope of a Vector wallet: the registry PDA of its system wallet. The registry admin writes
//! the scope defaults, and anyone creates the own scope from them with the owner as authority.
#![allow(clippy::unwrap_used, clippy::get_unwrap, reason = "the helpers panic like the tests that call them")]

use anchor_lang::InstructionData;
use intents_spec::registry::scope::{
    Enforcement, Scope, ScopeDefaults, ScopeKind, ScopeLock, MAX_NEW_SCOPE_ENTRIES, SCOPE_CHANGE_SEED,
    SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DEFAULTS_HEADER_LEN, SCOPE_DEFAULTS_SEED, SCOPE_ENTRY_LEN, SCOPE_SEED,
};
use registry::instruction as ix;
use registry::{CreateScopeArgs, RegistryError, SetScopeDefaultsArgs};

use crate::fixture::Organization;
use crate::intents::{intent_text, publish_pair};
use crate::svm::registry_admin;

use super::scope::{entry, install, Scopes};
use super::*;

const MAXIMUM_AGE: u32 = 300;
const WIDEN: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/scope/widen.json");
const WIDEN_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/scope/widen.json");
const NARROW: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/scope/narrow.json");
const NARROW_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/scope/narrow.json");
const MIGRATE: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/vector/migrate.json");
const MIGRATE_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/migrate.json");
const MIGRATE_OWN_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/migrateOwn.json");

/// The scope defaults that allow only the `scope.widen` implementation.
const WIDEN_ONLY: [&str; 1] = ["impl:solana.org/intents.scope.widen@1.5.0"];

pub(crate) fn address(system: &Address) -> Address {
    Address::find_program_address(&[SCOPE_SEED, system.as_ref()], &registry::ID).0
}

/// The account that holds the pending loosening of `scope`.
pub(crate) fn pending(scope: &Address) -> Address {
    Address::find_program_address(&[SCOPE_CHANGE_SEED, scope.as_ref()], &registry::ID).0
}

fn defaults_address() -> Address {
    Address::find_program_address(&[SCOPE_DEFAULTS_SEED], &registry::ID).0
}

/// Writes the scope defaults as the registry admin does.
pub(crate) fn set_defaults(svm: &mut LiteSVM, rules: &[&str]) -> Result<(), Failure> {
    let admin = registry_admin();
    let args = SetScopeDefaultsArgs {
        maximum_age: MAXIMUM_AGE,
        entries: rules.iter().map(|rule| entry(rule, vec![])).collect(),
    };

    send(svm, &[set_defaults_instruction(&admin.pubkey(), args)], &[&admin]).map(|_| ())
}

fn set_defaults_instruction(admin: &Address, args: SetScopeDefaultsArgs) -> Instruction {
    Instruction {
        program_id: registry::ID,
        accounts: vec![
            AccountMeta::new_readonly(crate::client::config_address(), false),
            AccountMeta::new(*admin, true),
            AccountMeta::new(defaults_address(), false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data: ix::SetScopeDefaults { args }.data(),
    }
}

pub(super) fn create_instruction(payer: &Address, owner: &Address) -> Instruction {
    Instruction {
        program_id: registry::ID,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(defaults_address(), false),
            AccountMeta::new(address(owner), false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data: ix::CreateOwnScope {}.data(),
    }
}

/// Creates the own scope of the wallet whose system wallet is `owner`.
pub(crate) fn create(svm: &mut LiteSVM, payer: &Keypair, owner: &Address) -> Result<(), Failure> {
    send(svm, &[create_instruction(&payer.pubkey(), owner)], &[payer]).map(|_| ())
}

/// Marks the own scope of `owner` as `Enforced`, as the first change that its authority signs does.
pub(crate) fn bind(svm: &mut LiteSVM, owner: &Address) -> Result<(), Failure> {
    const ENFORCEMENT: usize = 8 + core::mem::offset_of!(intents_spec::registry::scope::ScopeHeader, enforcement);

    let scope = address(owner);
    let mut account = svm.get_account(&scope).ok_or_else(|| failure("missing own scope".into()))?;
    let byte = account.data.get_mut(ENFORCEMENT).ok_or_else(|| failure("short scope".into()))?;
    *byte = u8::from(intents_spec::registry::scope::Enforcement::Enforced);

    svm.set_account(scope, account).map_err(|error| failure(format!("{error:?}")))
}

/// Replaces the wallet of `setup` with the wallet of `owner` in its own scope, and funds its system wallet.
/// The registry holds no scope for it yet.
fn unscoped_wallet(setup: &mut Setup, owner: Keypair) -> Result<Address, Failure> {
    let identity = identity(owner.pubkey().as_ref(), VectorScope::Own, 0);
    setup.wallet = VectorSigner::new(setup.verifier, &identity, |_| Ok(Vec::new()));
    setup.owner = owner;
    setup.scope = None;
    send(&mut setup.svm, &setup.wallet.initialize(&setup.payer.pubkey()), &[&setup.payer])?;
    let system = setup.wallet.system_address();
    setup.svm.airdrop(&system, 3 * SOL).map_err(|error| failure(format!("{error:?}")))?;

    Ok(system)
}

fn sol_send(setup: &mut Setup) -> Result<TransactionMetadata, Failure> {
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), SOL)?;
    let instructions = setup.signed(&plan, None)?;

    send(&mut setup.svm, &instructions, &[&setup.payer])
}

/// The plan of `documents`. The fee payer pays the rent of a `Migrate`, as the service plans it,
/// because the Vector account signs it and the system wallet signs no Vector instruction.
fn migrate_or_plan(setup: &Setup, documents: &Documents, interface: &str) -> Result<Plan, Failure> {
    let terms = PlanTerms { relay_fee: None, issued_at: NOW };

    match interface == "vector.migrate" {
        true => setup.planned_with_rent_payer(&[documents], terms, &setup.payer.pubkey()),
        false => setup.planned_with(&[documents], terms),
    }
}

fn rules_of(data: &[u8]) -> Vec<String> {
    let scope = Scope::parse(data).unwrap();
    let mut rules: Vec<_> = scope.entries.iter().map(|entry| entry.rule().unwrap().to_owned()).collect();
    rules.sort_unstable();

    rules
}

/// A wallet in its own scope, and the published definitions that act on it.
struct Acting {
    setup: Setup,
    published: Published,
}

impl Acting {
    fn new(default_rules: &[&str], interface: &'static str, implementation: &'static str) -> Result<Self, Failure> {
        let mut setup =
            Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, default_rules)?;
        let published = publish_beside(&mut setup, interface, implementation)?;
        let vault = setup.wallet.system_address();
        setup.svm.airdrop(&vault, 5 * SOL).map_err(|error| failure(format!("{error:?}")))?;

        Ok(Self { setup, published })
    }

    /// Plans, signs and sends the intent of `published` with `inputs`.
    fn run(&mut self, published: &Published, name: (&str, &str), inputs: &str) -> Result<(), Failure> {
        let setup = &mut self.setup;
        let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        setup.svm.warp_to_slot(slot.saturating_add(1));
        let request = intent_text(name.0, name.1, inputs);
        let documents = published.compile(&request, &setup.payer.pubkey())?;
        let plan = migrate_or_plan(setup, &documents, name.0)?;
        let statement = setup.prepare(&plan, None)?;
        let signature = setup.owner.sign_message(statement.text.as_bytes());
        let transaction = statement.instructions(signature.as_ref(), None)?;

        send(&mut setup.svm, &transaction, &[&setup.payer]).map(|_| ())
    }

    fn published_copy(&self) -> Published {
        duplicate(&self.published)
    }

    fn vector_tail(&self) -> Vec<u8> {
        let data = self.setup.svm.get_account(&self.setup.wallet.address()).unwrap().data;

        data.get(IDENTITY_OFFSET + 32..).unwrap().to_vec()
    }
}

fn duplicate(published: &Published) -> Published {
    let organization = &published.organization;
    let accounts = &published.accounts;

    Published {
        organization: Organization {
            name: organization.name.clone(),
            address: organization.address,
            authority: organization.authority.insecure_clone(),
        },
        accounts: crate::intents::VerifyAccounts {
            interface_index: accounts.interface_index,
            implementation_index: accounts.implementation_index,
            interface_version: accounts.interface_version,
            implementation_version: accounts.implementation_version,
        },
        interface: published.interface,
        implementation: published.implementation,
    }
}

/// Publishes `interface` and `implementation` under the organization of `setup`.
fn publish_beside(
    setup: &mut Setup,
    interface: &'static str,
    implementation: &'static str,
) -> Result<Published, Failure> {
    let published = &setup.published.organization;
    let organization = Organization {
        name: published.name.clone(),
        address: published.address,
        authority: published.authority.insecure_clone(),
    };

    publish_pair(&mut setup.svm, organization, interface, implementation, true)
}

/// Publishes `implementation` of the interface that `published` holds, and approves it.
fn publish_implementation(
    setup: &mut Setup,
    published: &Published,
    implementation: &'static str,
) -> Result<Published, Failure> {
    let organization = &published.organization;
    let mut catalog = crate::intents::catalog(organization);
    catalog.compile_interface(published.interface).map_err(crate::intents::report)?;
    let compiled = catalog.compile_implementation(implementation).map_err(crate::intents::report)?;
    let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());
    let interface_index = published.accounts.interface_index;
    let implementation_index = organization.index(intents_spec::wire::DocumentKind::Implementation, &name);
    let version = organization.publish(&mut setup.svm, &name, &document, Some(interface_index))?;
    let target = crate::fixture::DocumentTarget::of(&document)?.version;
    organization.approve(&mut setup.svm, &organization.approval(&interface_index, &implementation_index), &target)?;
    let mut own = duplicate(published);
    own.accounts.implementation_index = implementation_index;
    own.accounts.implementation_version = version;
    own.implementation = implementation;

    Ok(own)
}

#[test]
fn a_new_wallet_accepts_an_intent_from_a_default_organization() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), 3 * SOL).unwrap();

    sol_send(&mut setup).unwrap();
}

#[test]
fn a_new_wallet_refuses_an_intent_outside_the_default_organizations() {
    let mut setup =
        Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, &["org:chewing.glass"])
            .unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), 3 * SOL).unwrap();

    let rejected = sol_send(&mut setup).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
}

#[test]
fn the_own_scope_holds_the_defaults_and_names_the_system_wallet_as_authority() {
    let setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let system = spec_address(&setup.wallet.system_address());
    let data = setup.svm.get_account(&address(&setup.wallet.system_address())).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    let mut expected =
        Cluster::Localnet.scope_default_rules().iter().map(|rule| (*rule).to_owned()).collect::<Vec<_>>();
    expected.sort_unstable();

    assert_eq!(stored.header.creator, system);
    assert_eq!(stored.header.authority, system);
    assert_eq!(stored.header.index.get(), 0);
    assert_eq!(stored.header.lock(), Ok(ScopeLock::Editable));
    assert_eq!(stored.header.maximum_age.get(), MAXIMUM_AGE);
    assert_eq!(stored.header.guards(), Ok(&[][..]));
    assert_eq!(stored.header.follows(), None);
    assert_eq!(rules_of(&data), expected);
}

#[test]
fn the_scope_defaults_hold_the_rules_and_change_only_through_the_admin() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let account = setup.svm.get_account(&defaults_address()).unwrap();
    assert_eq!(account.owner, registry::ID);
    assert_eq!(account.data.get(..8), Some(&SCOPE_DEFAULTS_DISCRIMINATOR[..]));
    let stored = ScopeDefaults::parse(&account.data).unwrap();
    assert_eq!(stored.header.maximum_age.get(), MAXIMUM_AGE);
    assert_eq!(stored.entries.len(), Cluster::Localnet.scope_default_rules().len());

    let stranger = Keypair::new();
    setup.svm.airdrop(&stranger.pubkey(), SOL).unwrap();
    let args = SetScopeDefaultsArgs { maximum_age: 120, entries: vec![] };
    let rejected =
        send(&mut setup.svm, &[set_defaults_instruction(&stranger.pubkey(), args)], &[&stranger]).unwrap_err();
    assert!(rejected.is(RegistryError::WrongAuthority), "{rejected}");

    set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    let account = setup.svm.get_account(&defaults_address()).unwrap();
    assert_eq!(ScopeDefaults::parse(&account.data).unwrap().entries.len(), 1);
    assert_eq!(account.data.len(), SCOPE_DEFAULTS_HEADER_LEN + SCOPE_ENTRY_LEN);
}

/// `create_own_scope` copies the defaults in one instruction, so the defaults hold no more entries
/// than that instruction can copy.
#[test]
fn the_scope_defaults_hold_no_more_entries_than_an_own_scope_can_copy() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let rules: Vec<String> = (0..=MAX_NEW_SCOPE_ENTRIES).map(|at| format!("org:org{at}")).collect();
    let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
    let refused = set_defaults(&mut setup.svm, &rules).unwrap_err();
    assert!(refused.is(RegistryError::TooManyScopeEntries), "{refused}");

    set_defaults(&mut setup.svm, &rules[1..]).unwrap();
    let system = unscoped_wallet(&mut setup, Keypair::new()).unwrap();
    let payer = setup.payer.insecure_clone();
    let created = send(&mut setup.svm, &[create_instruction(&payer.pubkey(), &system)], &[&payer]).unwrap();
    assert_eq!(rules_of(&setup.svm.get_account(&address(&system)).unwrap().data).len(), MAX_NEW_SCOPE_ENTRIES);
    println!("MEASURE create_own_scope of {MAX_NEW_SCOPE_ENTRIES} defaults: {} CU", created.compute_units_consumed);
}

#[test]
fn a_wallet_widens_its_own_scope_without_a_migrate() {
    let mut acting = Acting::new(&WIDEN_ONLY, WIDEN, WIDEN_RECIPE).unwrap();
    let rejected = sol_send(&mut acting.setup).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");

    let system = acting.setup.wallet.system_address();
    let scope = address(&system);
    let inputs = format!(r#"{{"authority":"{system}","scope":"{scope}","entries":["org:solana.org"]}}"#);
    let published = acting.published_copy();
    acting.run(&published, ("scope.widen", "intents.scope.widen"), &inputs).unwrap();
    let widened = acting.setup.svm.get_account(&scope).unwrap().data;
    assert_eq!(rules_of(&widened).len(), 2);
    assert_eq!(Scope::parse(&widened).unwrap().header.enforcement(), Ok(Enforcement::Enforced));
    assert_eq!(acting.setup.scope, None);

    sol_send(&mut acting.setup).unwrap();

    let payer = acting.setup.payer.insecure_clone();
    let before = acting.setup.svm.get_account(&scope).unwrap().data;
    create(&mut acting.setup.svm, &payer, &system).unwrap();
    assert_eq!(acting.setup.svm.get_account(&scope).unwrap().data, before);
}

#[test]
fn an_own_wallet_adds_and_removes_entries_with_one_signed_text() {
    let defaults = [
        "impl:solana.org/intents.scope.widen@1.5.0",
        "impl:solana.org/intents.scope.narrow@1.4.0",
        "org:chewing.glass",
    ];
    let mut acting = Acting::new(&defaults, WIDEN, WIDEN_RECIPE).unwrap();
    let widen = acting.published_copy();
    let narrow = publish_beside(&mut acting.setup, NARROW, NARROW_RECIPE).unwrap();
    let rejected = sol_send(&mut acting.setup).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");

    let system = acting.setup.wallet.system_address();
    let scope = address(&system);
    let slot = acting.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    acting.setup.svm.warp_to_slot(slot.saturating_add(1));
    let documents = |published: &Published, name: (&str, &str), inputs: &str| {
        published.compile(&intent_text(name.0, name.1, inputs), &acting.setup.payer.pubkey()).unwrap()
    };
    let widen_inputs = format!(r#"{{"authority":"{system}","scope":"{scope}","entries":["org:solana.org"]}}"#);
    let narrow_inputs = format!(r#"{{"authority":"{system}","scope":"{scope}","remove":["org:chewing.glass"]}}"#);
    let intents = [
        documents(&widen, ("scope.widen", "intents.scope.widen"), &widen_inputs),
        documents(&narrow, ("scope.narrow", "intents.scope.narrow"), &narrow_inputs),
    ];
    let plan = acting.setup.planned(&[&intents[0], &intents[1]], None).unwrap();

    let statement = acting.setup.prepare(&plan, None).unwrap();
    assert!(statement.text.contains("\n2. solana.org/intents.scope.narrow@"), "{}", statement.text);
    assert!(statement.text.contains("org:solana.org"), "{}", statement.text);
    assert!(statement.text.contains("org:chewing.glass"), "{}", statement.text);
    let signature = acting.setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut acting.setup.svm, &transaction, &[&acting.setup.payer]).unwrap();

    assert_eq!(
        rules_of(&acting.setup.svm.get_account(&scope).unwrap().data),
        ["impl:solana.org/intents.scope.narrow@1.4.0", "impl:solana.org/intents.scope.widen@1.5.0", "org:solana.org",]
    );
    sol_send(&mut acting.setup).unwrap();
}

#[test]
fn a_third_party_creates_only_the_default_entries_with_the_owner_as_authority() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let system = unscoped_wallet(&mut setup, Keypair::new()).unwrap();
    let scope = address(&system);
    assert!(setup.svm.get_account(&scope).is_none());

    let stranger = Keypair::new();
    setup.svm.airdrop(&stranger.pubkey(), SOL).unwrap();
    let instruction = create_instruction(&stranger.pubkey(), &system);
    assert_eq!(instruction.data.len(), 8);
    assert_eq!(instruction.accounts.iter().filter(|meta| meta.is_signer).count(), 1);
    let before = lamports(&setup.svm, &stranger.pubkey());
    send(&mut setup.svm, &[instruction], &[&stranger]).unwrap();

    let account = setup.svm.get_account(&scope).unwrap();
    let stored = Scope::parse(&account.data).unwrap();
    assert_eq!(account.owner, registry::ID);
    assert_eq!(stored.header.authority, spec_address(&system));
    assert_eq!(stored.header.creator, spec_address(&system));
    assert_eq!(stored.header.kind(), Ok(ScopeKind::Own));
    assert_eq!(stored.header.lock(), Ok(ScopeLock::Editable));
    assert_eq!(stored.header.maximum_age.get(), MAXIMUM_AGE);
    assert_eq!(stored.header.enforcement(), Ok(Enforcement::Unenforced));
    assert_eq!(rules_of(&account.data), {
        let mut rules: Vec<_> = Cluster::Localnet.scope_default_rules().iter().map(|rule| (*rule).to_owned()).collect();
        rules.sort_unstable();
        rules
    });
    assert!(lamports(&setup.svm, &stranger.pubkey()) < before - account.lamports + 1);

    sol_send(&mut setup).unwrap();
}

#[test]
fn the_indexed_scope_create_cannot_make_the_own_scope_and_refuses_a_zero_authority() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let system = unscoped_wallet(&mut setup, Keypair::new()).unwrap();
    let creator = Keypair::new();
    setup.svm.airdrop(&creator.pubkey(), SOL).unwrap();
    let create = |scope: Address, authority: Address, lock: ScopeLock| Instruction {
        program_id: registry::ID,
        accounts: vec![
            AccountMeta::new(creator.pubkey(), true),
            AccountMeta::new(scope, false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data: ix::ScopeCreate {
            args: CreateScopeArgs {
                index: 0,
                authority,
                lock: u8::from(lock),
                maximum_age: MAXIMUM_AGE,
                entries: vec![entry("org:solana.org", vec![])],
            },
        }
        .data(),
    };

    let own = create(address(&system), system, ScopeLock::Editable);
    assert!(send(&mut setup.svm, &[own], &[&creator]).is_err());
    assert!(setup.svm.get_account(&address(&system)).is_none());

    for (index, lock) in [ScopeLock::Editable, ScopeLock::NarrowOnly, ScopeLock::Frozen].into_iter().enumerate() {
        let indexed = Address::find_program_address(&[SCOPE_SEED, creator.pubkey().as_ref(), &[0, 0]], &registry::ID).0;
        let rejected = send(&mut setup.svm, &[create(indexed, Address::default(), lock)], &[&creator]).unwrap_err();
        assert!(rejected.is(RegistryError::WrongAuthority), "{index}: {rejected}");
    }
}

#[test]
fn create_own_scope_is_idempotent() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let system = setup.wallet.system_address();
    let scope = address(&system);
    let before = setup.svm.get_account(&scope).unwrap();
    let other = Keypair::new();
    setup.svm.airdrop(&other.pubkey(), SOL).unwrap();
    setup.svm.expire_blockhash();

    create(&mut setup.svm, &other, &system).unwrap();
    let after = setup.svm.get_account(&scope).unwrap();
    assert_eq!(after.data, before.data);
    assert_eq!(after.lamports, before.lamports);
}

#[test]
fn create_own_scope_survives_a_prefunded_address() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();

    for prefund in [890_880, 10 * SOL] {
        let system = unscoped_wallet(&mut setup, Keypair::new()).unwrap();
        let scope = address(&system);
        setup.svm.airdrop(&scope, prefund).unwrap();
        let payer = setup.payer.insecure_clone();
        create(&mut setup.svm, &payer, &system).unwrap();

        let account = setup.svm.get_account(&scope).unwrap();
        assert_eq!(account.owner, registry::ID);
        assert!(account.lamports >= prefund);
        assert_eq!(Scope::parse(&account.data).unwrap().header.authority, spec_address(&system));
        sol_send(&mut setup).unwrap();
    }
}

#[test]
fn a_span_from_a_wallet_whose_own_scope_is_missing_fails() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    unscoped_wallet(&mut setup, Keypair::new()).unwrap();

    let rejected = sol_send(&mut setup).unwrap_err();
    assert_eq!(rejected.error, verify_error(RegistryError::ScopeMissing), "{rejected}");

    let payer = setup.payer.insecure_clone();
    create(&mut setup.svm, &payer, &setup.wallet.system_address()).unwrap();
    sol_send(&mut setup).unwrap();
}

#[test]
fn a_wallet_in_a_shared_scope_still_works() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![entry("org:solana.org", vec![])], 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    assert_ne!(setup.scope_address(), address(&setup.wallet.system_address()));

    sol_send(&mut setup).unwrap();
}

#[test]
fn migrate_moves_a_wallet_to_a_shared_scope_and_back_to_its_own() {
    let mut acting = Acting::new(Cluster::Localnet.scope_default_rules(), MIGRATE, MIGRATE_RECIPE).unwrap();
    let published = acting.published_copy();
    let own = publish_implementation(&mut acting.setup, &published, MIGRATE_OWN_RECIPE).unwrap();
    let vector = acting.setup.wallet.address();
    let verifier = acting.setup.verifier;
    let key = acting.setup.owner.pubkey();
    let shared = Scopes::new();
    shared.create(&mut acting.setup, vec![entry("org:solana.org", vec![])], 300).unwrap();
    let shared_tail = VectorIdentityTail { scope: VectorScope::Shared(spec_address(&shared.key)), index: 7 }.bytes();
    let own_tail = VectorIdentityTail { scope: VectorScope::Own, index: 9 }.bytes();

    let inputs = format!(
        r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","scope":"{}","walletIndex":"7"}}"#,
        shared.key
    );
    let published = acting.published_copy();
    acting.run(&published, ("vector.migrate", "vector.account.migrate"), &inputs).unwrap();
    assert_eq!(acting.vector_tail(), shared_tail);
    acting.setup.scope = Some(shared.key);
    sol_send(&mut acting.setup).unwrap();

    let inputs = format!(r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","walletIndex":"9"}}"#);
    acting.run(&own, ("vector.migrate", "vector.account.migrateOwn"), &inputs).unwrap();
    assert_eq!(acting.vector_tail(), own_tail);
    acting.setup.scope = None;
    sol_send(&mut acting.setup).unwrap();
}

#[test]
fn a_migrate_names_its_scope_in_the_signed_text() {
    let mut acting = Acting::new(Cluster::Localnet.scope_default_rules(), MIGRATE, MIGRATE_RECIPE).unwrap();
    let published = acting.published_copy();
    let own = publish_implementation(&mut acting.setup, &published, MIGRATE_OWN_RECIPE).unwrap();
    let vector = acting.setup.wallet.address();
    let verifier = acting.setup.verifier;
    let key = acting.setup.owner.pubkey();
    let scope = Address::new_unique();
    let slot = acting.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    acting.setup.svm.warp_to_slot(slot.saturating_add(1));
    let text = |acting: &mut Acting, published: &Published, name: &str, inputs: &str| {
        let request = intent_text("vector.migrate", name, inputs);
        let documents = published.compile(&request, &acting.setup.payer.pubkey()).unwrap();
        let plan = migrate_or_plan(&acting.setup, &documents, "vector.migrate").unwrap();

        acting.setup.prepare(&plan, None).unwrap().text
    };
    let shared =
        format!(r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","scope":"{scope}","walletIndex":"7"}}"#);
    let unscoped = format!(r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","walletIndex":"9"}}"#);
    let published = acting.published_copy();

    let shared_text = text(&mut acting, &published, "vector.account.migrate", &shared);
    assert!(shared_text.contains(&format!("and shared scope {scope} at wallet index 7")), "{shared_text}");
    let own_text = text(&mut acting, &own, "vector.account.migrateOwn", &unscoped);
    assert!(own_text.contains("and its own scope at wallet index 9"), "{own_text}");
    assert!(!own_text.contains("shared"), "{own_text}");

    let wrong = intent_text("vector.migrate", "vector.account.migrate", &unscoped);
    let rejected = published
        .compile(&wrong, &acting.setup.payer.pubkey())
        .and_then(|documents| migrate_or_plan(&acting.setup, &documents, "vector.migrate"));
    assert!(rejected.is_err());
}

#[test]
fn the_registry_client_builds_the_instructions_that_anchor_builds() {
    let admin = Address::new_unique();
    let (payer, owner) = (Address::new_unique(), Address::new_unique());
    let rules = ["org:solana.org", "org:chewing.glass"];
    let args = SetScopeDefaultsArgs {
        maximum_age: MAXIMUM_AGE,
        entries: rules.iter().map(|rule| entry(rule, vec![])).collect(),
    };
    let set = intents_registry_client::set_scope_defaults(&spec_address(&admin), MAXIMUM_AGE, &rules).unwrap();
    let create = intents_registry_client::create_own_scope(&spec_address(&payer), &spec_address(&owner)).unwrap();

    for (ours, anchor) in [(set, set_defaults_instruction(&admin, args)), (create, create_instruction(&payer, &owner))]
    {
        let accounts: Vec<_> = ours
            .accounts
            .iter()
            .map(|meta| (Address::new_from_array(meta.address.0), meta.role.signer(), meta.role.writable()))
            .collect();
        let expected: Vec<_> =
            anchor.accounts.iter().map(|meta| (meta.pubkey, meta.is_signer, meta.is_writable)).collect();

        assert_eq!(ours.data, anchor.data);
        assert_eq!(accounts, expected);
    }

    assert_eq!(
        intents_registry_client::own_scope_address(&spec_address(&owner)).unwrap(),
        spec_address(&address(&owner))
    );
    assert_eq!(intents_registry_client::scope_defaults_address().unwrap(), spec_address(&defaults_address()));
}

/// A label book limit always names a kind, so the scope defaults refuse one whose value is zero.
#[test]
fn the_scope_defaults_refuse_a_label_book_limit_without_a_kind() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let admin = registry_admin();
    let limited = |value: [u8; 32]| {
        let to = registry::ScopeLimitArgs {
            input: solana_sha256_hasher::hash(b"to").to_bytes(),
            value,
            operator: intents_spec::registry::scope::ScopeOp::InLabelBook.into(),
            value_type: [intents_spec::BaseType::Address.into(), 0],
        };
        SetScopeDefaultsArgs {
            maximum_age: MAXIMUM_AGE,
            entries: vec![entry("interface:solana.org/token.transfer@^1", vec![to])],
        }
    };
    let instruction = |args: SetScopeDefaultsArgs| {
        let mut instruction = set_defaults_instruction(&admin.pubkey(), args);
        let version = setup.published.accounts.interface_version;
        instruction.accounts.push(AccountMeta::new_readonly(version, false));
        instruction
    };

    let zero = instruction(limited([0; 32]));
    let refused = send(&mut setup.svm, &[zero], &[&admin]).unwrap_err();
    assert!(refused.is(RegistryError::InvalidScopeLimit), "{refused}");

    let wallet = intents_spec::registry::labels::BookLimit("wallet").value().unwrap();
    send(&mut setup.svm, &[instruction(limited(wallet))], &[&admin]).unwrap();
}

/// The scope defaults hold allow entries only, so the admin cannot write a restriction there.
#[test]
fn the_scope_defaults_refuse_a_restriction() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let admin = registry_admin();
    let deny = registry::ScopeEntryArgs { effect: 1, ..entry("org:ore.com", vec![]) };
    let args = SetScopeDefaultsArgs { maximum_age: MAXIMUM_AGE, entries: vec![entry("org:solana.org", vec![]), deny] };
    let refused = send(&mut setup.svm, &[set_defaults_instruction(&admin.pubkey(), args)], &[&admin]).unwrap_err();

    assert!(refused.is(RegistryError::InvalidScope), "{refused}");
}
