//! Governance of the registry through a multisig. The vault is the approve authority of
//! `program.upgrade`, and a member proposes `chewing.glass/intents.registry.approve` as a stated
//! intent, so the proposal's message names the implementation version and the interface. A vote and
//! the execution take the approval as their output intent, and the execution approves the version.

use anchor_v2_testing::Signer;
use intents_spec::wire::DocumentKind;
use intents_squads::{EXECUTE, INITIATE, VOTE};
use registry::state::index::Index;
use registry::state::semver;

use super::*;
use crate::administration::{
    administration_documents, bpf_upgrade_document, publish_administration, BPF_UPGRADE, OPERATIONS,
};
use crate::client::IndexChange;
use crate::svm::send_plan;
use crate::upgrade::publish_program_documents;

/// Publishes `program.upgrade` with `bpf.program.upgrade` 2.1.0 approved and 2.2.0 not, and the
/// administration documents. The organization authority makes the vault the interface's approve
/// authority.
fn registry_setup(setup: &mut Setup) -> Result<(), Failure> {
    publish_program_documents(&mut setup.svm, &setup.organization)?;
    publish_administration(&mut setup.svm, &setup.organization)?;

    let interface_index = setup.organization.index(DocumentKind::Interface, "program.upgrade");
    let next = bpf_upgrade_document(&setup.organization, BPF_UPGRADE, "2.2.0")?;
    setup.organization.publish(&mut setup.svm, BPF_UPGRADE, &next, Some(interface_index))?;

    let change = IndexChange {
        authority: setup.organization.authority.pubkey(),
        organization: setup.organization.address,
        index: interface_index,
    };
    let authority = setup.organization.authority.insecure_clone();

    crate::svm::send(&mut setup.svm, &[change.set_approve_authority(&setup.vault)], &[&authority]).map(drop)
}

fn approval_inputs(setup: &Setup) -> String {
    format!(
        r#"{{ "authority": "{}", "interface": "chewing.glass/program.upgrade", "implementation": "chewing.glass/bpf.program.upgrade@2.2.0" }}"#,
        setup.vault
    )
}

/// The proposal of the approval at the next index by `setup.voter`.
fn propose_approval(setup: &Setup, fee_payer: &Address) -> Result<Plan, Failure> {
    let transaction = stated_text("registry.approve", "intents.registry.approve", &approval_inputs(setup));
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(&read("interfaces/registry/approve")?).map_err(report)?;
    catalog.compile_implementation(&read("implementations/intents/registry/approve")?).map_err(report)?;

    propose(setup, catalog, &transaction, fee_payer, &ProposalOptions::default())
}

fn vote_on_approval(setup: &Setup, vote: Vote, fee_payer: &Address) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, NEXT_INDEX, fee_payer)?;
    let output_intent =
        administration_documents(&setup.organization, OPERATIONS[0], &approval_inputs(setup), &setup.vault)?;

    prepare_for_voter(setup, &documents, &[output_intent.as_output_intent(spec_address(&setup.vault))])
}

fn approves_next_version(setup: &Setup) -> bool {
    let index = setup.organization.index(DocumentKind::Implementation, BPF_UPGRADE);
    let data = setup.svm.get_account(&index).map(|account| account.data).unwrap_or_default();

    Index::parse(&data).is_ok_and(|index| index.entry(&semver(2, 2, 0)).is_some_and(|entry| entry.approved.get()))
}

#[test]
fn a_member_proposes_approves_and_executes_a_registry_approval() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    registry_setup(&mut setup).unwrap();
    let approval = format!(
        "approve chewing.glass/bpf.program.upgrade@2.2.0 for chewing.glass/program.upgrade as {}; approved versions \
         after: \"2.1.0, 2.2.0\"",
        setup.vault_label()
    );

    let plan = propose_approval(&setup, &member.pubkey()).unwrap();
    let proposed =
        format!("propose tx 2 of {} as {}\n  chewing.glass/intents.registry.approve@", setup.multisig, setup.voter);
    let checks = format!("own approval\"\n  {CHECKED}\n\n");
    assert!(plan.message.contains(&format!("\n  {approval}")) && plan.message.contains(&checks), "{}", plan.message);
    assert!(plan.message.contains(&proposed), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let approve = vote_on_approval(&setup, Vote::Approve, &member.pubkey()).unwrap();
    assert!(approve.message.contains(&approval), "{}", approve.message);
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));
    assert!(!approves_next_version(&setup));

    let execute = vote_on_approval(&setup, Vote::Execute, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    assert!(approves_next_version(&setup));
}

/// The vault is the registry admin. A member proposes `registry.setAdmin` back to the registry's
/// key, and the execution moves the admin, as `set-registry-admin --multisig` does.
#[test]
fn a_member_moves_the_registry_admin_that_the_vault_holds() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    let operation = ("registry.setAdmin", "intents.registry.setAdmin");
    let mut catalog = catalog(&setup.organization);
    let interface = catalog.compile_interface(&read("interfaces/registry/setAdmin").unwrap()).unwrap().bytes.clone();
    let implementation = catalog
        .compile_implementation(&read("implementations/intents/registry/setAdmin").unwrap())
        .unwrap()
        .bytes
        .clone();
    let named = |name, document| crate::fixture::Named { name, document };
    let (interface, implementation) = (named(operation.0, &interface), named(operation.1, &implementation));
    setup.organization.publish_approved(&mut setup.svm, &interface, &implementation).unwrap();

    let admin = crate::svm::registry_admin();
    let to_vault = crate::client::set_registry_admin(&admin.pubkey(), &setup.vault);
    crate::svm::send(&mut setup.svm, &[to_vault], &[&admin]).unwrap();

    let inputs = format!(r#"{{ "admin": "{}", "newAdmin": "{}" }}"#, setup.vault, admin.pubkey());
    let transaction = stated_text(operation.0, operation.1, &inputs);
    let plan = propose(&setup, catalog, &transaction, &member.pubkey(), &ProposalOptions::default()).unwrap();
    assert!(
        plan.message.contains(&format!("move the registry admin from {} to {}", setup.vault_label(), admin.pubkey())),
        "{}",
        plan.message
    );
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let output_intent = administration_documents(&setup.organization, operation, &inputs, &setup.vault).unwrap();
    for vote in [Vote::Approve, Vote::Execute] {
        let documents = vote_documents(&setup, vote, NEXT_INDEX, &member.pubkey()).unwrap();
        let plan = prepare_for_voter(&setup, &documents, &[output_intent.as_output_intent(spec_address(&setup.vault))])
            .unwrap();
        send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    }

    let config = setup.svm.get_account(&crate::client::config_address()).unwrap().data;
    let config = intents_registry_client::ConfigView::parse(&config).unwrap();
    assert_eq!(*config.admin(), spec_address(&admin.pubkey()));
}
