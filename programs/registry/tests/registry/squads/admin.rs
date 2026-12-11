//! Each admin intent of the `bunker` organization through the bunker's real `execute`: the owner
//! signs the intent's text, the registry checks the static recipe, and the vault calls the bunker
//! instruction by a self-call (`programs/bunker/src/admin.rs`).

use anchor_lang::InstructionData;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_bunker_text::{
    owned_bunkers, BunkerAccount, ConfigAuthority, ScopeMode, StoredScope, NARROW_SCOPE_RULE, PROPOSE_OWNER_RULE,
    WIDEN_SCOPE_RULE,
};
use sdp_intents_check_call::bunker::{AcceptProof, BunkerOwner, OwnerChange, OwnerKind};
use sdp_intents_compiler::Catalog;
use sdp_intents_planner::Plan;
use sdp_intents_registry_client as registry_client;
use sdp_intents_spec::labels::Labels;
use sdp_intents_squads::VOTE;

use super::scope::{send_one, set_scope};
use super::*;
use crate::intents::spec_address;
use crate::svm::lamports;
use sdp_intents_spec::wire::DocumentKind;

const ADMIN_ORGANIZATION: &str = "bunker";
const TRANSFER: &str = "interface:chewing.glass/token.transfer@^1";

/// The interfaces of the `bunker` organization, each with its implementations.
const ADMIN_INTERFACES: [(&str, &str, &[&str]); 7] = [
    ("owner.propose", definitions::BUNKER_OWNER_PROPOSE, &[definitions::BUNKER_BUNKER_OWNER_PROPOSE]),
    (
        "owner.cancelProposal",
        definitions::BUNKER_OWNER_CANCEL_PROPOSAL,
        &[definitions::BUNKER_BUNKER_OWNER_CANCEL_PROPOSAL],
    ),
    ("settings.configure", definitions::BUNKER_SETTINGS_CONFIGURE, &[definitions::BUNKER_BUNKER_SETTINGS_CONFIGURE]),
    ("scope.widen", definitions::BUNKER_SCOPE_WIDEN, &[definitions::BUNKER_BUNKER_SCOPE_WIDEN]),
    ("scope.narrow", definitions::BUNKER_SCOPE_NARROW, &[definitions::BUNKER_BUNKER_SCOPE_NARROW]),
    ("vault.add", definitions::BUNKER_VAULT_ADD, &[definitions::BUNKER_BUNKER_VAULT_ADD]),
    (
        "configAuthority.set",
        definitions::BUNKER_CONFIG_AUTHORITY_SET,
        &[definitions::BUNKER_BUNKER_CONFIG_AUTHORITY_SET],
    ),
];

/// One admin intent: its interface and implementation documents, their ids, and the inputs.
pub(super) struct AdminIntent<'a> {
    interface: &'a str,
    implementation: &'a str,
    interface_id: &'a str,
    implementation_id: &'a str,
    inputs: String,
}

impl AdminIntent<'_> {
    pub(super) fn widen(vault: &Address, add: &[&str], mode: ScopeMode) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_SCOPE_WIDEN,
            implementation: definitions::BUNKER_BUNKER_SCOPE_WIDEN,
            interface_id: "bunker/scope.widen",
            implementation_id: "bunker/bunker.scope.widen",
            inputs: format!(
                r#"{{ "vault": "{vault}", "add": {}, "mode": "{}", "maxRent": "71270400" }}"#,
                json_list(add),
                mode.name()
            ),
        }
    }

    pub(super) fn narrow(vault: &Address, remove: &[&str], mode: ScopeMode) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_SCOPE_NARROW,
            implementation: definitions::BUNKER_BUNKER_SCOPE_NARROW,
            interface_id: "bunker/scope.narrow",
            implementation_id: "bunker/bunker.scope.narrow",
            inputs: format!(r#"{{ "vault": "{vault}", "remove": {}, "mode": "{}" }}"#, json_list(remove), mode.name()),
        }
    }

    fn propose(vault: &Address, owner: &Address, expires_at: u64) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_OWNER_PROPOSE,
            implementation: definitions::BUNKER_BUNKER_OWNER_PROPOSE,
            interface_id: "bunker/owner.propose",
            implementation_id: "bunker/bunker.owner.propose",
            inputs: format!(
                r#"{{ "vault": "{vault}", "owner": "{owner}", "ownerKind": "0", "expiresAt": "{expires_at}" }}"#
            ),
        }
    }

    fn cancel_proposal(vault: &Address) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_OWNER_CANCEL_PROPOSAL,
            implementation: definitions::BUNKER_BUNKER_OWNER_CANCEL_PROPOSAL,
            interface_id: "bunker/owner.cancelProposal",
            implementation_id: "bunker/bunker.owner.cancelProposal",
            inputs: format!(r#"{{ "vault": "{vault}" }}"#),
        }
    }

    fn configure(vault: &Address, seconds: u32) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_SETTINGS_CONFIGURE,
            implementation: definitions::BUNKER_BUNKER_SETTINGS_CONFIGURE,
            interface_id: "bunker/settings.configure",
            implementation_id: "bunker/bunker.settings.configure",
            inputs: format!(r#"{{ "vault": "{vault}", "maxMessageAgeSeconds": "{seconds}" }}"#),
        }
    }

    fn set_config_authority(vault: &Address, config_authority: &Address) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_CONFIG_AUTHORITY_SET,
            implementation: definitions::BUNKER_BUNKER_CONFIG_AUTHORITY_SET,
            interface_id: "bunker/configAuthority.set",
            implementation_id: "bunker/bunker.configAuthority.set",
            inputs: format!(r#"{{ "vault": "{vault}", "configAuthority": "{config_authority}" }}"#),
        }
    }

    fn add_vault(vault: &Address, index: u8) -> Self {
        AdminIntent {
            interface: definitions::BUNKER_VAULT_ADD,
            implementation: definitions::BUNKER_BUNKER_VAULT_ADD,
            interface_id: "bunker/vault.add",
            implementation_id: "bunker/bunker.vault.add",
            inputs: format!(r#"{{ "vault": "{vault}", "index": "{index}", "maxRent": "4000000" }}"#),
        }
    }
}

fn json_list(items: &[&str]) -> String {
    format!("[{}]", items.iter().map(|item| format!("\"{item}\"")).collect::<Vec<_>>().join(", "))
}

/// The catalog that knows the `bunker` organization.
fn admin_catalog() -> Catalog {
    Catalog::default()
        .with_publisher(ADMIN_ORGANIZATION, spec_address(&crate::client::organization_address(ADMIN_ORGANIZATION)))
}

/// Publishes the `bunker` organization's admin intents, each implementation approved, once.
pub(super) fn publish_admin(svm: &mut anchor_v2_testing::litesvm::LiteSVM) -> Result<(), Failure> {
    if svm.get_account(&crate::client::organization_address(ADMIN_ORGANIZATION)).is_some() {
        return Ok(());
    }

    let organization = Organization::create(svm, ADMIN_ORGANIZATION)?;
    for (interface_name, interface, implementations) in ADMIN_INTERFACES {
        let mut catalog = admin_catalog();
        let interface_document = catalog.compile_interface(interface).map_err(report)?.bytes.clone();
        let interface_index = organization.index(DocumentKind::Interface, interface_name);
        organization.publish_head(svm, interface_name, &interface_document)?;

        for implementation in implementations {
            let compiled = catalog.compile_implementation(implementation).map_err(report)?;
            let name = compiled.id.name.clone();
            let document = compiled.bytes.clone();
            let implementation_index = organization.index(DocumentKind::Implementation, &name);
            organization.publish(svm, &name, &document, Some(interface_index))?;

            let version = crate::fixture::DocumentTarget::of(&document)?.version;
            organization.approve(svm, &organization.approval(&interface_index, &implementation_index), &version)?;
        }
    }

    Ok(())
}

/// The plan of `intent` for the setup's vault. The relayer pays the fee, and the vault the rent.
fn admin_plan(setup: &mut Setup, relayer: &Keypair, intent: &AdminIntent<'_>) -> Result<Plan, Failure> {
    publish_admin(&mut setup.svm)?;
    let text = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "{}@^1", "implementation": "{}@^1", "inputs": {} }}"#,
        intent.interface_id, intent.implementation_id, intent.inputs
    );
    let mut catalog = admin_catalog();
    catalog.compile_interface(intent.interface).map_err(report)?;
    catalog.compile_implementation(intent.implementation).map_err(report)?;
    let documents = Documents::from_compiled(catalog.compile_intent(&text).map_err(report)?, &relayer.pubkey())
        .with_rent_payer(&setup.voter);

    prepare_for_voter(setup, &documents, &[], &[])
}

/// The owner's signed `intent`, run by the bunker's `execute`. Returns the text that the owner read.
pub(super) fn run_admin(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    intent: &AdminIntent<'_>,
) -> Result<String, Failure> {
    let plan = admin_plan(setup, relayer, intent)?;
    let call = bunker_call(setup, &plan, owner)?;
    send_signed_with(setup, owner, relayer, &call, &[])?;

    Ok(call.text)
}

/// The Unix time of the setup's clock, one hour later.
fn in_one_hour(setup: &Setup) -> u64 {
    let now = setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp;

    u64::try_from(now).unwrap_or_default().saturating_add(3_600)
}

/// `accept_owner` of the bunker of `owner` by the Ed25519 key `new_owner`, which pays and signs.
fn accept(setup: &mut Setup, owner: &Keypair, new_owner: &Keypair, expires_at: u64) -> Result<(), Failure> {
    let change = OwnerChange {
        bunker: bunker_addresses(&spec_address(&owner.pubkey()))?.bunker(),
        previous: BunkerOwner { owner: spec_address(&owner.pubkey()), kind: OwnerKind::Ed25519 },
        next: BunkerOwner { owner: spec_address(&new_owner.pubkey()), kind: OwnerKind::Ed25519 },
        expires_at,
    };
    let payer = spec_address(&new_owner.pubkey());
    let instruction =
        bunker_call::accept_owner_instruction(&payer, &change, &AcceptProof::TransactionSigner).map_err(failure)?;

    send(&mut setup.svm, new_owner, &[instruction], &[new_owner])
}

fn bunker_account(setup: &Setup, owner: &Keypair) -> Result<Vec<u8>, Failure> {
    let bunker = bunker_addresses(&spec_address(&owner.pubkey()))?.bunker();

    setup.svm.get_account(&solana(&bunker)).map(|account| account.data).ok_or_else(|| failure("no bunker".to_owned()))
}

/// The bunkers that the key account of `owner` of `kind` lists, or none when it has no account.
fn listed(setup: &Setup, owner: &Address, kind: OwnerKind) -> Result<Vec<sdp_intents_spec::Address>, Failure> {
    let key = Address::find_program_address(&[bunker::OWNER_KEY_SEED, &[kind.get()], owner.as_ref()], &bunker::ID).0;
    let Some(account) = setup.svm.get_account(&key) else { return Ok(Vec::new()) };

    owned_bunkers(&account.data, kind).map(<[_]>::to_vec).map_err(|error| failure(format!("{error:?}")))
}

/// The owner proposes an Ed25519 key, which accepts with its own funded transaction. The proposal
/// lists nothing. The accept moves the bunker between the two key accounts' lists, every text signed
/// before stops, and only the new owner's texts run.
#[test]
fn propose_then_accept_moves_the_bunker_and_only_the_new_owner_signs() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let new_owner = crate::svm::funded(&mut setup.svm, SOL).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).unwrap();
    let bunker = bunker_addresses(&spec_address(&owner.pubkey())).unwrap().bunker();
    let pending_plan = super::scope::send_plan_of(&setup, &relayer, Transfer::Static, &Address::new_unique()).unwrap();
    let pending = bunker_call_in(&setup, &pending_plan, &owner, 1).unwrap();

    let expires_at = in_one_hour(&setup);
    let text = run_admin(&mut setup, &owner, &relayer, &AdminIntent::propose(&vault, &new_owner.pubkey(), expires_at))
        .unwrap();
    assert!(text.contains(&format!("propose key {} of owner kind 0", new_owner.pubkey())), "{text}");
    assert!(text.contains(&format!("until unix time {expires_at}, and cancel every unexecuted text")), "{text}");
    assert!(listed(&setup, &new_owner.pubkey(), OwnerKind::Ed25519).unwrap().is_empty());
    let data = bunker_account(&setup, &owner).unwrap();
    assert_eq!(BunkerAccount::parse(&data).unwrap().owner(), spec_address(&owner.pubkey()));

    accept(&mut setup, &owner, &new_owner, expires_at).unwrap();
    let data = bunker_account(&setup, &owner).unwrap();
    let stored = BunkerAccount::parse(&data).unwrap();
    assert_eq!(stored.owner(), spec_address(&new_owner.pubkey()));
    assert_eq!(stored.owner_kind(), OwnerKind::Ed25519);
    assert_eq!(stored.owner_proposal(), None);
    assert!(listed(&setup, &owner.pubkey(), OwnerKind::Ed25519).unwrap().is_empty());
    assert_eq!(listed(&setup, &new_owner.pubkey(), OwnerKind::Ed25519).unwrap(), [bunker]);

    let stale = send_signed(&mut setup, &owner, &relayer, &pending, &pending.text.clone()).unwrap_err();
    assert!(stale.is(bunker::BunkerError::StaleNonce), "{stale}");
    let old_owner = send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap_err();
    assert!(old_owner.is(bunker::BunkerError::WrongSignature), "{old_owner}");
    let to = Address::new_unique();
    let plan = super::scope::send_plan_of(&setup, &relayer, Transfer::Static, &to).unwrap();
    let addresses = bunker_addresses(&spec_address(&owner.pubkey())).unwrap();
    let call = bunker_call_of(&setup, &plan, &new_owner, addresses, 0).unwrap();
    send_signed(&mut setup, &new_owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(lamports(&setup.svm, &to), SOL);
}

/// The owner's cancel intent clears the proposal, so the new key's accept then fails.
#[test]
fn a_cancelled_proposal_accepts_nothing() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let new_owner = crate::svm::funded(&mut setup.svm, SOL).unwrap();
    let vault = setup.voter;
    let expires_at = in_one_hour(&setup);
    run_admin(&mut setup, &owner, &relayer, &AdminIntent::propose(&vault, &new_owner.pubkey(), expires_at)).unwrap();

    let text = run_admin(&mut setup, &owner, &relayer, &AdminIntent::cancel_proposal(&vault)).unwrap();
    assert!(text.contains("cancel the owner proposal of bunker of"), "{text}");
    let refused = accept(&mut setup, &owner, &new_owner, expires_at).unwrap_err();
    assert!(refused.is(bunker::BunkerError::NoOwnerProposal), "{refused}");
}

/// The vault sets the longest window of the owner's texts. Every text signed before stops.
#[test]
fn configure_sets_the_message_lifetime_and_stops_unexecuted_texts() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    let pending_plan = super::scope::send_plan_of(&setup, &relayer, Transfer::Static, &Address::new_unique()).unwrap();
    let pending = bunker_call_in(&setup, &pending_plan, &owner, 1).unwrap();

    let text = run_admin(&mut setup, &owner, &relayer, &AdminIntent::configure(&vault, 86_400)).unwrap();
    assert!(text.contains("to 86400 seconds, and cancel every unexecuted text"), "{text}");
    let data = bunker_account(&setup, &owner).unwrap();
    assert_eq!(BunkerAccount::parse(&data).unwrap().maximum().seconds(), 86_400);

    let stale = send_signed(&mut setup, &owner, &relayer, &pending, &pending.text.clone()).unwrap_err();
    assert!(stale.is(bunker::BunkerError::StaleNonce), "{stale}");
    let unchanged = run_admin(&mut setup, &owner, &relayer, &AdminIntent::configure(&vault, 86_400)).unwrap_err();
    assert!(unchanged.error.contains("NoSettingsChange") || unchanged.is(bunker::BunkerError::NoSettingsChange));
}

/// A widening adds entries and pays their rent from the vault. A narrowing removes them and the
/// vault gets the rent back. Neither moves the mode the other way.
#[test]
fn widen_and_narrow_each_move_the_scope_one_way() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, SOL).unwrap();
    let before = lamports(&setup.svm, &vault);
    let [rent_0, rent_2, rent_3] = [0, 2, 3].map(|entries| {
        setup.svm.minimum_balance_for_rent_exemption(bunker_call::bunker_account_len(entries).unwrap_or(0))
    });

    run_admin(&mut setup, &owner, &relayer, &AdminIntent::widen(&vault, &[TRANSFER, "org:ore.com"], ScopeMode::Open))
        .unwrap();
    let data = bunker_account(&setup, &owner).unwrap();
    assert_eq!(StoredScope::parse(&data).unwrap().entries.len(), 2);
    assert_eq!(before - lamports(&setup.svm, &vault), rent_2 - rent_0);

    let scoped_widening = AdminIntent::widen(&vault, &[], ScopeMode::Scoped);
    assert!(admin_plan(&mut setup, &relayer, &scoped_widening).is_err());

    let admin = [WIDEN_SCOPE_RULE, NARROW_SCOPE_RULE];
    run_admin(&mut setup, &owner, &relayer, &AdminIntent::widen(&vault, &admin, ScopeMode::Open)).unwrap();
    let narrowed = AdminIntent::narrow(&vault, &["org:ore.com"], ScopeMode::Scoped);
    let text = run_admin(&mut setup, &owner, &relayer, &narrowed).unwrap();
    assert!(text.contains("set scope mode to scoped, and cancel every unexecuted text"), "{text}");
    let data = bunker_account(&setup, &owner).unwrap();
    let scope = StoredScope::parse(&data).unwrap();
    assert_eq!(scope.mode, ScopeMode::Scoped);
    assert_eq!(scope.entries.len(), 3);
    assert_eq!(before - lamports(&setup.svm, &vault), rent_3 - rent_0);

    let opening_narrowing = AdminIntent::narrow(&vault, &[], ScopeMode::Open);
    assert!(admin_plan(&mut setup, &relayer, &opening_narrowing).is_err());
    assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL);
}

/// The scope check holds for admin intents too: a scope without `propose_owner` refuses it.
#[test]
fn a_scope_without_propose_owner_refuses_it() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    set_scope(&mut setup, &owner, &relayer, &[TRANSFER], &[], ScopeMode::Scoped).unwrap();

    let intent = AdminIntent::propose(&vault, &Keypair::new().pubkey(), in_one_hour(&setup));
    let refused = run_admin(&mut setup, &owner, &relayer, &intent).unwrap_err();
    assert!(refused.is(bunker::BunkerError::OutOfScope), "{refused}");

    set_scope(&mut setup, &owner, &relayer, &[PROPOSE_OWNER_RULE], &[], ScopeMode::Scoped).unwrap();
    run_admin(&mut setup, &owner, &relayer, &intent).unwrap();
}

/// The vault adds vault 1: its wallet lookup names the bunker and index 1, and its own book labels
/// it `Vault 1`. A second add of the same vault is refused, and no unexecuted text stops.
#[test]
fn add_vault_creates_the_lookup_and_the_label_once() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    let addresses = bunker_addresses(&spec_address(&owner.pubkey())).unwrap();
    let bunker = addresses.bunker();
    let nonces_before = bunker_call::nonces(&bunker_account(&setup, &owner).unwrap()).unwrap();

    let text = run_admin(&mut setup, &owner, &relayer, &AdminIntent::add_vault(&vault, 1)).unwrap();
    let new_vault = Address::find_program_address(&[bunker::VAULT_SEED, bunker.0.as_ref(), &[1]], &bunker::ID).0;
    assert!(text.contains(&format!("add vault 1 at {new_vault} to bunker of")), "{text}");
    assert!(!text.contains("cancel every unexecuted text"), "{text}");

    let lookup = Address::find_program_address(&[bunker::WALLET_LOOKUP_SEED, new_vault.as_ref()], &bunker::ID).0;
    let lookup = setup.svm.get_account(&lookup).unwrap();
    assert_eq!(lookup.owner, bunker::ID);
    assert_eq!(lookup.data.get(9..41), Some(bunker.0.as_slice()));
    assert_eq!(lookup.data.get(41), Some(&1));

    let book = registry_client::labels_address(&spec_address(&new_vault), "").unwrap();
    let book = setup.svm.get_account(&solana(&book)).unwrap();
    let labels = Labels::parse(&book.data).unwrap();
    let (_, entry) = labels.find(&spec_address(&new_vault)).unwrap();
    assert_eq!(entry.label().unwrap(), "Vault 1");

    let after = bunker_call::nonces(&bunker_account(&setup, &owner).unwrap()).unwrap();
    assert_eq!(after.epoch, nonces_before.epoch);
    assert!(admin_plan(&mut setup, &relayer, &AdminIntent::add_vault(&vault, 1)).is_err());
}

/// The owner gives the config to a cold key by an admin intent whose text prints the key. The
/// owner's admin intents then refuse, the cold key calls `configure` directly, and the owner's other
/// intents still run.
#[test]
fn a_config_authority_takes_the_admin_calls_from_the_owner() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).unwrap();
    let cold = crate::svm::funded(&mut setup.svm, SOL).unwrap();

    let handover = AdminIntent::set_config_authority(&vault, &cold.pubkey());
    let text = run_admin(&mut setup, &owner, &relayer, &handover).unwrap();
    assert!(text.contains(&format!(" to {}, which alone then changes", cold.pubkey())), "{text}");
    let data = bunker_account(&setup, &owner).unwrap();
    let stored = BunkerAccount::parse(&data).unwrap().config_authority();
    assert_eq!(stored, ConfigAuthority::Key(spec_address(&cold.pubkey())));

    for intent in [AdminIntent::configure(&vault, 86_400), AdminIntent::set_config_authority(&vault, &vault)] {
        let refused = run_admin(&mut setup, &owner, &relayer, &intent).unwrap_err();
        assert!(refused.is(bunker::BunkerError::WrongAuthority), "{refused}");
    }

    send(&mut setup.svm, &cold, &[direct_configure(&owner, &cold, 86_400).unwrap()], &[&cold]).unwrap();
    let data = bunker_account(&setup, &owner).unwrap();
    assert_eq!(BunkerAccount::parse(&data).unwrap().maximum().seconds(), 86_400);

    assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL);
}

/// With a config authority, the owner's propose intent refuses and the authority proposes directly.
/// The new key accepts as it does after the vault's proposal.
#[test]
fn the_config_authority_proposes_as_the_vault_does() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    let cold = crate::svm::funded(&mut setup.svm, SOL).unwrap();
    let new_owner = crate::svm::funded(&mut setup.svm, SOL).unwrap();
    run_admin(&mut setup, &owner, &relayer, &AdminIntent::set_config_authority(&vault, &cold.pubkey())).unwrap();
    let expires_at = in_one_hour(&setup);

    let by_vault = AdminIntent::propose(&vault, &new_owner.pubkey(), expires_at);
    let refused = run_admin(&mut setup, &owner, &relayer, &by_vault).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongAuthority), "{refused}");

    let bunker = bunker_addresses(&spec_address(&owner.pubkey())).unwrap().bunker();
    let meta = |address, role| sdp_intents_planner::AccountMeta { address, role };
    let args = bunker::ProposeOwnerArgs { vault_index: 0, owner: new_owner.pubkey(), owner_kind: 0, expires_at };
    let propose = Instruction {
        program: spec_address(&bunker::ID),
        accounts: vec![
            meta(bunker, sdp_intents_spec::AccountRole::Writable),
            meta(spec_address(&cold.pubkey()), sdp_intents_spec::AccountRole::ReadonlySigner),
        ],
        data: bunker::instruction::ProposeOwner { args }.data(),
    };
    send(&mut setup.svm, &cold, &[propose], &[&cold]).unwrap();
    assert!(listed(&setup, &new_owner.pubkey(), OwnerKind::Ed25519).unwrap().is_empty());

    accept(&mut setup, &owner, &new_owner, expires_at).unwrap();
    assert_eq!(listed(&setup, &new_owner.pubkey(), OwnerKind::Ed25519).unwrap(), [bunker]);
}

/// `configure` of the bunker of `owner`, signed directly by `authority`.
fn direct_configure(owner: &Keypair, authority: &Keypair, seconds: u32) -> Result<Instruction, Failure> {
    let bunker = bunker_addresses(&spec_address(&owner.pubkey()))?.bunker();
    let meta = |address, role| sdp_intents_planner::AccountMeta { address, role };

    Ok(Instruction {
        program: spec_address(&bunker::ID),
        accounts: vec![
            meta(bunker, sdp_intents_spec::AccountRole::Writable),
            meta(spec_address(&authority.pubkey()), sdp_intents_spec::AccountRole::ReadonlySigner),
        ],
        data: bunker::instruction::Configure {
            args: bunker::ConfigureArgs { vault_index: 0, max_message_age_seconds: seconds },
        }
        .data(),
    })
}

/// The pause multisig pauses the bunker program with `set_paused`, which takes no intent. Every
/// execute then refuses, admin intents too. The owner's cancel and the config authority's direct
/// calls still run, so a stolen owner key can be replaced while no funds move.
#[test]
fn a_paused_bunker_program_refuses_execute_and_keeps_cancel_and_the_config_authority() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).unwrap();
    let cold = crate::svm::funded(&mut setup.svm, SOL).unwrap();
    run_admin(&mut setup, &owner, &relayer, &AdminIntent::set_config_authority(&vault, &cold.pubkey())).unwrap();

    let pauser = pause_authority();
    setup.svm.airdrop(&pauser.pubkey(), SOL).unwrap();
    let set_paused = |paused: bool| Instruction {
        program: spec_address(&bunker::ID),
        accounts: vec![
            sdp_intents_planner::AccountMeta {
                address: sdp_intents_bunker_text::BUNKER_PAUSE,
                role: sdp_intents_spec::AccountRole::Writable,
            },
            sdp_intents_planner::AccountMeta {
                address: spec_address(&pauser.pubkey()),
                role: sdp_intents_spec::AccountRole::WritableSigner,
            },
            sdp_intents_planner::AccountMeta {
                address: spec_address(&anchor_lang::system_program::ID),
                role: sdp_intents_spec::AccountRole::Readonly,
            },
        ],
        data: bunker::instruction::SetPaused { paused }.data(),
    };
    send(&mut setup.svm, &pauser, &[set_paused(true)], &[&pauser]).unwrap();

    let refused = send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap_err();
    assert!(refused.is(bunker::BunkerError::Paused), "{refused}");
    send(&mut setup.svm, &cold, &[direct_configure(&owner, &cold, 86_400).unwrap()], &[&cold]).unwrap();

    let addresses = bunker_addresses(&spec_address(&owner.pubkey())).unwrap();
    let data = bunker_account(&setup, &owner).unwrap();
    let nonces = bunker_call::nonces(&data).unwrap();
    let scope = bunker_call::CancelScope::All(nonces.epoch_nonce());
    let owner_address = spec_address(&owner.pubkey());
    let cancel = bunker_call::cancel_call(&owner_address, OwnerKind::Ed25519, &addresses, "mainnet", &scope).unwrap();
    send_signed(&mut setup, &owner, &relayer, &cancel, &cancel.text.clone()).unwrap();
    let after = bunker_call::nonces(&bunker_account(&setup, &owner).unwrap()).unwrap();
    assert_ne!(after.epoch, nonces.epoch);

    send(&mut setup.svm, &pauser, &[set_paused(false)], &[&pauser]).unwrap();
    assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL);
}
