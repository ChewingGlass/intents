//! `token.close` with `splToken.close`: a burn of the whole balance and a close, under the default
//! onchain checks. A closed token account holds nothing, so a guard reads it as a zero balance.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_program_testing::{prepare, Documents};

use crate::fixture::{DocumentTarget, Organization};
use crate::intents::{catalog, read, report};
use crate::svm::{funded, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account};
use sdp_intents_spec::wire::DocumentKind;

const INTERFACE: &str = "token.close";
const IMPLEMENTATION: &str = "splToken.close";

struct Setup {
    svm: LiteSVM,
    organization: Organization,
    fee_payer: Keypair,
    owner: Keypair,
    mint: Address,
    source: Address,
}

/// Publishes and approves `token.close` and `implementation`, and gives the owner a token account
/// that holds 500 units of a new mint.
fn setup(interface: &str, implementation: &str) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "chewing.glass")?;
    let mut catalog = catalog(&organization);
    let interface = catalog.compile_interface(interface).map_err(report)?.bytes.clone();
    let compiled = catalog.compile_implementation(implementation).map_err(report)?;
    let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());

    let interface_index = organization.index(DocumentKind::Interface, INTERFACE);
    organization.publish_head(&mut svm, INTERFACE, &interface)?;
    let implementation_index = organization.index(DocumentKind::Implementation, &name);
    organization.publish(&mut svm, &name, &document, Some(interface_index))?;
    let version = DocumentTarget::of(&document)?.version;
    organization.approve(&mut svm, &organization.approval(&interface_index, &implementation_index), &version)?;

    let fee_payer = funded(&mut svm, SOL)?;
    let owner = funded(&mut svm, SOL)?;
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&owner.pubkey(), &mint);
    set_mint(&mut svm, &mint, 6)?;
    set_token_account(&mut svm, &source, &mint, &owner.pubkey(), 500)?;

    Ok(Setup { svm, organization, fee_payer, owner, mint, source })
}

fn documents(setup: &Setup, texts: [&str; 2], extra_inputs: &str) -> Result<Documents, Failure> {
    let [interface, implementation] = texts;
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(interface).map_err(report)?;
    catalog.compile_implementation(implementation).map_err(report)?;
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/{INTERFACE}@^1",
             "implementation": "chewing.glass/{IMPLEMENTATION}@^1",
             "inputs": {{ "owner": "{}", "mint": "{}"{extra_inputs} }} }}"#,
        setup.owner.pubkey(),
        setup.mint
    );

    Ok(Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, &setup.fee_payer.pubkey()))
}

fn lamports(svm: &LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).map_or(0, |account| account.lamports)
}

/// The burn takes the whole balance, which the plan reads, and the close returns the account's
/// rent to the owner. `end_intent` checks that the account holds no lamports after the span, and
/// the owner's lamport guard counts the rent back.
#[test]
fn a_close_burns_the_whole_balance_and_returns_the_rent() {
    let interface = read(&format!("interfaces/{INTERFACE}")).unwrap();
    let implementation = read(&format!("implementations/{IMPLEMENTATION}")).unwrap();
    let mut setup = setup(&interface, &implementation).unwrap();
    let rent = lamports(&setup.svm, &setup.source);
    let before = lamports(&setup.svm, &setup.owner.pubkey());

    let plan = prepare(&setup.svm, &documents(&setup, [&interface, &implementation], "").unwrap()).unwrap();
    assert!(plan.message.contains("burn whole balance of SPL Token mint"), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.source), 0);
    assert_eq!(lamports(&setup.svm, &setup.owner.pubkey()), before + rent);
}

/// A closed account holds nothing, so an inflow to the owner of the closed mint can never hold.
/// The guards refuse the plan before anyone signs.
#[test]
fn an_inflow_to_a_closed_account_is_refused() {
    let interface = read(&format!("interfaces/{INTERFACE}")).unwrap().replace(
        r#""labelKind": "mint"
    }"#,
        r#""labelKind": "mint"
    },
    { "name": "least", "type": "u64" }"#,
    );
    let interface = interface.replace(r#""Close {inputs.mint}""#, r#""Close {inputs.mint} keeping {inputs.least}""#);
    let implementation = read(&format!("implementations/{IMPLEMENTATION}")).unwrap().replace(
        r#""postConditions": ["#,
        r#""postConditions": [
    { "inflow": { "to": "{inputs.owner}", "mint": "{inputs.mint}", "min": "{inputs.least}" } },"#,
    );
    let implementation = implementation
        .replace("return rent to {inputs.owner}", "return rent to {inputs.owner} and keep at least {inputs.least}");
    let setup = setup(&interface, &implementation).unwrap();

    let documents = documents(&setup, [&interface, &implementation], r#", "least": "1""#).unwrap();
    let refused = prepare(&setup.svm, &documents).unwrap_err();
    assert!(refused.to_string().contains("closes"), "{refused}");
}
