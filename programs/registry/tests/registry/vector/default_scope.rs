//! The default scope of a cluster. A wallet whose identity holds zero scope bytes runs under it.
//! It is a frozen scope with no authority, so nobody can change it.

use anchor_lang::InstructionData;
use registry::instruction as ix;
use registry::{CreateScopeArgs, NarrowScopeArgs, RegistryError};
use sdp_intents_spec::scope::{Scope, ScopeLock, SCOPE_SEED};

use crate::fixture::Organization;
use crate::intents::{intent_text, publish_pair};

use super::scope::{entry, Scopes};
use super::*;

const SCOPE_CREATE: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/scope/create.json");
const SCOPE_CREATE_RECIPE: &str =
    include_str!("../../../../../definitions/chewing.glass/implementations/sdp/scope/create.json");
const MIGRATE: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vector/migrate.json");
const MIGRATE_RECIPE: &str =
    include_str!("../../../../../definitions/chewing.glass/implementations/vector/account/migrate.json");

/// The rules of a default scope that allows only the two administration implementations.
const ADMINISTRATION_ONLY: [&str; 2] =
    ["impl:chewing.glass/sdp.scope.create@1.0.0", "impl:chewing.glass/vector.account.migrate@1.0.0"];

fn creator() -> Keypair {
    let seed = solana_sha256_hasher::hash(b"sdp-intents localnet default scope creator");

    Keypair::new_from_array(seed.to_bytes())
}

pub(super) fn address() -> Address {
    Address::new_from_array(Cluster::Localnet.default_scope().0)
}

/// Creates the localnet default scope with `rules`, as the `create-default-scope` command does.
pub(super) fn create(svm: &mut LiteSVM, rules: &[&str]) -> Result<(), Failure> {
    let creator = creator();
    assert_eq!(creator.pubkey().to_bytes(), Cluster::Localnet.default_scope_creator().0);
    svm.airdrop(&creator.pubkey(), SOL).map_err(|error| failure(format!("{error:?}")))?;
    let args = CreateScopeArgs {
        index: Cluster::Localnet.default_scope_index(),
        authority: Address::default(),
        lock: u8::from(ScopeLock::Frozen),
        maximum_age: 300,
        entries: rules.iter().map(|rule| entry(rule, vec![])).collect(),
    };
    let instruction = create_instruction(&creator.pubkey(), &address(), args);

    send(svm, &[instruction], &[&creator]).map(|_| ())
}

fn create_instruction(creator: &Address, scope: &Address, args: CreateScopeArgs) -> Instruction {
    Instruction {
        program_id: registry::ID,
        accounts: vec![
            AccountMeta::new(*creator, true),
            AccountMeta::new(*scope, false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data: ix::ScopeCreate { args }.data(),
    }
}

/// A wallet in the default scope, and the published definitions that widen it.
struct Widening {
    setup: Setup,
    scope_create: Published,
    migrate: Published,
}

impl Widening {
    fn new(default_rules: &[&str]) -> Result<Self, Failure> {
        let mut setup =
            Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, default_rules)?;
        let organization = || {
            let published = &setup.published.organization;

            Organization {
                name: published.name.clone(),
                address: published.address,
                authority: published.authority.insecure_clone(),
            }
        };
        let (first, second) = (organization(), organization());
        let scope_create = publish_pair(&mut setup.svm, first, SCOPE_CREATE, SCOPE_CREATE_RECIPE, true)?;
        let migrate = publish_pair(&mut setup.svm, second, MIGRATE, MIGRATE_RECIPE, true)?;
        let vault = setup.wallet.system_address();
        setup.svm.airdrop(&vault, 5 * SOL).map_err(|error| failure(format!("{error:?}")))?;

        Ok(Self { setup, scope_create, migrate })
    }

    /// Plans, signs and sends the intent of `published` with `inputs`.
    fn run(&mut self, published: fn(&Self) -> &Published, name: (&str, &str), inputs: &str) -> Result<(), Failure> {
        let setup = &mut self.setup;
        let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        setup.svm.warp_to_slot(slot.saturating_add(1));
        let request = intent_text(name.0, name.1, inputs);
        let documents = published(self).compile(&request, &self.setup.payer.pubkey())?;
        let plan = prepare(&self.setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;
        let statement = self.setup.prepare(&plan, None)?;
        let signature = self.setup.owner.sign_message(statement.text.as_bytes());
        let transaction = statement.instructions(signature.as_ref(), None)?;

        send(&mut self.setup.svm, &transaction, &[&self.setup.payer]).map(|_| ())
    }

    /// The scope of the wallet's system address at index 0, created through `scope.create`.
    fn create_own_scope(&mut self) -> Result<Address, Failure> {
        let vault = self.setup.wallet.system_address();
        let inputs = format!(r#"{{"creator":"{vault}","index":"0","entries":["org:chewing.glass"]}}"#);
        self.run(|widening| &widening.scope_create, ("scope.create", "sdp.scope.create"), &inputs)?;

        Ok(Address::find_program_address(&[SCOPE_SEED, vault.as_ref(), &[0, 0]], &registry::ID).0)
    }

    /// Migrates the wallet to its own key in `scope`.
    fn migrate_to(&mut self, scope: Address) -> Result<(), Failure> {
        let vector = self.setup.wallet.address();
        let verifier = self.setup.verifier;
        let key = self.setup.owner.pubkey();
        let inputs = format!(
            r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","scope":"{scope}","walletIndex":"0"}}"#
        );
        self.run(|widening| &widening.migrate, ("vector.migrate", "vector.account.migrate"), &inputs)?;
        self.setup.scope = Some(scope);

        Ok(())
    }
}

fn sol_send(setup: &mut Setup) -> Result<TransactionMetadata, Failure> {
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), SOL)?;
    let instructions = setup.signed(&plan, None)?;

    send(&mut setup.svm, &instructions, &[&setup.payer])
}

#[test]
fn the_default_scope_is_frozen_without_an_authority_and_holds_the_cluster_rules() {
    let setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let data = setup.svm.get_account(&address()).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    let mut rules: Vec<_> = stored.entries.iter().map(|entry| entry.rule().unwrap()).collect();
    rules.sort_unstable();
    let mut expected = Cluster::Localnet.default_scope_rules().to_vec();
    expected.sort_unstable();

    assert_eq!(stored.header.lock().unwrap(), ScopeLock::Frozen);
    assert_eq!(stored.header.authority.0, [0; 32]);
    assert_eq!(stored.header.maximum_age.get(), 300);
    assert_eq!(rules, expected);
}

#[test]
fn a_new_wallet_accepts_an_intent_from_a_default_organization() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), 3 * SOL).unwrap();

    sol_send(&mut setup).unwrap();
}

#[test]
fn a_new_wallet_refuses_an_intent_outside_the_default_rules() {
    let mut setup =
        Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, &["org:solana.org"])
            .unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), 3 * SOL).unwrap();

    let rejected = sol_send(&mut setup).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
}

#[test]
fn a_wallet_widens_through_its_own_scope_and_a_migrate() {
    let mut widening = Widening::new(&ADMINISTRATION_ONLY).unwrap();
    let rejected = sol_send(&mut widening.setup).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");

    let scope = widening.create_own_scope().unwrap();
    widening.migrate_to(scope).unwrap();

    sol_send(&mut widening.setup).unwrap();
}

#[test]
fn nobody_changes_the_default_scope() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let creator = creator();
    let scopes = Scopes { key: address(), admin: creator.insecure_clone() };
    let before = setup.svm.get_account(&address()).unwrap().data;
    let other = Keypair::new();
    setup.svm.airdrop(&other.pubkey(), SOL).unwrap();

    for signer in [&creator, &other] {
        let widen = ix::ScopeWiden { args: vec![entry("org:ore.com", vec![])] };
        let narrow = ix::ScopeNarrow { args: NarrowScopeArgs { remove: vec![], replace: vec![] } };
        let authority = ix::ScopeSetAuthority { authority: signer.pubkey() };
        let lock = ix::ScopeSetLock { lock: u8::from(ScopeLock::Frozen) };
        let age = ix::ScopeSetMaximumAge { seconds: 120 };

        for result in [
            scopes.change(&mut setup, widen, signer),
            scopes.change(&mut setup, narrow, signer),
            scopes.change(&mut setup, authority, signer),
            scopes.change(&mut setup, lock, signer),
            scopes.change(&mut setup, age, signer),
        ] {
            let rejected = result.unwrap_err();
            assert!(rejected.is(RegistryError::WrongAuthority), "{rejected}");
        }
    }

    assert_eq!(setup.svm.get_account(&address()).unwrap().data, before);
}

#[test]
fn a_zero_authority_needs_a_frozen_lock() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let creator = Keypair::new();
    setup.svm.airdrop(&creator.pubkey(), SOL).unwrap();
    let scope = |index: u16| {
        Address::find_program_address(&[SCOPE_SEED, creator.pubkey().as_ref(), &index.to_le_bytes()], &registry::ID).0
    };
    let create = |index: u16, lock: ScopeLock| {
        let args = CreateScopeArgs {
            index,
            authority: Address::default(),
            lock: u8::from(lock),
            maximum_age: 300,
            entries: vec![entry("org:chewing.glass", vec![])],
        };

        create_instruction(&creator.pubkey(), &scope(index), args)
    };

    for (index, lock) in [(0, ScopeLock::Editable), (1, ScopeLock::NarrowOnly)] {
        let rejected = send(&mut setup.svm, &[create(index, lock)], &[&creator]).unwrap_err();
        assert!(rejected.is(RegistryError::WrongAuthority), "{rejected}");
    }

    send(&mut setup.svm, &[create(2, ScopeLock::Frozen)], &[&creator]).unwrap();
}
