//! The messages that the service compiles to open a Vector wallet, measured in LiteSVM. A create
//! (`tooling/service/src/services/vectors/create.rs`) opens the wallet and its own scope. A scope
//! setup (`setup.rs` there) creates a scope, can cap it with the scope guard, and opens a wallet in
//! it. Each message here holds the instructions of that file, from the same builders, in order.
//! The fixtures of `packages/intents-client/src/fixtures/` pin the service's bytes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the fixture panics like the tests that call it")]

use core::num::{NonZeroU32, NonZeroU64};

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes};
use intents_check_call::vector::{derive_wallet, initialize, initialize_steps, VectorPrograms};
use intents_registry_client as registry_client;
use intents_registry_client::{RegistryInstruction, ScopeUpdate};
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};
use intents_vector_text::{Cluster, VECTOR_ID};

use super::{budget, initialize_pause, own_scope, MLDSA44_VERIFIER, NOW, VERIFIER};
use crate::cost::{instructions_cost, Cost};
use crate::intents::spec_address;
use crate::labels::solana;
use crate::svm::{failure, send, svm, Failure, SOL};

/// The age and the cap window of a scope that a setup creates, as the service sets them.
const SCOPE_MAXIMUM_AGE_SECONDS: u32 = 300;
const GUARD_WINDOW: NonZeroU32 = NonZeroU32::MIN.saturating_add(59);
const FUND_LAMPORTS: u64 = 12_345_678;
const HOSTED_SETUPS: &str = include_str!("../../../../../../packages/intents-client/src/fixtures/hosted-setups.json");

/// The guarded request of the service's fixture. The test signs as its own owner, because the
/// fixture's owner is a devnet key.
struct GuardedRequest {
    scope_index: u16,
    wallet_index: u16,
    rules: Vec<String>,
    guard_lamports: NonZeroU64,
}

impl GuardedRequest {
    fn recorded() -> Self {
        let setups: serde_json::Value = serde_json::from_str(HOSTED_SETUPS).unwrap();
        let request = &setups["guarded"]["request"];
        let index = |key: &str| u16::try_from(request[key].as_u64().unwrap()).unwrap();

        Self {
            scope_index: index("scopeIndex"),
            wallet_index: index("walletIndex"),
            rules: serde_json::from_value(request["rules"].clone()).unwrap(),
            guard_lamports: request["guardLamports"].as_str().unwrap().parse().unwrap(),
        }
    }
}

pub(crate) struct CreateCosts {
    pub(crate) ed25519: Cost,
    /// The first message, which also creates the own scope, then each message that expands the key.
    pub(crate) mldsa44: Vec<Cost>,
}

pub(crate) struct SetupCosts {
    pub(crate) create_scope: Cost,
    pub(crate) configure_guard: Cost,
    pub(crate) open_wallet: Cost,
}

/// The Vector programs, both verifiers with their pause accounts, the scope guard and the localnet
/// scope defaults.
fn hosted_svm(payer: &Keypair) -> Result<LiteSVM, Failure> {
    let mut svm = svm()?;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../text-ed25519");
    let vector = intents_program_testing::fixture_program(path, "vector.so").map_err(failure)?;
    let programs: [(Address, &[u8]); 4] = [
        (VECTOR_ID, &vector),
        (VERIFIER, include_bytes!("../../../../../target/deploy/text_ed25519.so")),
        (MLDSA44_VERIFIER, include_bytes!("../../../../../target/deploy/text_mldsa44.so")),
        (scope_guard::ID, include_bytes!("../../../../../target/deploy/scope_guard.so")),
    ];
    for (address, binary) in programs {
        svm.add_program(address, binary).map_err(|error| failure(format!("{error:?}")))?;
    }

    svm.airdrop(&payer.pubkey(), 10 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    initialize_pause(&mut svm, payer, &VERIFIER)?;
    initialize_pause(&mut svm, payer, &MLDSA44_VERIFIER)?;

    let mut clock = svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = i64::try_from(NOW).map_err(|error| failure(error.to_string()))?;
    svm.set_sysvar(&clock);
    own_scope::set_defaults(&mut svm, Cluster::Localnet.scope_default_rules())?;

    Ok(svm)
}

fn programs() -> VectorPrograms {
    VectorPrograms {
        core: spec_address(&VECTOR_ID),
        ed25519: spec_address(&VERIFIER),
        mldsa44: spec_address(&MLDSA44_VERIFIER),
    }
}

fn converted(instruction: &intents_planner::Instruction) -> Instruction {
    intents_message::solana_instruction(instruction)
}

fn scope_guard_call(built: RegistryInstruction) -> Instruction {
    Instruction { program_id: scope_guard::ID, ..solana(built) }
}

fn transfer(from: &Address, to: &Address, lamports: u64) -> Instruction {
    let data = [&[2, 0, 0, 0][..], &lamports.to_le_bytes()].concat();

    Instruction {
        program_id: Address::default(),
        accounts: vec![AccountMeta::new(*from, true), AccountMeta::new(*to, false)],
        data,
    }
}

/// Measures each message under the service's compute limit, then sends it, so the next message runs
/// on its result.
fn measured_in_order(
    svm: &mut LiteSVM,
    payer: &Keypair,
    messages: Vec<Vec<Instruction>>,
) -> Result<Vec<Cost>, Failure> {
    messages
        .into_iter()
        .map(|message| {
            let message: Vec<Instruction> = [budget()].into_iter().chain(message).collect();
            let cost = instructions_cost(svm, &message, &[payer])?;
            send(svm, &message, &[payer])?;

            Ok(cost)
        })
        .collect()
}

/// A create: the own scope, the funding of the system wallet, and the `Initialize` steps. The first
/// message holds the preamble.
fn create_messages(payer: &Address, verifier: &Address, key: &[u8], index: u16) -> Vec<Vec<Instruction>> {
    let tail = VectorIdentityTail { scope: VectorScope::Own, index };
    let (payer, verifier) = (spec_address(payer), spec_address(verifier));
    let wallet = derive_wallet(&programs().core, &verifier, key, tail).unwrap();
    let system = Address::new_from_array(wallet.system.0);
    let own_scope = solana(registry_client::create_own_scope(&payer, &wallet.system).unwrap());
    let funding = transfer(&Address::new_from_array(payer.0), &system, FUND_LAMPORTS);
    let mut preamble = vec![own_scope, funding];

    let steps = initialize_steps(programs(), verifier, payer, key, tail).unwrap();

    steps.iter().map(|step| preamble.drain(..).chain([converted(step)]).collect()).collect()
}

pub(crate) fn create_costs() -> Result<CreateCosts, Failure> {
    let payer = Keypair::new_from_array([0x91; 32]);
    let mut svm = hosted_svm(&payer)?;
    let owner = Keypair::new_from_array([0x92; 32]);
    let ed25519 = create_messages(&payer.pubkey(), &VERIFIER, owner.pubkey().as_ref(), 3);
    let [ed25519] = measured_in_order(&mut svm, &payer, ed25519)?[..] else {
        return Err(failure("an Ed25519 create is one message".into()));
    };

    let (public, _) = ml_dsa_44::KG::keygen_from_seed(&[0x93; 32]);
    let mldsa44 = create_messages(&payer.pubkey(), &MLDSA44_VERIFIER, &public.into_bytes(), 1);
    let mldsa44 = measured_in_order(&mut svm, &payer, mldsa44)?;

    Ok(CreateCosts { ed25519, mldsa44 })
}

/// A guarded setup: the scope, the guard's config, then the own scope, the guard registration, the
/// guard, the authority and the wallet.
fn setup_messages(owner: &Address, request: &GuardedRequest) -> Vec<Vec<Instruction>> {
    let payer = spec_address(owner);
    let scope = registry_client::scope_address(&payer, request.scope_index).unwrap();
    let tail = VectorIdentityTail { scope: VectorScope::Own, index: request.wallet_index };
    let wallet = derive_wallet(&programs().core, &programs().ed25519, &payer.0, tail).unwrap();
    let guard = spec_address(&scope_guard::ID);
    let config = registry_client::guard_config_address(&guard, &scope).unwrap();
    let counter = registry_client::guard_counter_address(&guard, &scope, &wallet.system).unwrap();
    let update = |update| solana(registry_client::update_scope(&scope, &payer, update).unwrap());

    let rules: Vec<&str> = request.rules.iter().map(String::as_str).collect();
    let create = registry_client::create_scope(&payer, request.scope_index, &payer, SCOPE_MAXIMUM_AGE_SECONDS, &rules);
    let configure = registry_client::configure_sol_cap(&payer, &scope, &config, GUARD_WINDOW, request.guard_lamports);
    let open = initialize(programs(), programs().ed25519, payer, &payer.0, tail).unwrap();
    let finish = vec![
        solana(registry_client::create_own_scope(&payer, &wallet.system).unwrap()),
        scope_guard_call(registry_client::register_with_guard(&payer, &scope, &config, &wallet.system, &counter)),
        update(ScopeUpdate::AddGuard { program: guard, config }),
        update(ScopeUpdate::SetAuthority(wallet.system)),
        converted(&open),
    ];

    vec![vec![solana(create.unwrap())], vec![scope_guard_call(configure)], finish]
}

pub(crate) fn setup_costs() -> Result<SetupCosts, Failure> {
    let owner = Keypair::new_from_array([0x94; 32]);
    let mut svm = hosted_svm(&owner)?;
    let messages = setup_messages(&owner.pubkey(), &GuardedRequest::recorded());

    let [create_scope, configure_guard, open_wallet] = measured_in_order(&mut svm, &owner, messages)?[..] else {
        return Err(failure("a guarded setup is three messages".into()));
    };

    Ok(SetupCosts { create_scope, configure_guard, open_wallet })
}
