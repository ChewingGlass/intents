//! Bunker admin texts in history. An admin recipe can derive an account from state that a later
//! admin text changes, such as `bunker/owner.set`, whose previous owner's key account derives from
//! the bunker's owner. History takes the recipe's accounts from the landed call, so the text still
//! renders, and verifies with the owner of its time.

use std::collections::HashMap;

use solana_keypair::Keypair;
use solana_signer::Signer as _;

use sdp_intents_client::bunker::{key_account_address, wallet_lookup_address, OwnerKind, BUNKER_PROGRAM};
use sdp_intents_client::json::base58;
use sdp_intents_compiler::Catalog;
use sdp_intents_engine::{Payers, Recipe, Resolution};
use sdp_intents_planner::{render_landed_call, Account, AccountMap, LandedCall, LandedCallStep};
use sdp_intents_registry_client::{
    account_discriminator, instruction_discriminator, name_hash, organization_address, version_address,
    ORGANIZATION_DISCRIMINATOR, REGISTRY_PROGRAM,
};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, Intent, VERSION_HEADER_LEN};

use super::bunker::tests::{ed25519, ed25519_execute, BUNKER};
use super::bunker::BunkerExecute;
use super::owners::BunkerOwner;
use super::render::{SignedText, Signer};

const ORGANIZATION: &str = "bunker";
const VAULT: Address = Address([2; 32]);
const SYSTEM_PROGRAM: Address = Address([0; 32]);
const FEE: u64 = 5_000;

/// A landed `begin_inner_intent`: its data, and its accounts from the fee payer on.
struct LandedCheck {
    data: Vec<u8>,
    accounts: Vec<Address>,
}

/// The compiled documents of one admin intent.
struct AdminIntent {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent: Vec<u8>,
}

impl AdminIntent {
    fn compile(interface: &str, implementation: &str, intent: &str) -> Self {
        let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization_address(ORGANIZATION).unwrap());
        let interface = catalog.compile_interface(interface).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(implementation).unwrap().bytes.clone();
        let intent = catalog.compile_intent(intent).unwrap().bytes;

        Self { interface, implementation, intent }
    }

    fn version_accounts(&self) -> [(Address, Account); 2] {
        let parsed = Intent::parse(&self.intent).unwrap();
        let version = |kind, id: &sdp_intents_spec::wire::DocumentIdV1, document: &[u8]| {
            let address = version_address(kind, &id.publisher, &id.name_hash, &id.version).unwrap();
            let data = [&[0; VERSION_HEADER_LEN][..], document].concat();

            (address, Account { owner: REGISTRY_PROGRAM, lamports: 1, data })
        };

        [
            version(DocumentKind::Interface, parsed.interface(), &self.interface),
            version(DocumentKind::Implementation, parsed.implementation(), &self.implementation),
        ]
    }

    /// The `begin_inner_intent` that a bunker's execute makes when the chain holds `then`. The
    /// vault pays the fee and the rent, and the check expires at 400.
    fn check(&self, then: &HashMap<Address, Account>) -> LandedCheck {
        let mut chain = AccountMap::default();
        let held: Vec<Address> = then.keys().copied().collect();
        chain.insert_fetched(&held, held.iter().map(|address| then.get(address).cloned()).collect());
        let payers = Payers { fee: &VAULT, rent: &VAULT };
        let mut recipe = Recipe::parse(&self.interface, &self.implementation, &self.intent, payers).unwrap();
        assert!(matches!(recipe.resolve(&chain).unwrap(), Resolution::Complete), "the chain holds every account");
        let table_len = recipe.implementation().accounts().unwrap().len();
        let table: Vec<Address> = (0u8..).take(table_len).map(|account| *recipe.address(account).unwrap()).collect();
        let bumps = recipe.bumps().unwrap();
        let bumps = bumps.as_slice();

        let borsh = |bytes: &[u8]| [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat();
        let [(interface_version, _), (implementation_version, _)] = self.version_accounts();
        let layout = [&0u64.to_le_bytes()[..], &[0, 0, 0], &400u64.to_le_bytes()].concat();
        let data = [
            &instruction_discriminator("begin_inner_intent")[..],
            &borsh(&self.intent),
            &borsh(&SYSTEM_PROGRAM.0),
            &borsh(bumps),
            &borsh(&[]),
            &layout,
            &[0],
            &borsh(&[]),
            &borsh(&[]),
            &[0],
        ]
        .concat();
        let fixed = [VAULT, VAULT, Address([3; 32]), Address([4; 32]), interface_version, implementation_version];
        let accounts = fixed.into_iter().chain([Address([5; 32]), SYSTEM_PROGRAM]).chain(table);

        LandedCheck { data, accounts: accounts.collect() }
    }
}

/// Renders `call` one round at a time from `held`. An address that `held` does not hold is absent.
fn rendered(call: &LandedCall<'_>, held: &HashMap<Address, Account>) -> String {
    let mut accounts = AccountMap::default();

    for _ in 0..8 {
        match render_landed_call(call, &accounts, &[]).unwrap() {
            LandedCallStep::Done(rendered) => return rendered.text,
            LandedCallStep::Fetch(addresses) => {
                let fetched = addresses.iter().map(|address| held.get(address).cloned()).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
        }
    }

    panic!("the text needs more than 8 rounds")
}

/// The key account of `owner`, and its bump.
fn key_account(owner: &BunkerOwner) -> (Address, u8) {
    let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);
    let seeds: [&[u8]; 3] = [b"owner-key", &[owner.kind.get()], &owner.owner.0];
    let (address, bump) = solana_address::Address::find_program_address(&seeds, &program);

    (Address(address.to_bytes()), bump)
}

/// The accounts that an admin text reads: the documents, the organization, the vault's lookup, and
/// the bunker, whose owner is `owner`.
fn chain_at(admin: &AdminIntent, owner: &BunkerOwner) -> HashMap<Address, Account> {
    let name = ORGANIZATION.as_bytes();
    let organization = [
        &ORGANIZATION_DISCRIMINATOR[..],
        &[0; 32],
        &name_hash(ORGANIZATION),
        &[u8::try_from(name.len()).unwrap()],
        name,
        &[0; 58],
    ]
    .concat();
    let lookup = [&account_discriminator("WalletLookupV1")[..], &[1], &BUNKER.0, &[0, 255], &[0; 5]].concat();
    let bunker = sdp_intents_client::bunker::BunkerHeaderV1::new(&owner.owner, owner.kind, &Address([6; 32]))
        .account_data(&[])
        .unwrap();
    let program_account = |owner, data| Account { owner, lamports: 1, data };

    admin
        .version_accounts()
        .into_iter()
        .chain([
            (organization_address(ORGANIZATION).unwrap(), program_account(REGISTRY_PROGRAM, organization)),
            (wallet_lookup_address(&VAULT).unwrap(), program_account(BUNKER_PROGRAM, lookup)),
            (BUNKER, program_account(BUNKER_PROGRAM, bunker)),
        ])
        .collect()
}

fn owner_set(owner: &BunkerOwner) -> AdminIntent {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.8", "kind": "intent", "interface": "bunker/owner.set@^1",
            "implementation": "bunker/bunker.owner.set.ed25519@^1",
            "inputs": {{ "vault": "{}", "owner": "{}", "maxRent": "2000000" }},
            "options": {{ "assertions": false, "verifyIntent": false }} }}"#,
        base58(&VAULT),
        base58(&owner.owner),
    );

    AdminIntent::compile(
        include_str!("../../../../../definitions/bunker/interfaces/owner/set.json"),
        include_str!("../../../../../definitions/bunker/implementations/bunker/owner/set/ed25519.json"),
        &intent,
    )
}

/// A rotates the bunker to B, and a later rotation gives it another owner. A's text still renders
/// from the accounts that it named, and verifies with A's key and not with B's.
#[test]
fn an_owner_set_before_a_later_rotation_renders_and_verifies() {
    let (a, b) = (Keypair::new(), Keypair::new());
    let (owner_a, owner_b) = (ed25519(&a), ed25519(&b));

    // Today's owner derives a previous key account whose bump differs, so a text that derives its
    // accounts from today's bunker fails its stated bumps.
    let today = (10u8..)
        .map(|byte| BunkerOwner { owner: Address([byte; 32]), kind: OwnerKind::Ed25519 })
        .find(|owner| key_account(owner).1 != key_account(&owner_a).1)
        .unwrap();

    let admin = owner_set(&owner_b);
    let check = admin.check(&chain_at(&admin, &owner_a));
    let call = LandedCall::from_check(&check.data, &check.accounts).unwrap();
    let previous_key = key_account_address(OwnerKind::Ed25519, &owner_a.owner).unwrap();
    assert!(check.accounts.contains(&previous_key), "the landed call names A's key account");

    let part = rendered(&call, &chain_at(&admin, &today));
    assert!(part.contains(&format!("to Ed25519 key {}", base58(&owner_b.owner))), "{part}");

    let accounts = AccountMap::default();
    let unsigned = BunkerExecute::parse(&ed25519_execute(FEE, &[0; 64])).unwrap();
    let suffix = unsigned.signed(&call, &owner_a, &accounts, "devnet").unwrap().suffix;
    let landed = ed25519_execute(FEE, a.sign_message(format!("{part}{suffix}").as_bytes()).as_ref());
    let verified = |owner: &BunkerOwner| {
        let signed = BunkerExecute::parse(&landed).unwrap().signed(&call, owner, &accounts, "devnet").unwrap();
        let authorization = signed.authorization();

        SignedText::by(&part, Some(&Signer { authorization: &authorization, key: &signed.owner_key })).verified
    };

    assert_eq!([verified(&owner_a), verified(&owner_b)], [Some(true), Some(false)]);
}

/// A widen that a later narrow undid still renders the entries that it added.
#[test]
fn a_scope_widen_before_a_later_narrow_renders() {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.8", "kind": "intent", "interface": "bunker/scope.widen@^1",
            "implementation": "bunker/bunker.scope.widen@^1",
            "inputs": {{ "vault": "{}", "add": ["impl:chewing.glass/labels.add@1.0.0"], "mode": "scoped",
                "maxRent": "71270400" }},
            "options": {{ "assertions": false, "verifyIntent": false }} }}"#,
        base58(&VAULT),
    );
    let admin = AdminIntent::compile(
        include_str!("../../../../../definitions/bunker/interfaces/scope/widen.json"),
        include_str!("../../../../../definitions/bunker/implementations/bunker/scope/widen.json"),
        &intent,
    );
    let check = admin.check(&chain_at(&admin, &ed25519(&Keypair::new())));
    let call = LandedCall::from_check(&check.data, &check.accounts).unwrap();

    let part = rendered(&call, &chain_at(&admin, &ed25519(&Keypair::new())));

    assert!(part.contains(r#"add "impl:chewing.glass/labels.add@1.0.0" to scope of bunker of"#), "{part}");
}
