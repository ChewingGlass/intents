//! An intent that leaves out `bunker/owner.propose`'s `ownerKind` plans with the interface's
//! default, and its signed text prints the value.

use sdp_intents_compiler::Catalog;
use sdp_intents_spec::Address;

use crate::test_support::{account, chain_of, request, Compiled, SCRATCH};
use crate::{Account, Plan, Planner, SimulationResult, Step};

const ORGANIZATION: &str = "bunker";
const BUNKER_PROGRAM: &str = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";
const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const OWNER: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";
const FEE_PAYER: &str = "5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG";
const BUNKER: Address = Address([0xb0; 32]);
const OWNER_ED25519: u8 = 0;

/// The documents of a `bunker/owner.propose` intent with `inputs`.
fn propose(inputs: &str) -> Compiled {
    let organization = sdp_intents_registry_client::organization_address(ORGANIZATION).unwrap();
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization);
    let interface =
        catalog.compile_interface(include_str!("../../../definitions/bunker/interfaces/owner/propose.json"));
    let interface = interface.unwrap().bytes.clone();
    let implementation = catalog
        .compile_implementation(include_str!("../../../definitions/bunker/implementations/bunker/owner/propose.json"));
    let implementation = implementation.unwrap().bytes.clone();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "bunker/owner.propose@^1",
            "implementation": "bunker/bunker.owner.propose@^1", "inputs": {{ {inputs}, "expiresAt": "1797000000" }} }}"#
    );
    let intent = catalog.compile_intent(&intent).unwrap().bytes;

    Compiled::new(interface, implementation, intent, account(FEE_PAYER))
}

/// The vault's wallet lookup names the bunker at offset 9 and the vault's index at offset 41. The
/// bunker names its owner at offset 8 and the owner's kind at offset 41.
fn answer(address: &Address) -> Option<Account> {
    let program = account(BUNKER_PROGRAM);
    let lookup = [&[0; 9][..], &BUNKER.0, &[0]].concat();
    let bunker = [&[0; 8][..], &[0x0a; 32], &[0], &[OWNER_ED25519], &[0; 64]].concat();

    match *address {
        known if known == BUNKER => Some(Account { owner: program, lamports: 1_000_000, data: bunker }),
        known if known == lookup_address() => Some(Account { owner: program, lamports: 1_000_000, data: lookup }),
        known if known == account(FEE_PAYER) || known == account(VAULT) => {
            Some(Account { owner: Address::default(), lamports: 1_000_000_000, data: Vec::new() })
        }
        _ => None,
    }
}

fn lookup_address() -> Address {
    let seeds: [&[u8]; 2] = [b"wallet", &account(VAULT).0];

    sdp_intents_engine::find_program_address(&seeds, &account(BUNKER_PROGRAM)).unwrap()
}

/// Runs the planner to its plan. The simulation leaves every observed account as it was.
fn plan(documents: &Compiled) -> Plan {
    let request = request(&[documents], 0);
    let mut planner = Planner::new(&request, SCRATCH).unwrap();
    let mut accounts = chain_of(ORGANIZATION);

    loop {
        match planner.next(&accounts).unwrap() {
            Step::Fetch(addresses) => {
                let fetched = addresses.iter().map(answer).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
            Step::Simulate(simulation) => {
                let observed = simulation.observe.iter().map(answer).collect();
                let result = SimulationResult {
                    accounts: observed,
                    units_consumed: Some(30_000),
                    ..SimulationResult::default()
                };

                planner.simulated(result).unwrap();
            }
            Step::Done(plan) => return *plan,
            Step::Call(_) | Step::Shield(_) => panic!("a static recipe calls no endpoint"),
        }
    }
}

#[test]
fn an_omitted_input_plans_with_its_default_and_the_text_prints_it() {
    let plan = plan(&propose(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#)));

    assert!(plan.message.contains("of owner kind 0 "), "{}", plan.message);
}

#[test]
fn a_stated_input_plans_with_the_stated_value() {
    let plan = plan(&propose(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}", "ownerKind": "1""#)));

    assert!(plan.message.contains("of owner kind 1 "), "{}", plan.message);
}
