use anchor_lang::prelude::ProgramError;
use anchor_lang::{Discriminator, InstructionData};
use intents_program_testing::definitions;
use intents_spec::registry::scope::{Scope, ScopeLock, ScopeOp, SCOPE_SEED};
use intents_spec::BaseType;
use registry::instruction as ix;
use registry::state::scope_change::SCOPE_CHANGE_SEED;
use registry::{CreateScopeArgs, NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeLimitArgs, ScopeReplacement};

use crate::wrong_accounts::other_layouts;

use super::*;

pub(crate) struct Scopes {
    pub key: Address,
    pub admin: Keypair,
}

impl Scopes {
    pub(crate) fn new() -> Self {
        let admin = super::super::svm::registry_admin();
        let key = Address::find_program_address(&[SCOPE_SEED, admin.pubkey().as_ref(), &[0, 0]], &registry::ID).0;

        Self { key, admin }
    }

    pub(crate) fn create(
        &self,
        setup: &mut Setup,
        entries: Vec<ScopeEntryArgs>,
        age: u32,
    ) -> Result<TransactionMetadata, Failure> {
        let args = CreateScopeArgs {
            index: 0,
            authority: self.admin.pubkey(),
            lock: u8::from(ScopeLock::Editable),
            maximum_age: age,
            entries,
        };
        let instruction = Instruction {
            program_id: registry::ID,
            accounts: vec![
                AccountMeta::new(self.admin.pubkey(), true),
                AccountMeta::new(self.key, false),
                AccountMeta::new_readonly(Address::default(), false),
                AccountMeta::new_readonly(setup.published.accounts.interface_version, false),
                AccountMeta::new_readonly(setup.published.accounts.implementation_version, false),
            ],
            data: ix::ScopeCreate { args }.data(),
        };

        send(&mut setup.svm, &[instruction], &[&self.admin])
    }

    /// Sends `change` as `signer`. A change that can loosen the scope also names the pending account.
    pub(crate) fn change(
        &self,
        setup: &mut Setup,
        change: impl InstructionData,
        signer: &Keypair,
    ) -> Result<TransactionMetadata, Failure> {
        let data = change.data();
        let pending = loosens(&data).then(|| AccountMeta::new(self.pending(), false));
        let versions = [setup.published.accounts.interface_version, setup.published.accounts.implementation_version];
        let accounts = [
            AccountMeta::new(self.key, false),
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(Address::default(), false),
        ]
        .into_iter()
        .chain(pending)
        .chain(versions.map(|version| AccountMeta::new_readonly(version, false)))
        .collect();
        let instruction = Instruction { program_id: registry::ID, accounts, data };

        send(&mut setup.svm, &[instruction], &[signer])
    }

    pub(crate) fn pending(&self) -> Address {
        Address::find_program_address(&[SCOPE_CHANGE_SEED, self.key.as_ref()], &registry::ID).0
    }
}

fn loosens(data: &[u8]) -> bool {
    [
        ix::ScopeWiden::DISCRIMINATOR,
        ix::ScopeSetMaximumAge::DISCRIMINATOR,
        ix::ScopeRemoveGuard::DISCRIMINATOR,
        ix::ScopeSetFollows::DISCRIMINATOR,
        ix::ScopeSetLoosenDelay::DISCRIMINATOR,
        ix::ScopeSetAuthority::DISCRIMINATOR,
    ]
    .iter()
    .any(|discriminator| data.starts_with(discriminator))
}

/// Replaces the wallet of `setup` with the wallet of `owner`, whose own scope follows `scope` and
/// binds, as after the owner signs `intents.scope.follow` and its delay passes.
pub(crate) fn install(setup: &mut Setup, owner: Keypair, scope: Address) -> Result<(), Failure> {
    let identity = identity(owner.pubkey().as_ref(), VectorScope::Own, 0);
    setup.wallet = VectorSigner::new(setup.verifier, &identity, |_| Ok(Vec::new()));
    setup.owner = owner;
    setup.scope = Some(scope);
    send(&mut setup.svm, &setup.wallet.initialize(&setup.payer.pubkey()), &[&setup.payer])?;
    for (address, amount) in [(setup.wallet.system_address(), 5 * SOL), (setup.owner.pubkey(), SOL)] {
        setup.svm.airdrop(&address, amount).map_err(|error| failure(format!("{error:?}")))?;
    }

    let system = setup.wallet.system_address();
    own_scope::create(&mut setup.svm, &setup.payer, &system)?;
    crate::follows::follow(&mut setup.svm, &system, &scope);

    own_scope::bind(&mut setup.svm, &system)
}

pub(crate) fn entry(rule: &str, limits: Vec<ScopeLimitArgs>) -> ScopeEntryArgs {
    let interface = (!limits.is_empty()).then_some(0);
    let implementation = (interface.is_some() && rule.starts_with("impl:")).then_some(1);

    ScopeEntryArgs { rule: rule.into(), limits, interface, implementation }
}

pub(crate) fn capped(maximum: u64) -> ScopeEntryArgs {
    let mut ceiling = [0; 32];
    ceiling[..8].copy_from_slice(&maximum.to_le_bytes());
    entry(
        "interface:chewing.glass/token.transfer@^1",
        vec![
            ScopeLimitArgs {
                input: solana_sha256_hasher::hash(b"amount").to_bytes(),
                value: ceiling,
                operator: ScopeOp::AtMost.into(),
                value_type: BaseType::U64.into(),
            },
            ScopeLimitArgs {
                input: solana_sha256_hasher::hash(b"mint").to_bytes(),
                value: [0; 32],
                operator: ScopeOp::Equal.into(),
                value_type: BaseType::Mint.into(),
            },
        ],
    )
}

fn sol_send(setup: &mut Setup, amount: u64) -> Result<TransactionMetadata, Failure> {
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), amount)?;
    let instructions = setup.signed(&plan, None)?;

    send(&mut setup.svm, &instructions, &[&setup.payer])
}

#[test]
fn the_three_rule_kinds_allow_a_send_and_empty_or_wrong_rules_refuse_it() {
    for rule in [
        Some("org:chewing.glass"),
        Some("interface:chewing.glass/token.transfer@^1"),
        Some("impl:chewing.glass/system.token.transfer@1.0.3"),
        Some("org:solana.foundation"),
        None,
    ] {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        let scope = Scopes::new();
        scope.create(&mut setup, rule.map(|rule| entry(rule, vec![])).into_iter().collect(), 300).unwrap();
        install(&mut setup, Keypair::new(), scope.key).unwrap();

        let result = sol_send(&mut setup, SOL);
        if rule.is_some_and(|rule| rule.contains("chewing.glass")) {
            result.unwrap();
        } else {
            let error = result.unwrap_err();
            assert!(error.is(RegistryError::OutOfScope), "{error}");
        }
    }
}

#[test]
fn a_limit_refuses_an_excess_or_absent_input_and_needs_the_mint() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    let mut invalid = capped(SOL);
    invalid.limits.pop();
    let rejected = scope.create(&mut setup, vec![invalid], 300).unwrap_err();
    assert!(rejected.is(RegistryError::InvalidScopeLimit), "{rejected}");

    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();

    let rejected = sol_send(&mut setup, SOL + 1).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
    sol_send(&mut setup, SOL).unwrap();

    let data = setup.svm.get_account(&scope.key).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    let hash = solana_sha256_hasher::hash(
        &data[data.len() - core::mem::size_of::<intents_spec::registry::scope::ScopeEntry>()..],
    )
    .to_bytes();
    assert_eq!(stored.entries.len(), 1);
    let mut absent = capped(SOL);
    absent.limits.push(ScopeLimitArgs {
        input: solana_sha256_hasher::hash(b"memo").to_bytes(),
        value: solana_sha256_hasher::hash(b"almanac").to_bytes(),
        operator: ScopeOp::Equal.into(),
        value_type: BaseType::String.into(),
    });

    let change =
        NarrowScopeArgs { remove: vec![], replace: vec![ScopeReplacement { entry_hash: hash, new_entry: absent }] };
    scope.change(&mut setup, ix::ScopeNarrow { args: change }, &scope.admin).unwrap();

    let rejected = sol_send(&mut setup, SOL).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
}

#[test]
fn an_amount_limit_refuses_the_wrong_mint() {
    let mut setup = Setup::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let owner = setup.wallet.system_address();
    let recipient = setup.recipient;
    let mint = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    let source = associated_token_account(&owner, &mint);
    let destination = associated_token_account(&recipient, &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &owner, 5_000_000).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &recipient, 0).unwrap();
    let plan = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let rejected = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
}

#[test]
fn neither_member_can_widen_their_shared_scope() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    for _ in 0..2 {
        let member = Keypair::new();
        install(&mut setup, member.insecure_clone(), scope.key).unwrap();
        let rejected = sol_send(&mut setup, SOL + 1).unwrap_err();
        assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
        sol_send(&mut setup, SOL).unwrap();

        let change = ix::ScopeWiden { args: vec![entry("org:chewing.glass", vec![])] };
        let rejected = scope.change(&mut setup, change, &member).unwrap_err();
        assert!(rejected.is(RegistryError::WrongAuthority), "{rejected}");
    }
}

#[test]
fn a_loosening_takes_only_a_scope_change_as_the_pending_account() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    let loosen = || ix::ScopeSetMaximumAge { seconds: 301 };

    for other in other_layouts() {
        setup.svm.set_account(scope.pending(), other).unwrap();
        let refused = scope.change(&mut setup, loosen(), &scope.admin).unwrap_err();
        assert!(refused.is(ProgramError::InvalidAccountData), "{refused}");
    }

    setup.svm.set_account(scope.pending(), Default::default()).unwrap();
    scope.change(&mut setup, loosen(), &scope.admin).unwrap();
}

#[test]
fn a_locked_scope_only_tightens_and_a_frozen_scope_can_only_change_authority() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    let lock = |lock| ix::ScopeSetLock { lock: u8::from(lock) };
    scope.change(&mut setup, lock(ScopeLock::NarrowOnly), &scope.admin).unwrap();

    let rejected = scope.change(&mut setup, ix::ScopeSetMaximumAge { seconds: 301 }, &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");

    let change = ix::ScopeWiden { args: vec![entry("org:chewing.glass", vec![])] };
    let rejected = scope.change(&mut setup, change, &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    scope.change(&mut setup, ix::ScopeSetMaximumAge { seconds: 120 }, &scope.admin).unwrap();

    let bytes = setup.svm.get_account(&scope.key).unwrap().data;
    let hash = solana_sha256_hasher::hash(&bytes[intents_spec::registry::scope::SCOPE_HEADER_LEN..]).to_bytes();
    let narrow = |maximum| ix::ScopeNarrow {
        args: NarrowScopeArgs {
            remove: vec![],
            replace: vec![ScopeReplacement { entry_hash: hash, new_entry: capped(maximum) }],
        },
    };
    let rejected = scope.change(&mut setup, narrow(SOL + 1), &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    scope.change(&mut setup, narrow(500_000_000), &scope.admin).unwrap();
    scope.change(&mut setup, lock(ScopeLock::Frozen), &scope.admin).unwrap();

    let rejected = scope.change(&mut setup, ix::ScopeSetMaximumAge { seconds: 120 }, &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    let other = Keypair::new().pubkey();
    scope.change(&mut setup, ix::ScopeSetAuthority { authority: other }, &scope.admin).unwrap();

    let data = setup.svm.get_account(&scope.key).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    assert_eq!(stored.header.authority.0, other.to_bytes());
    assert_eq!(stored.header.lock().unwrap(), ScopeLock::Frozen);
}

/// The own scope names the scope that it follows, so a text cannot run under another scope in its
/// place, or under an account that the registry does not own.
#[test]
fn a_substituted_followed_scope_and_a_scope_owned_by_another_program_fail() -> Result<(), Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();

    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();
    let mut substituted = transaction.clone();
    let other = Scopes { key: Address::new_unique(), admin: Keypair::new() };
    let metas = substituted.iter_mut().flat_map(|instruction| instruction.accounts.iter_mut());
    metas.filter(|meta| meta.pubkey == scope.key).for_each(|meta| meta.pubkey = other.key);
    let rejected = send(&mut setup.svm, &substituted, &[&setup.payer]).unwrap_err();
    assert_eq!(rejected.error, verify_error(RegistryError::ScopeMissing), "{rejected}");

    let stored = setup.svm.get_account(&scope.key).unwrap();
    let unowned = solana_account::Account { owner: Address::default(), ..stored };
    setup.svm.set_account(scope.key, unowned).unwrap();
    let rejected = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(rejected.error, verify_error(ProgramError::IllegalOwner), "{rejected}");

    Ok(())
}

#[test]
fn the_scope_limits_the_signed_window() -> Result<(), Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 120).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();

    let system = setup.wallet.system_address();
    let text = setup.intent("system.token.transfer", system, Address::default(), SOL);
    let documents = setup.published.compile(&text, &setup.payer.pubkey())?;
    let plan = setup.planned_with(&[&documents], PlanTerms { relay_fee: None, issued_at: NOW - 61 })?;
    let instructions = setup.signed(&plan, None)?;

    let rejected = send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap_err();
    assert!(rejected.is(RegistryError::IntentExpired), "{rejected}");

    Ok(())
}

#[test]
fn a_text_for_one_index_fails_on_another_wallet_with_the_same_key_and_scope() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    let owner = Keypair::new();
    install(&mut setup, owner.insecure_clone(), scope.key).unwrap();
    let first = setup.wallet.address();
    let first_wallet = setup.wallet.system_address();
    let first_nonce = main_nonce(&setup.svm, &first).unwrap();
    let plan = setup.plan("system.token.transfer", first_wallet, Address::default(), SOL).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    let signature = owner.sign_message(statement.text.as_bytes());

    let other_identity = identity(owner.pubkey().as_ref(), VectorScope::Own, 1);
    setup.wallet = VectorSigner::new(setup.verifier, &other_identity, |_| Ok(Vec::new()));
    let other = setup.wallet.address();
    let other_wallet = setup.wallet.system_address();
    assert_ne!(first, other);
    assert_ne!(first_wallet, other_wallet);
    send(&mut setup.svm, &setup.wallet.initialize(&setup.payer.pubkey()), &[&setup.payer]).unwrap();
    setup.svm.airdrop(&other_wallet, 5 * SOL).unwrap();
    own_scope::create(&mut setup.svm, &setup.payer, &other_wallet).unwrap();
    crate::follows::follow(&mut setup.svm, &other_wallet, &scope.key);
    own_scope::bind(&mut setup.svm, &other_wallet).unwrap();
    assert_ne!(first_nonce, main_nonce(&setup.svm, &other).unwrap());

    let plan = setup.plan("system.token.transfer", other_wallet, Address::default(), SOL).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    let rejected = statement.instructions(signature.as_ref(), None).unwrap();
    let error = send(&mut setup.svm, &rejected, &[&setup.payer]).unwrap_err();
    assert_eq!(error.error, verify_error(VectorTextError::WrongSignature), "{error}");
    assert_eq!(lamports(&setup.svm, &other_wallet), 5 * SOL);
    sol_send(&mut setup, SOL).unwrap();
}
