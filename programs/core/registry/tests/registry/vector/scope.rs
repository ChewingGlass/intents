use anchor_lang::prelude::ProgramError;
use anchor_lang::InstructionData;
use intents_program_testing::definitions;
use intents_spec::registry::scope::{Scope, ScopeLock, ScopeOp, SCOPE_SEED};
use intents_spec::BaseType;
use registry::instruction as ix;
use registry::intent_args::AccountSlot;
use registry::{
    CreateScopeArgs, EntryName, MinimumAgeArgs, NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeGuardArgs,
    ScopeLimitArgs, ScopeReplacement, ScopeUpdate,
};

use crate::client::version;
use crate::flows::{interface_document, INTERFACE};
use crate::intents::{catalog, report};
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

    /// Sends `update` as `signer`.
    pub(crate) fn change(
        &self,
        setup: &mut Setup,
        update: ScopeUpdate,
        signer: &Keypair,
    ) -> Result<TransactionMetadata, Failure> {
        let instruction = self.change_instruction(setup, update, signer);

        send(&mut setup.svm, &[instruction], &[signer])
    }

    /// The `update_scope` instruction that `signer` signs.
    pub(crate) fn change_instruction(&self, setup: &Setup, update: ScopeUpdate, signer: &Keypair) -> Instruction {
        let versions = [setup.published.accounts.interface_version, setup.published.accounts.implementation_version];
        let accounts = [
            AccountMeta::new(self.key, false),
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(Address::default(), false),
            AccountMeta::new(self.pending(), false),
        ]
        .into_iter()
        .chain(versions.map(|version| AccountMeta::new_readonly(version, false)))
        .collect();

        Instruction { program_id: registry::ID, accounts, data: ix::UpdateScope { update }.data() }
    }

    pub(crate) fn pending(&self) -> Address {
        own_scope::pending(&self.key)
    }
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
    let interface = (!limits.is_empty()).then_some(AccountSlot::new(0));
    let implementation = (interface.is_some() && rule.starts_with("impl:")).then_some(AccountSlot::new(1));

    ScopeEntryArgs { rule: rule.into(), limits, interface, implementation, effect: 0 }
}

pub(crate) fn capped(maximum: u64) -> ScopeEntryArgs {
    let mut ceiling = [0; 32];
    ceiling[..8].copy_from_slice(&maximum.to_le_bytes());
    entry(
        "interface:solana.org/token.transfer@^1",
        vec![
            ScopeLimitArgs {
                input: solana_sha256_hasher::hash(b"amount").to_bytes(),
                value: ceiling,
                operator: ScopeOp::AtMost.into(),
                value_type: [BaseType::U64.into(), 0],
            },
            ScopeLimitArgs {
                input: solana_sha256_hasher::hash(b"mint").to_bytes(),
                value: [0; 32],
                operator: ScopeOp::Equal.into(),
                value_type: [BaseType::Mint.into(), 0],
            },
        ],
    )
}

fn sol_send(setup: &mut Setup, amount: u64) -> Result<TransactionMetadata, Failure> {
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), amount)?;
    let instructions = setup.signed(&plan, None)?;

    send(&mut setup.svm, &instructions, &[&setup.payer])
}

/// The service and the page write these tags by hand when they set up a scope.
#[test]
fn the_tags_of_a_scope_update_are_pinned() {
    let program = Address::new_from_array([1; 32]);
    let config = Address::new_from_array([2; 32]);
    let encoded = |update| ix::UpdateScope { update }.data()[8..].to_vec();

    let guard = ScopeUpdate::AddGuard(ScopeGuardArgs { program, config });
    assert_eq!(encoded(guard), [&[3][..], &[1; 32], &[2; 32]].concat());
    assert_eq!(encoded(ScopeUpdate::SetAuthority(program)), [&[7][..], &[1; 32]].concat());
    let minimum = ScopeUpdate::SetMinimumVersionAge(MinimumAgeArgs { version_seconds: 5, builder_slots: 6 });
    assert_eq!(encoded(minimum), [&[9][..], &5u64.to_le_bytes(), &6u64.to_le_bytes()].concat());
}

#[test]
fn the_three_rule_kinds_allow_a_send_and_empty_or_wrong_rules_refuse_it() {
    for rule in [
        Some("org:solana.org"),
        Some("interface:solana.org/token.transfer@^1"),
        Some("impl:solana.org/system.token.transfer@1.0.3"),
        Some("org:solana.foundation"),
        None,
    ] {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        let scope = Scopes::new();
        scope.create(&mut setup, rule.map(|rule| entry(rule, vec![])).into_iter().collect(), 300).unwrap();
        install(&mut setup, Keypair::new(), scope.key).unwrap();

        let result = sol_send(&mut setup, SOL);
        if rule.is_some_and(|rule| rule.contains("solana.org")) {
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
    assert_eq!(stored.entries.len(), 1);
    let entry = EntryName::of(&stored.entries[0]);
    let mut absent = capped(SOL);
    absent.limits.push(ScopeLimitArgs {
        input: solana_sha256_hasher::hash(b"memo").to_bytes(),
        value: solana_sha256_hasher::hash(b"almanac").to_bytes(),
        operator: ScopeOp::Equal.into(),
        value_type: [BaseType::String.into(), 0],
    });

    let change = NarrowScopeArgs { remove: vec![], replace: vec![ScopeReplacement { entry, new_entry: absent }] };
    scope.change(&mut setup, ScopeUpdate::Narrow(change), &scope.admin).unwrap();

    let rejected = sol_send(&mut setup, SOL).unwrap_err();
    assert!(rejected.is(RegistryError::OutOfScope), "{rejected}");
}

/// `token.transfer` 1.1.1, in which the second input is `receiver` and `to` is another input.
fn renamed_recipient() -> String {
    definitions::TOKEN_TRANSFER
        .replace(r#""version": "1.1.0""#, r#""version": "1.1.1""#)
        .replace(r#"{ "name": "to", "type": "address" }"#, r#"{ "name": "receiver", "type": "address" }"#)
        .replace(
            r#""optional": true }"#,
            r#""optional": true }, { "name": "to", "type": "address", "affects": false }"#,
        )
        .replace("to {inputs.to}", "to {inputs.receiver} for {inputs.to}")
}

/// A limit names its input, and an implementation reads that input by position. A new layout of the
/// major would let the limit hold on `to` while the transfer pays `receiver`.
#[test]
fn a_limited_input_keeps_its_place_after_its_interface_version_is_removed() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    let recipient = ScopeLimitArgs {
        input: solana_sha256_hasher::hash(b"to").to_bytes(),
        value: setup.recipient.to_bytes(),
        operator: ScopeOp::Equal.into(),
        value_type: [BaseType::Address.into(), 0],
    };
    let rule = entry("interface:solana.org/token.transfer@^1", vec![recipient]);
    scope.create(&mut setup, vec![rule], 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let organization = &setup.published.organization;
    let next_major = interface_document(organization, "2.0.0").unwrap();
    let renamed = catalog(organization).compile_interface(&renamed_recipient()).map_err(report).unwrap().bytes.clone();
    organization.publish_head(&mut setup.svm, INTERFACE, &next_major).unwrap();
    organization.remove_interface(&mut setup.svm, INTERFACE, &version(1, 1, 0)).unwrap();

    let published = organization.publish(&mut setup.svm, INTERFACE, &renamed, None);

    let refused = published.unwrap_err();
    assert!(refused.is(RegistryError::VersionRemoved), "{refused}");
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

    let rejected = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap_err();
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

        let change = ScopeUpdate::Widen(vec![entry("org:solana.org", vec![])]);
        let rejected = scope.change(&mut setup, change, &member).unwrap_err();
        assert!(rejected.is(RegistryError::WrongAuthority), "{rejected}");
    }
}

#[test]
fn a_loosening_takes_only_a_scope_change_as_the_pending_account() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    let loosen = || ScopeUpdate::SetMaximumAge(301);

    for other in other_layouts() {
        setup.svm.set_account(scope.pending(), other).unwrap();
        let refused = scope.change(&mut setup, loosen(), &scope.admin).unwrap_err();
        assert!(refused.is(ProgramError::InvalidAccountData) || refused.is(ProgramError::IllegalOwner), "{refused}");
    }

    setup.svm.set_account(scope.pending(), Default::default()).unwrap();
    scope.change(&mut setup, loosen(), &scope.admin).unwrap();
}

#[test]
fn a_locked_scope_only_tightens_and_a_frozen_scope_can_only_change_authority() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![capped(SOL)], 300).unwrap();
    let lock = |lock| ScopeUpdate::SetLock(u8::from(lock));
    scope.change(&mut setup, lock(ScopeLock::NarrowOnly), &scope.admin).unwrap();

    let rejected = scope.change(&mut setup, ScopeUpdate::SetMaximumAge(301), &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    let minimum = |version_seconds, builder_slots| {
        ScopeUpdate::SetMinimumVersionAge(MinimumAgeArgs { version_seconds, builder_slots })
    };
    scope.change(&mut setup, minimum(1, 1), &scope.admin).unwrap();
    for lower in [minimum(0, 1), minimum(1, 0)] {
        let rejected = scope.change(&mut setup, lower, &scope.admin).unwrap_err();
        assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    }

    let change = ScopeUpdate::Widen(vec![entry("org:solana.org", vec![])]);
    let rejected = scope.change(&mut setup, change, &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    scope.change(&mut setup, ScopeUpdate::SetMaximumAge(120), &scope.admin).unwrap();

    let bytes = setup.svm.get_account(&scope.key).unwrap().data;
    let entry = EntryName::of(&Scope::parse(&bytes).unwrap().entries[0]);
    let narrow = |maximum| {
        ScopeUpdate::Narrow(NarrowScopeArgs {
            remove: vec![],
            replace: vec![ScopeReplacement { entry, new_entry: capped(maximum) }],
        })
    };
    let rejected = scope.change(&mut setup, narrow(SOL + 1), &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    scope.change(&mut setup, narrow(500_000_000), &scope.admin).unwrap();
    scope.change(&mut setup, lock(ScopeLock::Frozen), &scope.admin).unwrap();

    let rejected = scope.change(&mut setup, ScopeUpdate::SetMaximumAge(120), &scope.admin).unwrap_err();
    assert!(rejected.is(RegistryError::ScopeLocked), "{rejected}");
    let other = Keypair::new().pubkey();
    scope.change(&mut setup, ScopeUpdate::SetAuthority(other), &scope.admin).unwrap();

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

const HALF_SOL: u64 = 500_000_000;

/// Entries of one key differ by their limits. A narrowing names each by its key and its hash, and a
/// replacement keeps the entries sorted.
#[test]
fn a_narrowing_names_each_entry_of_one_key_by_its_hash() {
    let stored_entries = |setup: &Setup, scope: &Scopes| {
        Scope::parse(&setup.svm.get_account(&scope.key).unwrap().data).unwrap().entries.to_vec()
    };
    let cap_of = |entry: &intents_spec::registry::scope::ScopeEntry| {
        let limit = entry.limits().unwrap().iter().find(|limit| limit.op() == Ok(ScopeOp::AtMost)).unwrap();

        u64::from_le_bytes(limit.value[..8].try_into().unwrap())
    };
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, [SOL, 2 * SOL, 3 * SOL, 4 * SOL].map(capped).into(), 300).unwrap();
    let entries = stored_entries(&setup, &scope);
    let name = |cap: u64| EntryName::of(entries.iter().find(|entry| cap_of(entry) == cap).unwrap());
    let narrow = |remove: Vec<EntryName>, replace: Vec<ScopeReplacement>| {
        ScopeUpdate::Narrow(NarrowScopeArgs { remove, replace })
    };

    let wrong_hash = EntryName { hash: [0; 32], ..name(SOL) };
    let wrong_key = EntryName { key: [0; 32], ..name(SOL) };
    let refusals = [
        narrow(vec![wrong_hash], vec![]),
        narrow(vec![wrong_key], vec![]),
        narrow(vec![name(SOL), name(SOL)], vec![]),
        narrow(vec![name(SOL)], vec![ScopeReplacement { entry: name(SOL), new_entry: capped(HALF_SOL) }]),
        narrow(vec![], vec![ScopeReplacement { entry: name(4 * SOL), new_entry: capped(SOL) }]),
    ];
    for update in refusals {
        let refused = scope.change(&mut setup, update, &scope.admin).unwrap_err();
        assert!(refused.is(RegistryError::InvalidScope), "{refused}");
    }

    let replace = ScopeReplacement { entry: name(4 * SOL), new_entry: capped(HALF_SOL) };
    scope.change(&mut setup, narrow(vec![name(2 * SOL)], vec![replace]), &scope.admin).unwrap();

    let kept = stored_entries(&setup, &scope);
    let mut caps: Vec<u64> = kept.iter().map(cap_of).collect();
    caps.sort_unstable();
    assert_eq!(caps, [HALF_SOL, SOL, 3 * SOL]);
    assert!(kept.windows(2).all(|pair| pair[0].compare(&pair[1]).is_lt()));
}

/// The cost of a send that the sixth allow entry of its key permits. Each entry before it reads the
/// same limited inputs.
#[test]
fn measure_a_send_past_five_entries_of_its_key() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, [256, 512, 768, 1024, 1280, SOL].map(capped).into(), 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let sent = sol_send(&mut setup, SOL).unwrap();

    println!("MEASURE send past five entries of its key: {} CU", sent.compute_units_consumed);
}

/// A scope whose data holds spare bytes after its last entry does not load, so no change can leave
/// an entry in them.
#[test]
fn a_scope_with_spare_bytes_does_not_load() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    let rules = ["org:a.org", "org:b.org", "org:c.org"];
    scope.create(&mut setup, rules.iter().map(|rule| entry(rule, vec![])).collect(), 300).unwrap();
    let mut account = setup.svm.get_account(&scope.key).unwrap();
    let middle = EntryName::of(&Scope::parse(&account.data).unwrap().entries[1]);
    account.data.extend_from_slice(&[0; intents_spec::registry::scope::SCOPE_ENTRY_LEN]);
    account.lamports = setup.svm.minimum_balance_for_rent_exemption(account.data.len());
    setup.svm.set_account(scope.key, account).unwrap();

    let narrow = NarrowScopeArgs { remove: vec![middle], replace: vec![] };
    let refused = scope.change(&mut setup, ScopeUpdate::Narrow(narrow), &scope.admin).unwrap_err();
    assert!(refused.is(RegistryError::InvalidScope), "{refused}");
}

/// Two replacements reorder the allow entries of one key, and a removal takes an entry of another
/// key. A restriction of that key then still binds each step.
#[test]
fn a_restriction_binds_after_replacements_reorder_its_key() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    let created = vec![capped(256), capped(512), capped(SOL), entry("org:a.org", vec![]), entry("org:b.org", vec![])];
    scope.create(&mut setup, created, 300).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let stored = Scope::parse(&setup.svm.get_account(&scope.key).unwrap().data).unwrap().entries.to_vec();
    let name = |cap: u64| {
        let cap = |entry: &&intents_spec::registry::scope::ScopeEntry| {
            entry
                .limits()
                .unwrap()
                .iter()
                .any(|limit| limit.op() == Ok(ScopeOp::AtMost) && limit.value[..8] == cap.to_le_bytes())
        };

        EntryName::of(stored.iter().find(cap).unwrap())
    };
    let other = EntryName::of(stored.iter().find(|entry| entry.rule() == Ok("org:a.org")).unwrap());

    let replace = vec![
        ScopeReplacement { entry: name(256), new_entry: capped(255) },
        ScopeReplacement { entry: name(512), new_entry: capped(1) },
    ];
    scope
        .change(&mut setup, ScopeUpdate::Narrow(NarrowScopeArgs { remove: vec![other], replace }), &scope.admin)
        .unwrap();
    let kept = Scope::parse(&setup.svm.get_account(&scope.key).unwrap().data).unwrap().entries.to_vec();
    assert_eq!(kept.len(), 4);
    assert!(kept.windows(2).all(|pair| pair[0].compare(&pair[1]).is_lt()));
    sol_send(&mut setup, 200).unwrap();

    let limit = super::scope_restrictions::restriction(capped(100));
    scope.change(&mut setup, ScopeUpdate::Widen(vec![limit]), &scope.admin).unwrap();
    sol_send(&mut setup, 1).unwrap();
    let refused = sol_send(&mut setup, 200).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");

    let deny = super::scope_restrictions::restriction(entry("interface:solana.org/token.transfer@^1", vec![]));
    scope.change(&mut setup, ScopeUpdate::Widen(vec![deny]), &scope.admin).unwrap();
    let refused = sol_send(&mut setup, 1).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
}
