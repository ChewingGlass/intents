//! The registry's config, its organizations, and an organization's labels lists as intents
//! (`DESIGN.md`, 4.10): `registry.setOrganizationsGated`, `registry.setAdmin`,
//! `registry.createOrganization`, `registry.addLabels`, and `registry.removeLabels`. A multisig can
//! then hold every registry authority.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Plan;
use intents_program_testing::prepare;
use intents_registry_client::{ConfigView, OrganizationView};
use intents_spec::registry::labels::Labels;

use crate::administration::administration_documents;
use crate::client;
use crate::fixture::{Named, Organization};
use crate::intents::{catalog, read, report, spec_address};
use crate::svm::{failure, funded, registry_admin, send_plan, svm, Failure, SOL};

const GATE: (&str, &str) = ("registry.setOrganizationsGated", "intents.registry.setOrganizationsGated");
const SET_ADMIN: (&str, &str) = ("registry.setAdmin", "intents.registry.setAdmin");
const CREATE: (&str, &str) = ("registry.createOrganization", "intents.registry.createOrganization");
const ADD_LABELS: (&str, &str) = ("registry.addLabels", "intents.registry.addLabels");
const REMOVE_LABELS: (&str, &str) = ("registry.removeLabels", "intents.registry.removeLabels");
const OPERATIONS: [(&str, &str); 5] = [GATE, SET_ADMIN, CREATE, ADD_LABELS, REMOVE_LABELS];

struct Setup {
    svm: LiteSVM,
    organization: Organization,
    payer: Keypair,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "solana.org")?;

    for (interface_name, implementation_name) in OPERATIONS {
        let mut catalog = catalog(&organization);
        let interface = catalog.compile_interface(&read(&format!("interfaces/{interface_name}"))?).map_err(report)?;
        let interface = interface.bytes.clone();
        let implementation = catalog
            .compile_implementation(&read(&format!("implementations/{implementation_name}"))?)
            .map_err(report)?
            .bytes
            .clone();
        let interface = Named { name: interface_name, document: &interface };
        let implementation = Named { name: implementation_name, document: &implementation };
        organization.publish_approved(&mut svm, &interface, &implementation)?;
    }

    let payer = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, organization, payer })
}

impl Setup {
    fn plan(&self, operation: (&str, &str), inputs: &str) -> Result<Plan, Failure> {
        let documents = administration_documents(&self.organization, operation, inputs, &self.payer.pubkey())?;

        prepare(&self.svm, &documents).map_err(|error| failure(error.to_string()))
    }

    fn send(&mut self, plan: &Plan, signer: &Keypair) -> Result<(), Failure> {
        let payer = self.payer.insecure_clone();

        send_plan(&mut self.svm, plan, &[&payer, signer]).map(drop)
    }

    fn data(&self, address: &Address) -> Vec<u8> {
        self.svm.get_account(address).map(|account| account.data).unwrap_or_default()
    }

    fn config(&self) -> (Address, bool) {
        let data = self.data(&client::config_address());
        let config =
            ConfigView::parse(&data).map(|view| (Address::new_from_array(view.admin().0), view.organizations_gated()));

        config.unwrap_or_default()
    }
}

#[test]
fn the_admin_creates_an_organization_and_another_key_is_refused() {
    let mut setup = setup().unwrap();
    let admin = registry_admin();
    let authority = Address::new_unique();
    let inputs =
        |creator: &Address| format!(r#"{{ "creator": "{creator}", "name": "team.test", "authority": "{authority}" }}"#);

    let refused = setup.plan(CREATE, &inputs(&setup.payer.pubkey())).unwrap_err();
    assert!(refused.is(registry::RegistryError::OrganizationsGated), "{refused}");

    let plan = setup.plan(CREATE, &inputs(&admin.pubkey())).unwrap();
    assert!(
        plan.message.contains(&format!("create the organization team.test with the authority {authority}")),
        "{}",
        plan.message
    );
    setup.send(&plan, &admin).unwrap();

    let data = setup.data(&client::organization_address("team.test"));
    let created = OrganizationView::parse(&data).unwrap();
    assert_eq!(*created.authority(), spec_address(&authority));

    assert!(setup.plan(CREATE, &inputs(&admin.pubkey())).is_err(), "an organization is created once");
}

/// Anyone can send lamports to the address of an organization that does not exist yet. The build
/// reads no account, and `create_organization` takes an address that holds lamports, so the
/// transfer does not block the name. Before, the builder refused any address with lamports.
#[test]
fn a_transfer_to_the_organization_address_does_not_block_its_creation() {
    let mut setup = setup().unwrap();
    let admin = registry_admin();
    let address = client::organization_address("team.test");
    setup.svm.airdrop(&address, 10_000_000).unwrap();
    let inputs =
        format!(r#"{{ "creator": "{}", "name": "team.test", "authority": "{}" }}"#, admin.pubkey(), admin.pubkey());

    let plan = setup.plan(CREATE, &inputs).unwrap();
    setup.send(&plan, &admin).unwrap();
    assert!(OrganizationView::parse(&setup.data(&address)).is_ok());
}

#[test]
fn the_admin_opens_the_gate_and_hands_over_the_config() {
    let mut setup = setup().unwrap();
    let admin = registry_admin();
    let next = funded(&mut setup.svm, SOL).unwrap();

    let gate = setup.plan(GATE, &format!(r#"{{ "admin": "{}", "gated": false }}"#, admin.pubkey())).unwrap();
    setup.send(&gate, &admin).unwrap();
    assert_eq!(setup.config(), (admin.pubkey(), false));

    let handover =
        setup.plan(SET_ADMIN, &format!(r#"{{ "admin": "{}", "newAdmin": "{}" }}"#, admin.pubkey(), next.pubkey()));
    setup.send(&handover.unwrap(), &admin).unwrap();
    assert_eq!(setup.config(), (next.pubkey(), false));

    let old = setup.plan(GATE, &format!(r#"{{ "admin": "{}", "gated": true }}"#, admin.pubkey())).unwrap_err();
    assert!(old.to_string().contains("Custom(6002)"), "{old}");
}

#[test]
fn the_organization_authority_labels_and_unlabels_a_list() {
    let mut setup = setup().unwrap();
    let authority = setup.organization.authority.insecure_clone();
    let (usdc, other) = (Address::new_unique(), Address::new_unique());
    let list =
        intents_registry_client::labels_address(&setup.organization.address.to_bytes().into(), "assets").unwrap();
    let list = Address::new_from_array(list.0);
    let held = |setup: &Setup| {
        let data = setup.data(&list);
        Labels::parse(&data)
            .map(|labels| {
                labels.entries.iter().map(|entry| Address::new_from_array(entry.address.0)).collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };

    let add = format!(
        r#"{{ "authority": "{}", "organization": "solana.org", "list": "assets", "addresses": ["{usdc}", "{other}"],
             "labels": ["USDC", "OTHER"], "kinds": ["mint", "mint"] }}"#,
        authority.pubkey()
    );
    let plan = setup.plan(ADD_LABELS, &add).unwrap();
    setup.send(&plan, &authority).unwrap();
    assert_eq!(held(&setup), [usdc, other]);

    let remove = format!(
        r#"{{ "authority": "{}", "organization": "solana.org", "list": "assets", "addresses": ["{other}"] }}"#,
        authority.pubkey()
    );
    let plan = setup.plan(REMOVE_LABELS, &remove).unwrap();
    setup.send(&plan, &authority).unwrap();
    assert_eq!(held(&setup), [usdc]);

    // The registry refuses a label that the list holds for another address, in any case.
    let taken = add.replace(&format!(r#"["{usdc}", "{other}"]"#), &format!(r#"["{other}"]"#));
    let taken = taken.replace(r#"["USDC", "OTHER"]"#, r#"["usdc"]"#).replace(r#"["mint", "mint"]"#, r#"["mint"]"#);
    let refused = setup.plan(ADD_LABELS, &taken).unwrap_err();
    assert!(refused.is(registry::RegistryError::LabelTaken), "{refused}");

    // A text prints `my vault` only for the signer, so the plan refuses it as the text of a label.
    let own = taken.replace(r#"["usdc"]"#, r#"["My Vault"]"#);
    let refused = setup.plan(ADD_LABELS, &own).unwrap_err();
    assert!(refused.to_string().contains(r#"reads as "my vault""#), "{refused}");

    let stranger = funded(&mut setup.svm, SOL).unwrap();
    let refused =
        setup.plan(REMOVE_LABELS, &remove.replace(&authority.pubkey().to_string(), &stranger.pubkey().to_string()));
    assert!(refused.unwrap_err().is(registry::RegistryError::WrongAuthority));
}
