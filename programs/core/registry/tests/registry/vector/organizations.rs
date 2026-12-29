//! Two organizations in an own scope. The scope allows an implementation by the organization that
//! publishes it, and the organization of its interface approves it. The new scope defaults allow
//! `solana.org`, so an implementation of `chewing.glass` runs only after one widen adds it.

use intents_compiler::Catalog;
use intents_spec::wire::DocumentKind;
use registry::RegistryError;

use crate::fixture::{DocumentTarget, Organization};
use crate::intents::{intent_text, publish_pair, report};

use super::*;

const WIDEN: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/scope/widen.json");
const WIDEN_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/scope/widen.json");
const CORE_TRANSFER: &str = "solana.org/system.token.transfer";
const OTHER_TRANSFER: &str = "chewing.glass/system.token.transfer";

/// A wallet whose own scope starts with some rules, and a copy of the SOL transfer that
/// `chewing.glass` publishes as an implementation of `solana.org/token.transfer`.
struct TwoOrganizations {
    setup: Setup,
    other: Organization,
}

impl TwoOrganizations {
    /// With `approved`, `solana.org` approves the copy for its interface.
    fn new(rules: &[&str], approved: bool) -> Result<Self, Failure> {
        let mut setup = Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, rules)?;
        let vault = setup.wallet.system_address();
        setup.svm.airdrop(&vault, 5 * SOL).map_err(|error| failure(format!("{error:?}")))?;
        let other = Organization::create(&mut setup.svm, "chewing.glass")?;
        let mut two = Self { setup, other };
        two.publish_copy(approved)?;

        Ok(two)
    }

    /// The transfer interface, the core transfer and the copy, under both publishers.
    fn catalog(&self) -> Result<Catalog, Failure> {
        let core = &self.setup.published.organization;
        let mut catalog = Catalog::default()
            .with_publisher(&core.name, spec_address(&core.address))
            .with_publisher(&self.other.name, spec_address(&self.other.address));
        catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
        catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?;
        catalog.compile_implementation(&copy()).map_err(report)?;

        Ok(catalog)
    }

    fn publish_copy(&mut self, approved: bool) -> Result<(), Failure> {
        let catalog = self.catalog()?;
        let copied = catalog
            .implementations()
            .find(|implementation| implementation.id.to_string() == OTHER_TRANSFER)
            .ok_or_else(|| failure("the copy did not compile".into()))?;
        let interface_index = self.setup.published.accounts.interface_index;
        self.other.publish(&mut self.setup.svm, &copied.id.name, &copied.bytes, Some(interface_index))?;

        if approved {
            let core = &self.setup.published.organization;
            let implementation_index = self.other.index(DocumentKind::Implementation, &copied.id.name);
            let version = DocumentTarget::of(&copied.bytes)?.version;
            core.approve(&mut self.setup.svm, &core.approval(&interface_index, &implementation_index), &version)?;
        }

        Ok(())
    }

    /// Sends 1 SOL from the wallet through `implementation`, an id.
    fn send_through(&mut self, implementation: &str) -> Result<(), Failure> {
        let system = self.setup.wallet.system_address();
        let request = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/token.transfer@^1",
                "implementation":"{implementation}@^1",
                "inputs":{{"from":"{system}","to":"{}","mint":"{}","amount":"{SOL}"}}}}"#,
            self.setup.recipient,
            Address::default(),
        );
        let catalog = self.catalog()?;
        let documents =
            Documents::from_compiled(catalog.compile_intent(&request).map_err(report)?, &self.setup.payer.pubkey());

        self.run(&documents)
    }

    /// Adds `rule` to the own scope with one `scope.widen` that the owner signs.
    fn widen(&mut self, rule: &str) -> Result<(), Failure> {
        let core = &self.setup.published.organization;
        let organization =
            Organization { name: core.name.clone(), address: core.address, authority: core.authority.insecure_clone() };
        let widen = publish_pair(&mut self.setup.svm, organization, WIDEN, WIDEN_RECIPE, true)?;
        let system = self.setup.wallet.system_address();
        let scope = super::own_scope::address(&system);
        let inputs = format!(r#"{{"authority":"{system}","scope":"{scope}","entries":["{rule}"]}}"#);
        let documents =
            widen.compile(&intent_text("scope.widen", "intents.scope.widen", &inputs), &self.setup.payer.pubkey())?;

        self.run(&documents)
    }

    fn run(&mut self, documents: &Documents) -> Result<(), Failure> {
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot.saturating_add(1));
        let plan = self.setup.planned(&[documents], None)?;
        let instructions = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &instructions, &[&self.setup.payer]).map(drop)
    }
}

/// `system.token.transfer` under the name of `chewing.glass`. It still implements the interface of
/// `solana.org`.
fn copy() -> String {
    let named = |id: &str| format!(r#""id": "{id}""#);

    definitions::SYSTEM_TRANSFER.replace(&named(CORE_TRANSFER), &named(OTHER_TRANSFER))
}

#[test]
fn a_scope_of_the_new_defaults_sends_sol_and_refuses_an_implementation_of_chewing_glass() {
    let rules = Cluster::Localnet.scope_default_rules();
    assert_eq!(rules, ["org:solana.org"]);
    let mut two = TwoOrganizations::new(rules, true).unwrap();

    two.send_through(CORE_TRANSFER).unwrap();

    let refused = two.send_through(OTHER_TRANSFER).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
}

#[test]
fn one_widen_that_adds_chewing_glass_lets_its_implementation_run() {
    let mut two = TwoOrganizations::new(Cluster::Localnet.scope_default_rules(), true).unwrap();

    two.widen("org:chewing.glass").unwrap();

    two.send_through(OTHER_TRANSFER).unwrap();
    two.send_through(CORE_TRANSFER).unwrap();
}

/// `org:chewing.glass` allows the copy although its interface is of `solana.org`, and allows no
/// implementation of `solana.org`. The copy runs only once `solana.org` approves it.
#[test]
fn an_implementation_runs_by_its_own_organization_and_the_approval_of_its_interface() {
    let mut approved = TwoOrganizations::new(&["org:chewing.glass"], true).unwrap();
    approved.send_through(OTHER_TRANSFER).unwrap();
    let refused = approved.send_through(CORE_TRANSFER).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");

    let mut unapproved = TwoOrganizations::new(&["org:chewing.glass"], false).unwrap();
    let refused = unapproved.send_through(OTHER_TRANSFER).unwrap_err();
    assert!(refused.is(RegistryError::NotApproved), "{refused}");
}
