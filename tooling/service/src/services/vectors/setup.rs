use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

use intents_check_call::vector::{derive_wallet, initialize, GuardAccounts, VectorPrograms};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_client::Blockhash;
use intents_planner::{AccountMeta, Budget, Instruction, Transaction};
use intents_registry_client::{
    configure_sol_cap, create_scope, guard_config_address, guard_counter_address, register_with_guard, scope_address,
    update_scope, RegistryError, RegistryInstruction, ScopeUpdate,
};
use intents_spec::registry::scope::RULE_LEN;
use intents_spec::{AccountRole, Address, REGISTRY_PROGRAM};
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

use crate::program_errors::SCOPE_GUARD;
use crate::requests::wire::WireAddress;
use crate::{Service, ServiceError};

use super::{known_guard::KnownGuard, refused};

/// The message age of a scope that a setup creates.
const SCOPE_MAXIMUM_AGE_SECONDS: u32 = 300;
/// The window of the guard's cap that a setup writes: 60 seconds.
const GUARD_WINDOW: NonZeroU32 = NonZeroU32::MIN.saturating_add(59);
const MAX_RULES: usize = 8;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Setup {
    owner: WireAddress,
    scope_index: u16,
    wallet_index: u16,
    rules: Vec<String>,
    guard_lamports: Option<String>,
}

/// The messages that create the scope and open the wallet, which the owner signs and sends in order.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScopeSetupMessages {
    wallet: String,
    system_wallet: String,
    scope: String,
    index: u16,
    messages: Vec<String>,
}

/// The owner pays and signs every message, and the scope's authority moves to the wallet at the end.
struct ScopeSetup {
    payer: Address,
    scope: Address,
    wallet: Address,
    vector: Address,
}

/// The instructions of each message of a setup, in the order that they land.
struct SetupStages {
    setup: ScopeSetup,
    stages: Vec<Vec<Instruction>>,
}

pub(crate) async fn setup(service: &Service, request: Setup) -> Result<ScopeSetupMessages, ServiceError> {
    let SetupStages { setup, stages } = setup_stages(VectorPrograms::for_cluster(service.cluster), &request)?;
    let recent = service.chain.latest_blockhash().await?;

    Ok(ScopeSetupMessages {
        wallet: base58(&setup.vector),
        system_wallet: base58(&setup.wallet),
        scope: base58(&setup.scope),
        index: request.wallet_index,
        messages: compiled(setup.payer, stages, recent.blockhash)?,
    })
}

/// The base64 v1 message of each stage, which `payer` pays for and signs. Each stage runs in the
/// default heap frame, which the registry's `cost_pins.rs` checks, so no message requests a frame.
fn compiled(payer: Address, stages: Vec<Vec<Instruction>>, blockhash: Blockhash) -> Result<Vec<String>, ServiceError> {
    stages
        .into_iter()
        .map(|instructions| {
            let tx =
                Transaction { fee_payer: payer, instructions, budget: Budget::UNMEASURED, priority_fee_lamports: 0 };
            let message = WireMessage::compile(&tx, blockhash, MessageVersion::V1, &[])?;
            message.check_size()?;

            Ok(base64(message.bytes()))
        })
        .collect()
}

/// The scope, then the guard's config when the request caps SOL, then the own scope, the guard
/// registration, the authority and the wallet.
fn setup_stages(programs: VectorPrograms, request: &Setup) -> Result<SetupStages, ServiceError> {
    let WireAddress(payer) = request.owner;
    let scope = scope_address(&payer, request.scope_index).map_err(unbuilt)?;
    let tail = VectorIdentityTail { scope: VectorScope::Own, index: request.wallet_index };
    let wallet = derive_wallet(&programs.core, &programs.ed25519, &payer.0, tail).map_err(refused)?;
    let limit = request
        .guard_lamports
        .as_deref()
        .map(str::parse::<NonZeroU64>)
        .transpose()
        .map_err(|_| refused("the guard cap must be a positive lamport amount"))?;
    let rules: Vec<&str> = request.rules.iter().map(String::as_str).collect();
    if rules.len() > MAX_RULES || rules.iter().any(|rule| rule.len() > RULE_LEN) {
        return Err(refused(format!("a setup can create up to eight scope rules of {RULE_LEN} bytes each")));
    }

    let setup = ScopeSetup { payer, scope, wallet: wallet.system, vector: wallet.vector };
    let create = create_scope(&payer, request.scope_index, &payer, SCOPE_MAXIMUM_AGE_SECONDS, &rules);
    let open = initialize(programs, programs.ed25519, payer, &payer.0, tail).map_err(refused)?;
    let stages = setup.stages(registry(create)?, open, limit)?;

    Ok(SetupStages { setup, stages })
}

impl ScopeSetup {
    fn stages(
        &self,
        create: Instruction,
        open: Instruction,
        limit: Option<NonZeroU64>,
    ) -> Result<Vec<Vec<Instruction>>, ServiceError> {
        let mut stages = vec![vec![create]];
        let mut finish = vec![own_scope_creation(self.payer, self.wallet)?];
        if let Some(limit) = limit {
            let config = guard_config_address(&SCOPE_GUARD, &self.scope).map_err(unbuilt)?;
            let counter = guard_counter_address(&SCOPE_GUARD, &self.scope, &self.wallet).map_err(unbuilt)?;
            let configure = configure_sol_cap(&self.payer, &self.scope, &config, GUARD_WINDOW, limit);
            stages.push(vec![on(SCOPE_GUARD, configure)]);
            let guard = KnownGuard::try_from(GuardAccounts { program: SCOPE_GUARD, config, counter })?;
            let attach = ScopeUpdate::AddGuard { program: SCOPE_GUARD, config };
            finish.extend([guard_registration(self.payer, self.scope, self.wallet, guard), self.update(attach)?]);
        }

        finish.push(self.update(ScopeUpdate::SetAuthority(self.wallet))?);
        finish.push(open);
        stages.push(finish);

        Ok(stages)
    }

    fn update(&self, update: ScopeUpdate) -> Result<Instruction, ServiceError> {
        registry(update_scope(&self.scope, &self.payer, update))
    }
}

pub(super) fn guard_registration(payer: Address, scope: Address, wallet: Address, guard: KnownGuard) -> Instruction {
    let guard = guard.accounts();

    on(guard.program, register_with_guard(&payer, &scope, &guard.config, &wallet, &guard.counter))
}

/// Creates the own scope of the wallet whose system wallet is `system`. The payer pays its rent.
pub(super) fn own_scope_creation(payer: Address, system: Address) -> Result<Instruction, ServiceError> {
    registry(intents_registry_client::create_own_scope(&payer, &system))
}

fn registry(built: Result<RegistryInstruction, RegistryError>) -> Result<Instruction, ServiceError> {
    built.map(|built| on(REGISTRY_PROGRAM, built)).map_err(unbuilt)
}

fn unbuilt(error: RegistryError) -> ServiceError {
    refused(error.to_string())
}

fn on(program: Address, built: RegistryInstruction) -> Instruction {
    let accounts = built.accounts.iter().map(|meta| AccountMeta { address: meta.address, role: meta.role }).collect();

    Instruction { program, accounts, data: built.data }
}

/// A System Program transfer that `from` signs and pays.
pub(super) fn system_transfer(from: Address, to: Address, lamports: u64) -> Instruction {
    const TRANSFER: [u8; 4] = [2, 0, 0, 0];

    Instruction {
        program: Address::default(),
        accounts: vec![
            AccountMeta { address: from, role: AccountRole::WritableSigner },
            AccountMeta { address: to, role: AccountRole::Writable },
        ],
        data: [&TRANSFER[..], &lamports.to_le_bytes()].concat(),
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use intents_spec::chain::cluster::Cluster;
    use serde_json::Value;

    use super::*;

    const HOSTED_SETUPS: &str = include_str!("../../../../../packages/intents-client/src/fixtures/hosted-setups.json");

    /// The page's review reads the same fixture, so a change to a setup instruction breaks both.
    #[test]
    fn a_setup_builds_the_recorded_messages() {
        let setups: Value = serde_json::from_str(HOSTED_SETUPS).unwrap();

        for name in ["guarded", "unguarded"] {
            let request: Setup = serde_json::from_value(setups[name]["request"].clone()).unwrap();
            let SetupStages { setup, stages } =
                setup_stages(VectorPrograms::for_cluster(Cluster::Devnet), &request).unwrap();
            let recorded: Vec<String> = serde_json::from_value(setups[name]["answer"]["messages"].clone()).unwrap();
            let first = base64::engine::general_purpose::STANDARD.decode(&recorded[0]).unwrap();
            let blockhash = *WireMessage::parse(&first).unwrap().solana().recent_blockhash();

            assert_eq!(compiled(setup.payer, stages, blockhash).unwrap(), recorded, "{name}");
        }
    }
}
