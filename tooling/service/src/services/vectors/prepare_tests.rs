//! `POST /v1/vector-wallets/prepare` of a direct op over a chain that the test states.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::Path;
use std::sync::Arc;

use axum::http::StatusCode;
use bytemuck::Zeroable;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client::rpc_client::RpcClientConfig;
use solana_rpc_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_rpc_client_api::client_error::Result as RpcResult;
use solana_rpc_client_api::request::RpcRequest;

use intents_chain::{CachedRpc, SimulateIn, DEFAULT_MAX_AGE};
use intents_check_call::vector::VectorPrograms;
use intents_client::json::{base58, base64, from_base58};
use intents_compiler::Catalog;
use intents_planner::Account;
use intents_registry_client::{
    index_address, labels_address, organization_address, organization_data, own_scope_address, version_address,
    IMPLEMENTATION_DISCRIMINATOR, INDEX_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET,
};
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use intents_spec::registry::scope::{
    ScopeEntry, SCOPE_DISCRIMINATOR, SCOPE_GUARDS_VERSION, SCOPE_HEADER_LEN, SCOPE_VERSION,
};
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, REGISTRY_PROGRAM};
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};
use intents_vector_text::vector::IDENTITY_OFFSET;

use crate::kora::KoraRelay;
use crate::listing::Listed;
use crate::tests::{post_json, service_over};
use crate::Service;

use crate::program_errors::SCOPE_GUARD;

const ORGANIZATION: &str = "solana.org";
const SYSTEM_PROGRAM: Address = Address([0; 32]);
const KORA: Address = Address([12; 32]);
const RELAY_PRICE: u64 = 5_000;
const RECEIVER: Address = Address([42; 32]);

type Accounts = HashMap<Address, Account>;

/// Answers each account read from `0`, where an account that it does not hold is absent. A simulation
/// succeeds and changes no account.
struct StatedChain(Accounts);

impl StatedChain {
    fn answer(&self, key: &Value) -> Value {
        let address = key.as_str().and_then(from_base58).unwrap();

        self.0.get(&address).map_or(Value::Null, |account| {
            json!({
                "lamports": account.lamports,
                "data": [base64(&account.data), "base64"],
                "owner": base58(&account.owner),
                "executable": false,
                "rentEpoch": 0,
                "space": account.data.len(),
            })
        })
    }
}

impl RpcSender for StatedChain {
    fn send<'a, 'future>(&'a self, request: RpcRequest, params: Value) -> BoxFuture<'future, RpcResult<Value>>
    where
        'a: 'future,
        Self: 'future,
    {
        Box::pin(async move {
            let simulates = request == RpcRequest::SimulateTransaction;
            assert!(simulates || request == RpcRequest::GetMultipleAccounts, "no answer to {request:?}");
            let keys = if simulates { &params[1]["accounts"]["addresses"] } else { &params[0] };
            let accounts: Vec<Value> = keys.as_array().unwrap().iter().map(|key| self.answer(key)).collect();
            let value = match simulates {
                true => json!({ "err": null, "logs": [], "accounts": accounts, "unitsConsumed": 10_000, "fee": 5_000 }),
                false => Value::Array(accounts),
            };

            Ok(json!({ "context": { "slot": 1_000 }, "value": value }))
        })
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        RpcTransportStats::default()
    }

    fn url(&self) -> String {
        "stated".to_owned()
    }
}

fn account(owner: Address, data: Vec<u8>) -> Account {
    Account { owner, lamports: 1_000_000_000, data }
}

/// A Vector account of an Ed25519 owner.
struct Wallet {
    vector: Address,
    system: Address,
    account: Account,
}

fn bumped(seeds: &[&[u8]], program: &Address) -> (Address, u8) {
    (0..=255u8).rev().find_map(|bump| intents_engine::program_address(seeds, bump, program).map(|a| (a, bump))).unwrap()
}

fn wallet() -> Wallet {
    let programs = VectorPrograms::for_cluster(Cluster::Mainnet);
    let (seed, key) = ([21; 32], [13; 32]);
    let (vector, bump) = bumped(&[b"vector", &seed], &programs.core);
    let (system, system_bump) = bumped(&[&vector.0], &programs.core);
    let identity = [&key[..], &VectorIdentityTail { scope: VectorScope::Own, index: 0 }.bytes()].concat();
    let [low, high] = u16::try_from(identity.len()).unwrap().to_le_bytes();
    let bumps = [bump, system_bump, low, high];
    let mut header = [&[33; 32][..], &seed, &programs.ed25519.0, &[0; 8], &bumps].concat();
    header.resize(IDENTITY_OFFSET, 0);

    Wallet { vector, system, account: account(programs.core, [header, identity].concat()) }
}

/// The locked own scope of a wallet, which lists the scope guard when `guarded`. It binds the wallet
/// only when `enforced`.
fn own_scope(guarded: bool) -> Account {
    enforced_own_scope(guarded, false)
}

fn enforced_own_scope(guarded: bool, enforced: bool) -> Account {
    let mut data = vec![0; SCOPE_HEADER_LEN];
    data[..8].copy_from_slice(&SCOPE_DISCRIMINATOR);
    data[8] = SCOPE_VERSION;
    data[9] = 2;
    data[78..82].copy_from_slice(&300u32.to_le_bytes());
    data[116] = SCOPE_GUARDS_VERSION;
    data[82] = u8::from(enforced);

    if guarded {
        data[117] = 1;
        data[124..156].copy_from_slice(&SCOPE_GUARD.0);
        data[156..188].copy_from_slice(&[7; 32]);
        data[188..220].copy_from_slice(&[8; 32]);
        data[220] = 254;
    }

    account(REGISTRY_PROGRAM, data)
}

/// The label book of a system wallet, which labels the receiver.
fn label_book(system: Address) -> (Address, Account) {
    let kind = KindV1::new("wallet").unwrap();
    let entry = LabelV1::new(&system, RECEIVER, intents_spec::wire::Index::new(0), "savings").unwrap();
    let header = LabelsHeaderV1 { authority: system, owner: system, kind_count: 1, ..LabelsHeaderV1::default() };
    let tail = [bytemuck::bytes_of(&kind), bytemuck::bytes_of(&entry)].concat();
    let length = u32::try_from(tail.len()).unwrap().to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &length, &tail].concat();

    (labels_address(&system, "").unwrap(), account(REGISTRY_PROGRAM, data))
}

fn sysvars() -> [(Address, Account); 2] {
    let clock = [&1_000u64.to_le_bytes()[..], &[0; 24], &1_794_686_400i64.to_le_bytes()].concat();
    let rent = [&3_480u64.to_le_bytes()[..], &2f64.to_le_bytes(), &[50]].concat();
    let sysvar = |address: &str, data| {
        let owner = from_base58("Sysvar1111111111111111111111111111111111111").unwrap();

        (from_base58(address).unwrap(), account(owner, data))
    };

    [
        sysvar("SysvarC1ock11111111111111111111111111111111", clock),
        sysvar("SysvarRent111111111111111111111111111111111", rent),
    ]
}

fn organization() -> (Address, Account) {
    (organization_address(ORGANIZATION).unwrap(), account(REGISTRY_PROGRAM, organization_data(ORGANIZATION).unwrap()))
}

/// A document that the registry holds as the one approved version of its index.
struct Published<'a> {
    kind: DocumentKind,
    discriminator: [u8; 8],
    id: DocumentIdV1,
    bytes: &'a [u8],
    /// The interface that an implementation implements.
    interface: Address,
    /// The implementations that an interface approves.
    approved: Vec<Address>,
}

impl Published<'_> {
    fn index(&self) -> Address {
        index_address(self.kind, &self.id.publisher, &self.id.name_hash).unwrap()
    }

    fn accounts(&self) -> [(Address, Account); 2] {
        let version = self.id.version;
        let semver = [version.major.0, version.minor.0, version.patch.0].concat();
        let entry = [&semver[..], &7u64.to_le_bytes(), &[1, 0, 1], &7u64.to_le_bytes()].concat();
        let approved: Vec<u8> = self.approved.iter().flat_map(|address| address.0).collect();
        let lists = [entry, approved].concat();
        let index = [
            &INDEX_DISCRIMINATOR[..],
            &[u8::from(self.kind)],
            &self.id.publisher.0,
            &self.id.name_hash,
            &[0; 64],
            &self.interface.0,
            &[0, 1],
            &semver,
            &1u32.to_le_bytes(),
            &[0; 1 + 32 + 8 + 1],
            &u32::try_from(lists.len()).unwrap().to_le_bytes(),
            &lists,
        ]
        .concat();
        let mut document = self.discriminator.to_vec();
        document.resize(VERSION_DOCUMENT_OFFSET, 0);
        document.extend_from_slice(self.bytes);
        let address = version_address(self.kind, &self.id.publisher, &self.id.name_hash, &version).unwrap();

        [(self.index(), account(REGISTRY_PROGRAM, index)), (address, account(REGISTRY_PROGRAM, document))]
    }
}

/// The interface of a Vector nonce close, and its one implementation, which runs direct.
fn close_nonce_documents() -> Vec<(Address, Account)> {
    let definitions = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/compiled"));
    let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization_address(ORGANIZATION).unwrap());
    catalog.compile_interface(&read("interfaces/vector/closeNonce.json")).unwrap();
    catalog.compile_implementation(&read("implementations/vector/account/closeNonce.json")).unwrap();
    let compiled = (catalog.interfaces().next().unwrap(), catalog.implementations().next().unwrap());
    let mut interface = Published {
        kind: DocumentKind::Interface,
        discriminator: INTERFACE_DISCRIMINATOR,
        id: compiled.0.document_id,
        bytes: &compiled.0.bytes,
        interface: SYSTEM_PROGRAM,
        approved: Vec::new(),
    };
    let implementation = Published {
        kind: DocumentKind::Implementation,
        discriminator: IMPLEMENTATION_DISCRIMINATOR,
        id: compiled.1.document_id,
        bytes: &compiled.1.bytes,
        interface: interface.index(),
        approved: Vec::new(),
    };
    interface.approved.push(implementation.index());

    [interface.accounts(), implementation.accounts()].concat()
}

fn service(wallet: &Wallet, guarded: bool) -> Arc<Service> {
    service_with_scope(wallet, own_scope(guarded))
}

fn service_with_scope(wallet: &Wallet, scope: Account) -> Arc<Service> {
    let state = [
        (wallet.vector, wallet.account.clone()),
        (wallet.system, account(SYSTEM_PROGRAM, Vec::new())),
        organization(),
        label_book(wallet.system),
        (own_scope_address(&wallet.system).unwrap(), scope),
    ];
    let accounts = state.into_iter().chain(sysvars()).chain(close_nonce_documents()).collect();
    let rpc = RpcClient::new_sender(StatedChain(accounts), RpcClientConfig::default());
    let chain = CachedRpc::with_client(rpc, "ws://unused", DEFAULT_MAX_AGE, SimulateIn::Rpc);
    let relay = KoraRelay::unreachable(KORA, NonZeroU64::new(RELAY_PRICE).unwrap());

    Arc::new(Service { relay: Some(relay), ..service_over(chain) })
}

fn close_nonce(wallet: &Wallet, relay: bool) -> Value {
    let payers = match relay {
        true => Value::Null,
        false => json!({ "fee": base58(&Address([11; 32])) }),
    };

    json!({
        "wallet": base58(&wallet.vector),
        "relay": relay,
        "plan": {
            "spec": "intents@1",
            "kind": "plan",
            "payers": payers,
            "intents": [{
                "interface": "solana.org/vector.closeNonce@^1",
                "implementation": "solana.org/vector.account.closeNonce@^1",
                "inputs": {
                    "vector": base58(&wallet.vector),
                    "nonce": base58(&Address([41; 32])),
                    "receiver": base58(&RECEIVER),
                },
            }],
        },
    })
}

async fn prepare(guarded: bool, relay: bool) -> (StatusCode, Value) {
    let wallet = wallet();

    post_json(&service(&wallet, guarded), "/v1/vector-wallets/prepare", close_nonce(&wallet, relay)).await
}

/// The wallet app sends again without the relay when a refusal ends with these words.
#[tokio::test]
async fn a_relayed_direct_op_under_a_guard_refuses_with_the_retry_hint() {
    let (status, body) = prepare(true, true).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "relayUnavailable", "{body}");
}

#[tokio::test]
async fn a_direct_op_under_a_guard_prepares_without_the_relay() {
    let (status, body) = prepare(true, false).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body["text"].as_str().unwrap().contains("Relay:"), "{body}");
}

/// A wallet whose scope binds it with a guard and that has no counter of that guard gets the
/// registration before its text, paid by its fee payer, with the rent in plain words. The relay pays
/// no rent, so a relayed text says what to do.
#[tokio::test]
async fn a_bound_wallet_without_its_guard_counter_registers_before_its_text() {
    let wallet = wallet();
    let service = service_with_scope(&wallet, enforced_own_scope(true, true));

    let (status, body) = post_json(&service, "/v1/vector-wallets/prepare", close_nonce(&wallet, false)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let also_runs = body["alsoRuns"][0].as_str().unwrap();
    assert!(
        also_runs.starts_with("Creates the guard counter of this wallet, which the fee payer pays once:"),
        "{body}"
    );

    let (status, body) = post_json(&service, "/v1/vector-wallets/prepare", close_nonce(&wallet, true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "relayUnavailable", "{body}");
    assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .ends_with("send this text with a fee payer that holds that much"));
}

/// A scope that does not bind the wallet runs no guard, so no counter is created.
#[tokio::test]
async fn a_wallet_that_its_guarded_scope_does_not_bind_registers_nothing() {
    let (status, body) = prepare(true, false).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["alsoRuns"], json!([]), "{body}");
}

/// No guard refuses here, so the request reaches the later rule that the Vector account pays no fee.
#[tokio::test]
async fn a_relayed_direct_op_without_a_guard_passes_the_guard_rule() {
    let (status, body) = prepare(false, true).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["error"]["message"],
        "a Vector administration op cannot pay a relay fee; send it without the relay"
    );
    assert_eq!(body["error"]["code"], "relayUnavailable", "{body}");
}

/// The Vector account signs the close, and the system wallet is the principal. The call names the
/// principal's own book, so the text prints its label in place of the address.
#[tokio::test]
async fn an_op_that_the_vector_account_signs_prints_the_label_of_the_system_wallets_book() {
    let (status, body) = prepare(false, false).await;
    let text = body["text"].as_str().unwrap();

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!text.contains(&base58(&RECEIVER)) && text.contains("savings"), "{text}");
}

/// An editable own scope of `authority` with one allow entry for each of `allows`.
fn editable_scope(authority: Address, allows: &[&str]) -> Account {
    let mut data = own_scope(false).data;
    data[9] = 0;
    data[46..78].copy_from_slice(&authority.0);
    data[532..536].copy_from_slice(&u32::try_from(allows.len()).unwrap().to_le_bytes());
    let entries = allows.iter().flat_map(|rule| {
        let mut entry = ScopeEntry { rule_len: u8::try_from(rule.len()).unwrap(), ..ScopeEntry::zeroed() };
        entry.rule[..rule.len()].copy_from_slice(rule.as_bytes());

        bytemuck::bytes_of(&entry).to_vec()
    });
    data.extend(entries);

    account(REGISTRY_PROGRAM, data)
}

/// The send interface, and its system implementation, which the registry approves.
fn transfer_documents() -> (Vec<(Address, Account)>, Vec<Address>) {
    let definitions = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/compiled"));
    let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization_address(ORGANIZATION).unwrap());
    catalog.compile_interface(&read("interfaces/token/transfer.json")).unwrap();
    catalog.compile_implementation(&read("implementations/system/token/transfer.json")).unwrap();
    let compiled = (catalog.interfaces().next().unwrap(), catalog.implementations().next().unwrap());
    let mut interface = Published {
        kind: DocumentKind::Interface,
        discriminator: INTERFACE_DISCRIMINATOR,
        id: compiled.0.document_id,
        bytes: &compiled.0.bytes,
        interface: SYSTEM_PROGRAM,
        approved: Vec::new(),
    };
    let implementation = Published {
        kind: DocumentKind::Implementation,
        discriminator: IMPLEMENTATION_DISCRIMINATOR,
        id: compiled.1.document_id,
        bytes: &compiled.1.bytes,
        interface: interface.index(),
        approved: Vec::new(),
    };
    interface.approved.push(implementation.index());

    ([interface.accounts(), implementation.accounts()].concat(), vec![interface.index(), implementation.index()])
}

/// A wallet whose own scope allows `allows`. Its book labels an address when `labeled`, and it has no
/// book otherwise.
fn stranding_service(wallet: &Wallet, allows: &[&str], labeled: bool) -> Arc<Service> {
    let (documents, indexes) = transfer_documents();
    let state = [
        (wallet.vector, wallet.account.clone()),
        (wallet.system, account(SYSTEM_PROGRAM, Vec::new())),
        organization(),
        (own_scope_address(&wallet.system).unwrap(), editable_scope(wallet.system, allows)),
    ];
    let book = labeled.then(|| label_book(wallet.system));
    let accounts = state.into_iter().chain(book).chain(sysvars()).chain(documents).collect();
    let rpc = RpcClient::new_sender(StatedChain(accounts), RpcClientConfig::default());
    let chain = CachedRpc::with_client(rpc, "ws://unused", DEFAULT_MAX_AGE, SimulateIn::Rpc);
    let service = service_over(chain);
    service.registry.set(Listed { organizations: vec![organization().0], indexes });

    Arc::new(service)
}

/// A text of the scope's own changes, each one `(interface, inputs)`. An interface without a range
/// takes `^1`.
fn scope_text(wallet: &Wallet, changes: &[(&str, Value)]) -> Value {
    let scope = base58(&own_scope_address(&wallet.system).unwrap());
    let intents: Vec<Value> = changes
        .iter()
        .map(|(name, inputs)| {
            let mut inputs = inputs.clone();
            inputs["scope"] = json!(scope);
            inputs["authority"] = json!(base58(&wallet.system));

            let (name, range) = name.split_once('@').unwrap_or((name, "^1"));

            json!({
                "interface": format!("solana.org/{name}@{range}"),
                "implementation": format!("solana.org/intents.{name}@{range}"),
                "inputs": inputs,
            })
        })
        .collect();

    json!({
        "wallet": base58(&wallet.vector),
        "plan": { "spec": "intents@1", "kind": "plan", "payers": { "fee": base58(&Address([11; 32])) }, "intents": intents },
    })
}

async fn prepare_scope_text(allows: &[&str], labeled: bool, changes: &[(&str, Value)]) -> (StatusCode, Value) {
    let wallet = wallet();

    post_json(&stranding_service(&wallet, allows, labeled), "/v1/vector-wallets/prepare", scope_text(&wallet, changes))
        .await
}

const SENDS: &str = "interface:solana.org/token.transfer@^1";

#[tokio::test]
async fn a_text_that_denies_every_send_and_every_change_is_refused_in_plain_words() {
    let deny = ("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));
    let (status, body) = prepare_scope_text(&["org:solana.org"], true, &[deny]).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "strandsBunker", "{body}");
    assert!(
        body["error"]["message"].as_str().unwrap().contains("The funds would stay in the vault for ever"),
        "{body}"
    );
}

#[tokio::test]
async fn sends_to_labeled_addresses_and_a_freeze_are_refused_for_a_bunker_with_no_labels() {
    let labeled = ("scope.story.sendToLabeled@^1", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let freeze = ("scope.setLock", json!({ "lock": "frozen" }));
    let (status, body) = prepare_scope_text(&[SENDS], false, &[labeled.clone(), freeze.clone()]).await;

    assert_eq!(body["error"]["code"], "strandsBunker", "{status} {body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("no labeled addresses"), "{body}");

    let (_, kept) = prepare_scope_text(&[SENDS], true, &[labeled, freeze]).await;
    assert_ne!(kept["error"]["code"], "strandsBunker", "{kept}");
}

/// The freeze passes the check and reaches the planner, which this chain cannot serve.
#[tokio::test]
async fn a_freeze_of_a_bunker_that_can_still_send_passes_the_check() {
    let freeze = ("scope.setLock", json!({ "lock": "frozen" }));
    let (_, body) = prepare_scope_text(&["org:solana.org"], false, &[freeze]).await;

    assert_ne!(body["error"]["code"], "strandsBunker", "{body}");
}

#[tokio::test]
async fn a_change_of_the_scope_that_the_service_does_not_know_is_refused() {
    let unknown = ("scope.setSomethingNew", json!({}));
    let (_, body) = prepare_scope_text(&["org:solana.org"], true, &[unknown]).await;

    assert_eq!(body["error"]["code"], "strandsBunker", "{body}");
}
