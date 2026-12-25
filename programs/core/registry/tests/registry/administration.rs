//! The registry's own administration as intents, which the registry's builders build: approvals, the
//! head, removals, deprecations, authorities, the approval policy, and publishing. Each message names
//! its documents by id. The organization authority signs each change, and another key pays.
//!
//! The administered documents are `program.upgrade` with `bpf.program.upgrade` 2.1.0 approved, and
//! `bpf.program.upgrade` 2.2.0 published and not approved.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Plan;
use intents_program_testing::{prepare, Documents};
use intents_spec::wire::{DocumentKind, SemverV1};
use registry::state::index::Index;
use registry::state::semver;

use crate::client::{self, version, IndexChange};
use crate::execute::change_own_scope;
use crate::fixture::{read_index, write_buffer, Named, Organization};
use crate::intents::{catalog, intent_text, read, report};
use crate::svm::{failure, funded, pause_admin, pause_authority, registry_admin, send, send_plan, svm, Failure, SOL};
use crate::upgrade::publish_program_documents;
use crate::vector::own_scope;

pub(crate) const BPF_UPGRADE: &str = "bpf.program.upgrade";
/// 2026-11-14T20:00:00Z.
const END_OF_LIFE: u64 = 1_794_686_400;

/// Each administration interface with its implementation.
pub(crate) const OPERATIONS: [(&str, &str); 11] = [
    ("registry.approve", "intents.registry.approve"),
    ("registry.unapprove", "intents.registry.unapprove"),
    ("registry.setHead", "intents.registry.setHead"),
    ("registry.remove", "intents.registry.remove"),
    ("registry.deprecate", "intents.registry.deprecate"),
    ("registry.undeprecate", "intents.registry.undeprecate"),
    ("registry.setAuthority", "intents.registry.setAuthority"),
    ("registry.setApprovalPolicy", "intents.registry.setApprovalPolicy"),
    ("registry.publish", "intents.registry.publish"),
    ("registry.setDefinitionPaused", "intents.registry.setDefinitionPaused"),
    ("registry.setDefinitionPauseAuthority", "intents.registry.setDefinitionPauseAuthority"),
];

/// `bpf.program.upgrade` at another version, or under another name.
pub(crate) fn bpf_upgrade_document(organization: &Organization, name: &str, version: &str) -> Result<Vec<u8>, Failure> {
    let json = read(&format!("implementations/{BPF_UPGRADE}"))?
        .replace(r#""id": "chewing.glass/bpf.program.upgrade""#, &format!(r#""id": "chewing.glass/{name}""#))
        .replace(r#""version": "2.1.0""#, &format!(r#""version": "{version}""#));
    let mut catalog = catalog(organization);
    catalog.compile_interface(&read("interfaces/program/upgrade")?).map_err(report)?;

    Ok(catalog.compile_implementation(&json).map_err(report)?.bytes.clone())
}

/// Publishes and approves each administration document.
pub(crate) fn publish_administration(svm: &mut LiteSVM, organization: &Organization) -> Result<(), Failure> {
    for (interface_name, implementation_name) in OPERATIONS {
        let mut catalog = catalog(organization);
        let interface = catalog.compile_interface(&read(&format!("interfaces/{interface_name}"))?).map_err(report)?;
        let interface = interface.bytes.clone();
        let implementation = catalog
            .compile_implementation(&read(&format!("implementations/{implementation_name}"))?)
            .map_err(report)?
            .bytes
            .clone();
        let interface = Named { name: unversioned(interface_name), document: &interface };
        let implementation = Named { name: unversioned(implementation_name), document: &implementation };
        organization.publish_approved(svm, &interface, &implementation)?;
    }

    Ok(())
}

fn unversioned(name: &str) -> &str {
    name.split_once('@').map_or(name, |(id, _)| id)
}

/// The intent of one administration operation, compiled with its documents.
pub(crate) fn administration_documents(
    organization: &Organization,
    operation: (&str, &str),
    inputs: &str,
    fee_payer: &Address,
) -> Result<Documents, Failure> {
    let (interface, implementation) = operation;
    let mut catalog = catalog(organization);
    catalog.compile_interface(&read(&format!("interfaces/{interface}"))?).map_err(report)?;
    catalog.compile_implementation(&read(&format!("implementations/{implementation}"))?).map_err(report)?;
    let intent = intent_text(interface, implementation, inputs);

    Ok(Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, fee_payer))
}

struct Setup {
    svm: LiteSVM,
    organization: Organization,
    payer: Keypair,
    interface_index: Address,
    implementation_index: Address,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "chewing.glass")?;
    publish_program_documents(&mut svm, &organization)?;
    publish_administration(&mut svm, &organization)?;

    let interface_index = organization.index(DocumentKind::Interface, "program.upgrade");
    let implementation_index = organization.index(DocumentKind::Implementation, BPF_UPGRADE);
    let next = bpf_upgrade_document(&organization, BPF_UPGRADE, "2.2.0")?;
    organization.publish(&mut svm, BPF_UPGRADE, &next, Some(interface_index))?;
    let head = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: implementation_index,
    };
    send(&mut svm, &[head.set_head(&version(2, 1, 0))], &[&organization.authority])?;
    let payer = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, organization, payer, interface_index, implementation_index })
}

impl Setup {
    fn authority(&self) -> Address {
        self.organization.authority.pubkey()
    }

    /// The plan of `operation`, which the payer pays. The signer's verifier renders the same message.
    fn plan(&self, operation: (&str, &str), inputs: &str) -> Result<Plan, Failure> {
        let documents = administration_documents(&self.organization, operation, inputs, &self.payer.pubkey())?;
        let plan = prepare(&self.svm, &documents).map_err(|error| failure(error.to_string()))?;
        let verified = intents_program_testing::verify(&self.svm, &plan.transaction)
            .map_err(|error| failure(format!("{error:?}")))?;

        match verified.message == plan.message {
            true => Ok(plan),
            false => Err(failure(format!("the verifier read {}", verified.message))),
        }
    }

    fn send(&mut self, plan: &Plan) -> Result<(), Failure> {
        let authority = self.organization.authority.insecure_clone();

        send_plan(&mut self.svm, plan, &[&self.payer, &authority]).map(drop)
    }

    fn approval_inputs(&self, implementation: &str) -> String {
        format!(
            r#"{{ "authority": "{}", "interface": "chewing.glass/program.upgrade", "implementation": "{implementation}" }}"#,
            self.authority()
        )
    }

    fn document_inputs(&self, document: &str) -> String {
        format!(r#"{{ "authority": "{}", "document": "{document}" }}"#, self.authority())
    }

    fn index_data(&self, address: &Address) -> Vec<u8> {
        self.svm.get_account(address).map(|account| account.data).unwrap_or_default()
    }

    fn approvals(&self) -> Approvals {
        let implementation = self.index_data(&self.implementation_index);
        let interface = self.index_data(&self.interface_index);
        let approved = |index: Index<'_>| {
            index
                .versions
                .iter()
                .filter(|entry| entry.approved.get())
                .map(|entry| client::version_from_account(entry.version))
                .collect()
        };

        Approvals {
            entries: read_index(&implementation).map(approved).unwrap_or_default(),
            listed: read_index(&interface).is_ok_and(|index| index.approves(&self.implementation_index)),
        }
    }
}

/// The approved entries of `bpf.program.upgrade`, and whether the interface lists it. A version is approved
/// when both hold.
#[derive(Debug, PartialEq)]
struct Approvals {
    entries: Vec<SemverV1>,
    listed: bool,
}

fn approvals(entries: &[SemverV1], listed: bool) -> Approvals {
    Approvals { entries: entries.to_vec(), listed }
}

/// The registry's own code checks a minimum version age, so a change that its builder builds needs
/// no program data of the registry, also right after an upgrade.
#[test]
fn a_minimum_version_age_does_not_wait_for_an_upgrade_of_the_registry() {
    let mut setup = setup().unwrap();
    let authority = setup.organization.authority.insecure_clone();
    own_scope::set_defaults(&mut setup.svm, &["org:chewing.glass"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.payer, &authority.pubkey()).unwrap();
    let now = crate::version_age::Moment::now(&setup.svm).later(crate::version_age::MINIMUM.version_seconds, 10_000);
    now.set(&mut setup.svm);
    let minimum = registry::ScopeUpdate::SetMinimumVersionAge(crate::version_age::MINIMUM);
    change_own_scope(&mut setup.svm, &authority, minimum, &[]).unwrap();
    crate::version_age::redeploy(&mut setup.svm, &registry::ID, now.slot);

    let inputs = setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.2.0");
    let documents =
        administration_documents(&setup.organization, OPERATIONS[0], &inputs, &setup.payer.pubkey()).unwrap();
    let principal = intents_spec::Address(authority.pubkey().to_bytes());
    let request = intents_planner::PlanRequest { principal: Some(principal), ..documents.request() };
    let plan = intents_program_testing::prepare_request(&setup.svm, &request, Vec::new()).unwrap();
    setup.send(&plan).unwrap();

    assert_eq!(setup.approvals(), approvals(&[version(2, 1, 0), version(2, 2, 0)], true));
}

#[test]
fn the_approve_authority_approves_a_version_that_the_message_names() {
    let mut setup = setup().unwrap();
    let plan = setup.plan(OPERATIONS[0], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap();
    let expected = format!(
        "approve chewing.glass/bpf.program.upgrade@2.2.0 for chewing.glass/program.upgrade as {}; approved versions after: \"2.1.0, \
         2.2.0\"; \"each later version needs its own approval\"",
        setup.authority()
    );
    assert!(plan.message.contains(&expected), "{}", plan.message);
    assert_eq!(intents_program_testing::built(&plan).len(), 1);

    setup.send(&plan).unwrap();
    assert_eq!(setup.approvals(), approvals(&[version(2, 1, 0), version(2, 2, 0)], true));
}

/// Taking the implementation off the list withdraws every approval. Putting it back clears the
/// approved bit of every other version first, so the approval revives no earlier approval, and the
/// message names only 2.2.0 (F10).
#[test]
fn an_approval_after_an_unlisting_names_only_the_version_that_it_approves() {
    let mut setup = setup().unwrap();
    let off = setup.plan(OPERATIONS[1], &setup.approval_inputs("chewing.glass/bpf.program.upgrade")).unwrap();
    assert!(off.message.contains("for chewing.glass/program.upgrade as "), "{}", off.message);
    assert!(off.message.contains("; approved versions after: \"none\"\n\n"), "{}", off.message);
    setup.send(&off).unwrap();
    assert_eq!(setup.approvals(), approvals(&[version(2, 1, 0)], false));

    let back = setup.plan(OPERATIONS[0], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap();
    assert!(back.message.contains("approved versions after: 2.2.0;"), "{}", back.message);
    assert_eq!(intents_program_testing::built(&back).len(), 1);
    setup.send(&back).unwrap();
    assert_eq!(setup.approvals(), approvals(&[version(2, 2, 0)], true));
}

#[test]
fn the_approve_authority_unapproves_one_version() {
    let mut setup = setup().unwrap();
    let plan = setup.plan(OPERATIONS[1], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.1.0")).unwrap();
    assert!(plan
        .message
        .contains("unapprove chewing.glass/bpf.program.upgrade@2.1.0 for chewing.glass/program.upgrade"));
    assert!(plan.message.contains("; approved versions after: \"none\"\n\n"), "{}", plan.message);

    setup.send(&plan).unwrap();
    assert_eq!(setup.approvals(), approvals(&[], true));
}

/// After the implementation leaves the list, a version keeps its approved bit. The approve authority
/// can still clear the bit, and an approval of another version approves that version alone (F10).
#[test]
fn the_approve_authority_clears_a_version_while_the_implementation_is_off_the_list() {
    let mut setup = setup().unwrap();
    let off = setup.plan(OPERATIONS[1], &setup.approval_inputs("chewing.glass/bpf.program.upgrade")).unwrap();
    setup.send(&off).unwrap();
    assert_eq!(setup.approvals(), approvals(&[version(2, 1, 0)], false));

    let clear = setup.plan(OPERATIONS[1], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.1.0")).unwrap();
    setup.send(&clear).unwrap();
    assert_eq!(setup.approvals(), approvals(&[], false));

    let back = setup.plan(OPERATIONS[0], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap();
    setup.send(&back).unwrap();
    assert_eq!(setup.approvals(), approvals(&[version(2, 2, 0)], true));
}

#[test]
fn the_update_authority_moves_the_head_then_removes_the_old_version() {
    let mut setup = setup().unwrap();
    let head = setup.plan(OPERATIONS[2], &setup.document_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap();
    let expected = format!(
        "make implementation chewing.glass/bpf.program.upgrade@2.2.0 head as {}, in place of 2.1.0",
        setup.authority()
    );
    assert!(head.message.contains(&expected), "{}", head.message);
    setup.send(&head).unwrap();

    let refused =
        setup.plan(OPERATIONS[3], &setup.document_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap_err();
    assert!(refused.is(registry::RegistryError::RemovesHead), "{refused}");

    let remove = setup.plan(OPERATIONS[3], &setup.document_inputs("chewing.glass/bpf.program.upgrade@2.1.0")).unwrap();
    let authority = setup.authority();
    let expected = format!(
        "remove implementation chewing.glass/bpf.program.upgrade@2.1.0 as {authority}: it no longer plans, it cannot be \
         published again, and its rent goes to {authority}"
    );
    assert!(remove.message.contains(&expected), "{}", remove.message);
    setup.send(&remove).unwrap();

    let organization = setup.organization.address;
    let old =
        client::version_address(DocumentKind::Implementation, &organization, BPF_UPGRADE, &version(2, 1, 0)).unwrap();
    assert!(setup.svm.get_account(&old).is_none_or(|account| account.lamports == 0));
    let data = setup.index_data(&setup.implementation_index);
    let index = read_index(&data).unwrap();
    assert!(index.entry(&semver(2, 1, 0)).unwrap().removed.get());
    assert!(index.header.head == semver(2, 2, 0));
}

#[test]
fn the_update_authority_deprecates_a_document_and_clears_the_mark() {
    let mut setup = setup().unwrap();
    let inputs = format!(
        r#"{{ "authority": "{}", "document": "chewing.glass/program.setIdl", "replacement": "chewing.glass/program.upgrade",
            "endOfLife": "{END_OF_LIFE}" }}"#,
        setup.authority()
    );
    let plan = setup.plan(OPERATIONS[4], &inputs).unwrap();
    let expected = format!(
        "deprecate interface chewing.glass/program.setIdl as {}; replaced by chewing.glass/program.upgrade; end of life \
         \"2026-11-14T20:00:00Z\"",
        setup.authority()
    );
    assert!(plan.message.contains(&expected), "{}", plan.message);
    setup.send(&plan).unwrap();

    let set_idl = setup.organization.index(DocumentKind::Interface, "program.setIdl");
    let data = setup.index_data(&set_idl);
    let header = read_index(&data).unwrap().header;
    assert!(header.deprecated.get() && header.replaced_by == setup.interface_index);
    assert_eq!(header.end_of_life.get(), END_OF_LIFE);

    let clear = setup.plan(OPERATIONS[5], &setup.document_inputs("chewing.glass/program.setIdl")).unwrap();
    assert!(clear.message.contains("clear deprecation of interface chewing.glass/program.setIdl as "));
    setup.send(&clear).unwrap();
    assert!(!read_index(&setup.index_data(&set_idl)).unwrap().header.deprecated.get());
}

#[test]
fn authorities_hand_their_roles_to_other_keys() {
    let mut setup = setup().unwrap();
    let authority = setup.authority();
    let next = Address::new_unique();
    let inputs = |document: &str, role: &str| {
        format!(
            r#"{{ "authority": "{authority}", "document": "{document}", "role": "{role}", "newAuthority": "{next}" }}"#
        )
    };

    let update = setup.plan(OPERATIONS[6], &inputs("chewing.glass/bpf.program.upgrade", "update")).unwrap();
    let expected = format!(
        "set update authority of implementation chewing.glass/bpf.program.upgrade to {next} as {authority}, in place of \
         \"the organization authority, now {authority}\""
    );
    assert!(update.message.contains(&expected), "{}", update.message);
    setup.send(&update).unwrap();
    assert!(read_index(&setup.index_data(&setup.implementation_index)).unwrap().header.update_authority == next);

    let refused = setup.plan(OPERATIONS[6], &inputs("chewing.glass/bpf.program.upgrade", "approve")).unwrap_err();
    assert!(refused.is(registry::RegistryError::WrongIndexKind), "{refused}");

    let approve = setup.plan(OPERATIONS[6], &inputs("chewing.glass/program.upgrade", "approve")).unwrap();
    assert!(approve.message.contains("set approve authority of interface chewing.glass/program.upgrade to "));
    setup.send(&approve).unwrap();
    assert!(read_index(&setup.index_data(&setup.interface_index)).unwrap().header.approve_authority == next);

    let organization = setup.plan(OPERATIONS[6], &inputs("chewing.glass", "organization")).unwrap();
    let expected = format!(
        "set organization authority of organization chewing.glass to {next} as {authority}, in place of {authority}"
    );
    assert!(organization.message.contains(&expected), "{}", organization.message);
    setup.send(&organization).unwrap();
    let data = setup.svm.get_account(&setup.organization.address).unwrap().data;
    assert_eq!(&data[8..40], next.as_ref());
}

#[test]
fn the_approve_authority_sets_the_approval_policy() {
    let mut setup = setup().unwrap();
    let inputs = format!(
        r#"{{ "authority": "{}", "interface": "chewing.glass/program.upgrade", "approveNewVersions": true }}"#,
        setup.authority()
    );
    let plan = setup.plan(OPERATIONS[7], &inputs).unwrap();
    assert!(
        plan.message.contains(
            "to: \"approve later versions at the same or a better tier. Exclude implementations with a builder \
             pin\"; in place of: \"approve each version by hand\"\n\n"
        ),
        "{}",
        plan.message
    );

    setup.send(&plan).unwrap();
    assert!(read_index(&setup.index_data(&setup.interface_index)).unwrap().header.approve_new_versions.get());
}

/// The payer writes the buffer, which needs no authority. The organization authority publishes it,
/// and reads the document's id and hash in the message.
#[test]
fn the_update_authority_publishes_a_buffer_that_the_message_names() {
    let mut setup = setup().unwrap();
    let document = bpf_upgrade_document(&setup.organization, BPF_UPGRADE, "2.3.0").unwrap();
    let payer = setup.payer.insecure_clone();
    let buffer = write_buffer(&mut setup.svm, &payer, &document).unwrap();
    let inputs = format!(r#"{{ "authority": "{}", "buffer": "{buffer}" }}"#, setup.authority());

    let plan = setup.plan(OPERATIONS[8], &inputs).unwrap();
    let hash: String = anchor_lang::sha256(&document).iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = format!(
        "publish implementation chewing.glass/bpf.program.upgrade@2.3.0 from buffer {buffer} as {}; its SHA-256 is {hash}; \
         \"it implements chewing.glass/program.upgrade@^2.0.0; it is not approved until the interface's approve \
         authority approves it; the head stays 2.1.0\"",
        setup.authority()
    );
    assert!(plan.message.contains(&expected), "{}", plan.message);

    setup.send(&plan).unwrap();
    let data = setup.index_data(&setup.implementation_index);
    assert!(read_index(&data).unwrap().entry(&semver(2, 3, 0)).is_some());
    assert!(setup.svm.get_account(&buffer).is_none_or(|account| account.lamports == 0));
}

/// The writer changes the buffer after the plan. The builder reads other bytes under
/// `execute`, so the publish fails and the version stays unpublished. The new version has
/// another version address, which the plan does not pass, and its id text still names the old
/// version. The builder then refuses before `execute` compares the outputs.
#[test]
fn execute_refuses_a_publish_after_the_buffer_changed() {
    const MISSING_ACCOUNTS: u32 = 0x5d1b_0003;
    const REFUSED: u32 = 0x5d1b_0005;
    let mut setup = setup().unwrap();
    let document = bpf_upgrade_document(&setup.organization, BPF_UPGRADE, "2.3.0").unwrap();
    let payer = setup.payer.insecure_clone();
    let buffer = write_buffer(&mut setup.svm, &payer, &document).unwrap();
    let inputs = format!(r#"{{ "authority": "{}", "buffer": "{buffer}" }}"#, setup.authority());
    let plan = setup.plan(OPERATIONS[8], &inputs).unwrap();

    let other = bpf_upgrade_document(&setup.organization, BPF_UPGRADE, "2.4.0").unwrap();
    let document_len = u16::try_from(document.len()).unwrap();
    let rewrite = client::write_buffer(&payer.pubkey(), buffer_id(&document), document_len, 0, &other[..128]);
    send(&mut setup.svm, &[rewrite], &[&payer]).unwrap();

    let failed = setup.send(&plan).unwrap_err();
    let builder_refused = matches!(failed.custom_code(), Some(MISSING_ACCOUNTS | REFUSED));
    assert!(failed.is(registry::RegistryError::WrongOutputs) || builder_refused, "{failed}");
    let data = setup.index_data(&setup.implementation_index);
    assert!(read_index(&data).unwrap().entry(&semver(2, 3, 0)).is_none());
}

/// The buffer id that `fixture::write_buffer` picks for a document.
fn buffer_id(document: &[u8]) -> u32 {
    anchor_lang::sha256(document).first_chunk::<4>().map(|bytes| u32::from_le_bytes(*bytes)).unwrap_or_default()
}

/// The builder names the interface version below a new one, and `publish` refuses a version that
/// moves an input of it.
#[test]
fn the_publish_builder_checks_an_interface_version_against_the_one_below() {
    let mut setup = setup().unwrap();
    let interface = |version: &str, swapped: bool| {
        let mut text = read("interfaces/program/upgrade")
            .unwrap()
            .replace(r#""version": "2.0.0""#, &format!(r#""version": "{version}""#));
        if swapped {
            text = text
                .replacen(r#""name": "buffer""#, r#""name": "swap""#, 1)
                .replacen(r#""name": "program""#, r#""name": "buffer""#, 1)
                .replacen(r#""name": "swap""#, r#""name": "program""#, 1);
        }

        catalog(&setup.organization).compile_interface(&text).map_err(report).unwrap().bytes.clone()
    };
    let payer = setup.payer.insecure_clone();
    let plan_for = |setup: &mut Setup, document: &[u8]| {
        let buffer = write_buffer(&mut setup.svm, &payer, document).unwrap();
        let inputs = format!(r#"{{ "authority": "{}", "buffer": "{buffer}" }}"#, setup.authority());

        setup.plan(OPERATIONS[8], &inputs)
    };

    let (swapped, compatible) = (interface("2.1.0", true), interface("2.1.0", false));
    let refused = plan_for(&mut setup, &swapped).unwrap_err();
    assert!(refused.is(registry::RegistryError::IncompatibleVersion), "{refused}");

    let plan = plan_for(&mut setup, &compatible).unwrap();
    setup.send(&plan).unwrap();
    let data = setup.index_data(&setup.interface_index);
    assert!(read_index(&data).unwrap().entry(&semver(2, 1, 0)).is_some());
}

#[test]
fn publishing_a_new_implementation_creates_its_index() {
    let mut setup = setup().unwrap();
    let document = bpf_upgrade_document(&setup.organization, "bpf.program.upgradeNext", "1.0.0").unwrap();
    let authority = setup.organization.authority.insecure_clone();
    let buffer = write_buffer(&mut setup.svm, &authority, &document).unwrap();
    let inputs = format!(r#"{{ "authority": "{}", "buffer": "{buffer}" }}"#, setup.authority());

    let plan = setup.plan(OPERATIONS[8], &inputs).unwrap();
    assert!(plan.message.contains("publish implementation chewing.glass/bpf.program.upgradeNext@1.0.0 from buffer "));
    assert!(
        plan.message.contains(
            "; it creates the index, whose authorities are the organization authority; it is not approved until the \
             interface's approve authority approves it; no version is the head\"\n\n"
        ),
        "{}",
        plan.message
    );
    assert_eq!(intents_program_testing::built(&plan).len(), 1, "publish creates the index");

    setup.send(&plan).unwrap();
    let index = setup.organization.index(DocumentKind::Implementation, "bpf.program.upgradeNext");
    let data = setup.index_data(&index);
    let index = read_index(&data).unwrap();
    assert!(index.entry(&semver(1, 0, 0)).is_some() && index.header.interface == setup.interface_index);
}

/// The builder reads no authority. The approval that it builds refuses the signer.
#[test]
fn the_registry_refuses_a_signer_that_is_not_the_authority() {
    let setup = setup().unwrap();
    let inputs = format!(
        r#"{{ "authority": "{}", "interface": "chewing.glass/program.upgrade", "implementation": "chewing.glass/bpf.program.upgrade@2.2.0" }}"#,
        setup.payer.pubkey()
    );

    let refused = setup.plan(OPERATIONS[0], &inputs).unwrap_err();
    assert!(refused.is(registry::RegistryError::WrongAuthority), "{refused}");
}

/// The authority approves 2.2.0 by hand after the plan. The builder refuses under `execute`,
/// because the version is approved already.
#[test]
fn execute_refuses_an_approval_after_the_state_changed() {
    let mut setup = setup().unwrap();
    let plan = setup.plan(OPERATIONS[0], &setup.approval_inputs("chewing.glass/bpf.program.upgrade@2.2.0")).unwrap();

    let approval = setup.organization.approval(&setup.interface_index, &setup.implementation_index);
    let authority = setup.organization.authority.insecure_clone();
    send(&mut setup.svm, &[approval.approve(&authority.pubkey(), &version(2, 2, 0))], &[&authority]).unwrap();

    assert!(setup.send(&plan).is_err());
}

#[test]
fn the_pause_authority_pauses_a_definition_and_execute_refuses_it() -> Result<(), Failure> {
    let mut setup = setup()?;
    let admin = pause_admin();
    let pauser = setup.organization.authority.insecure_clone();
    let handover = client::set_definition_pause_authority(&admin.pubkey(), &pauser.pubkey());
    send(&mut setup.svm, &[handover], &[&admin])?;

    let policy = format!(
        r#"{{ "authority": "{}", "interface": "chewing.glass/program.upgrade", "approveNewVersions": true }}"#,
        setup.authority()
    );
    let signed_before = setup.plan(OPERATIONS[7], &policy)?;
    let pause = format!(
        r#"{{ "authority": "{}", "document": "chewing.glass/intents.registry.setApprovalPolicy", "paused": true }}"#,
        pauser.pubkey()
    );
    let plan = setup.plan(OPERATIONS[9], &pause)?;
    let expected = format!(
        "set paused of implementation chewing.glass/intents.registry.setApprovalPolicy to true as definition pause \
         authority {}; while it is paused, no intent that uses it begins",
        pauser.pubkey()
    );

    assert!(plan.message.contains(&expected), "{}", plan.message);
    setup.send(&plan)?;

    let refused = setup.send(&signed_before).err();
    assert!(refused.is_some_and(|err| err.is(registry::RegistryError::DefinitionPaused)));
    assert!(setup.plan(OPERATIONS[7], &policy).is_err());

    let index = setup.organization.index(DocumentKind::Implementation, "intents.registry.setApprovalPolicy");
    let resume = client::set_definition_paused(&admin.pubkey(), &index, false);
    send(&mut setup.svm, &[resume], &[&admin])?;
    setup.send(&signed_before)
}

fn assert_pause_toggle_refused(svm: &mut LiteSVM, signer: &Keypair, index: &Address, paused: bool) {
    let instruction = client::set_definition_paused(&signer.pubkey(), index, paused);
    let refused = send(svm, &[instruction], &[signer]).err();
    let expected =
        if paused { registry::RegistryError::NotPauseAuthority } else { registry::RegistryError::NotPauseAdmin };

    assert!(refused.is_some_and(|err| err.is(expected)));
}

fn is_paused(svm: &LiteSVM, index: &Address) -> Result<bool, Failure> {
    let stored = svm.get_account(index).ok_or_else(|| failure("missing index".into()))?;
    let view = intents_registry_client::IndexView::parse(&stored.data).map_err(|error| failure(error.to_string()))?;

    Ok(view.paused())
}

#[test]
fn the_pause_authority_only_pauses_and_the_pause_admin_pauses_and_unpauses() -> Result<(), Failure> {
    let mut setup = setup()?;
    let admin = pause_admin();
    let authority = pause_authority();
    let index = setup.implementation_index;

    send(&mut setup.svm, &[client::set_definition_paused(&authority.pubkey(), &index, true)], &[&authority])?;
    assert!(is_paused(&setup.svm, &index)?);
    assert_pause_toggle_refused(&mut setup.svm, &authority, &index, false);
    assert!(is_paused(&setup.svm, &index)?);

    send(&mut setup.svm, &[client::set_definition_paused(&admin.pubkey(), &index, false)], &[&admin])?;
    assert!(!is_paused(&setup.svm, &index)?);

    send(&mut setup.svm, &[client::set_definition_paused(&admin.pubkey(), &index, true)], &[&admin])?;
    assert!(is_paused(&setup.svm, &index)?);

    Ok(())
}

#[test]
fn the_pause_admin_rotates_the_pause_authority_without_unpausing_a_definition() -> Result<(), Failure> {
    let mut setup = setup()?;
    let admin = pause_admin();
    let authority = pause_authority();
    let outsider = funded(&mut setup.svm, SOL)?;
    let next = funded(&mut setup.svm, SOL)?;
    let index = setup.implementation_index;
    assert_pause_toggle_refused(&mut setup.svm, &outsider, &index, true);

    let pause = client::set_definition_paused(&authority.pubkey(), &index, true);
    send(&mut setup.svm, &[pause], &[&authority])?;

    for signer in [&authority, &outsider, &registry_admin()] {
        let rotate = client::set_definition_pause_authority(&signer.pubkey(), &next.pubkey());
        let refused = send(&mut setup.svm, &[rotate], &[signer]).err();
        assert!(refused.is_some_and(|err| err.is(registry::RegistryError::NotPauseAdmin)));
    }

    assert_pause_toggle_refused(&mut setup.svm, &outsider, &index, false);
    let inputs = format!(r#"{{ "pauseAdmin": "{}", "newPauseAuthority": "{}" }}"#, admin.pubkey(), next.pubkey());
    let plan = setup.plan(OPERATIONS[10], &inputs)?;
    let message =
        format!("set definition pause authority to {} as definition pause admin {}", next.pubkey(), admin.pubkey());
    assert!(plan.message.contains(&message), "{}", plan.message);

    let before = setup.svm.get_account(&index).ok_or_else(|| failure("missing index".into()))?;
    send_plan(&mut setup.svm, &plan, &[&setup.payer, &admin])?;
    assert_eq!(setup.svm.get_account(&index), Some(before));
    assert_pause_toggle_refused(&mut setup.svm, &authority, &index, false);
    assert_pause_toggle_refused(&mut setup.svm, &authority, &index, true);

    assert_pause_toggle_refused(&mut setup.svm, &next, &index, false);
    send(&mut setup.svm, &[client::set_definition_paused(&next.pubkey(), &index, true)], &[&next])?;

    Ok(())
}

#[test]
fn only_the_upgrade_authority_replaces_the_pause_admin() -> Result<(), Failure> {
    let mut setup = setup()?;
    let upgrade = registry_admin();
    let old = pause_admin();
    let authority = pause_authority();
    let next = funded(&mut setup.svm, SOL)?;
    let index = setup.implementation_index;
    let pause = client::set_definition_paused(&authority.pubkey(), &index, true);
    send(&mut setup.svm, &[pause], &[&authority])?;
    let before = setup.svm.get_account(&index).ok_or_else(|| failure("missing index".into()))?;

    for signer in [&old, &authority, &next] {
        let rotate = client::set_definition_pause_admin(&signer.pubkey(), &next.pubkey());
        let refused = send(&mut setup.svm, &[rotate], &[signer]).err();
        assert!(refused.is_some_and(|err| err.is(registry::RegistryError::NotUpgradeAuthority)));
    }

    let rotate = client::set_definition_pause_admin(&upgrade.pubkey(), &next.pubkey());
    send(&mut setup.svm, &[rotate], &[&upgrade])?;
    assert_eq!(setup.svm.get_account(&index), Some(before));

    let stored = setup.svm.get_account(&client::config_address()).ok_or_else(|| failure("missing config".into()))?;
    let config =
        intents_registry_client::ConfigView::parse(&stored.data).map_err(|error| failure(error.to_string()))?;
    assert_eq!(config.pause_admin().0, next.pubkey().to_bytes());
    assert_eq!(config.pause_authority().0, authority.pubkey().to_bytes());
    assert_pause_toggle_refused(&mut setup.svm, &old, &index, false);

    let stale = client::set_definition_pause_authority(&old.pubkey(), &next.pubkey());
    let refused = send(&mut setup.svm, &[stale], &[&old]).err();
    assert!(refused.is_some_and(|err| err.is(registry::RegistryError::NotPauseAdmin)));
    let handover = client::set_definition_pause_authority(&next.pubkey(), &old.pubkey());
    send(&mut setup.svm, &[handover], &[&next])?;

    Ok(())
}
