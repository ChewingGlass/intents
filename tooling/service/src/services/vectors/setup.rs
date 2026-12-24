use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use intents_check_call::vector::{derive_wallet, initialize, GuardAccounts, VectorPrograms};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::{AccountMeta, Budget, Instruction, Transaction};
use intents_registry_client::{find_program_address, instruction_discriminator};
use intents_spec::registry::scope::{GUARD_CONFIG_SEED, GUARD_COUNTER_SEED, SCOPE_CHANGE_SEED, SCOPE_SEED};
use intents_spec::{AccountRole, Address, REGISTRY_PROGRAM};
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

use crate::program_errors::SCOPE_GUARD;
use crate::requests::wire::WireAddress;
use crate::{Service, ServiceError};

use super::{known_guard::KnownGuard, refused};

/// The tags of the registry's `ScopeUpdate` that a setup sends.
const UPDATE_ADD_GUARD: u8 = 3;
const UPDATE_SET_AUTHORITY: u8 = 7;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Setup {
    owner: WireAddress,
    scope_index: u16,
    wallet_index: u16,
    rules: Vec<String>,
    guard_lamports: Option<String>,
}

struct ScopeSetup {
    payer: Address,
    scope: Address,
    wallet: Address,
    config: Option<Address>,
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

pub(crate) async fn setup(service: &Service, request: Setup) -> Result<ScopeSetupMessages, ServiceError> {
    let WireAddress(payer) = request.owner;
    let scope = find_program_address(&[SCOPE_SEED, &payer.0, &request.scope_index.to_le_bytes()], &REGISTRY_PROGRAM)
        .map_err(|error| refused(error.to_string()))?;
    let tail = VectorIdentityTail { scope: VectorScope::Own, index: request.wallet_index };
    let programs = VectorPrograms::for_cluster(service.cluster);
    let wallet = derive_wallet(&programs.core, &programs.ed25519, &payer.0, tail).map_err(refused)?;
    let limit = request
        .guard_lamports
        .as_deref()
        .map(str::parse::<NonZeroU64>)
        .transpose()
        .map_err(|_| refused("the guard cap must be a positive lamport amount"))?;
    let config = limit
        .map(|_| find_program_address(&[GUARD_CONFIG_SEED, &scope.0], &SCOPE_GUARD))
        .transpose()
        .map_err(|error| refused(error.to_string()))?;
    let setup = ScopeSetup { payer, scope, wallet: wallet.system, config };
    let create = setup.create(request.scope_index, &request.rules)?;
    let open = initialize(programs, programs.ed25519, payer, &payer.0, tail).map_err(refused)?;
    let stages = setup.stages(create, open, limit)?;

    let recent = service.chain.latest_blockhash().await?;
    let messages = stages
        .into_iter()
        .map(|instructions| {
            let tx = Transaction { fee_payer: payer, instructions, budget: Budget::MAXIMUM, priority_fee_lamports: 0 };
            let message = WireMessage::compile(&tx, recent.blockhash, MessageVersion::V1, &[])?;
            message.check_size()?;

            Ok::<_, ServiceError>(base64(message.bytes()))
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ScopeSetupMessages {
        wallet: base58(&wallet.vector),
        system_wallet: base58(&wallet.system),
        scope: base58(&scope),
        index: tail.index,
        messages,
    })
}

impl ScopeSetup {
    fn create(&self, index: u16, rules: &[String]) -> Result<Instruction, ServiceError> {
        if rules.len() > 8 || rules.iter().any(|rule| rule.len() > 94) {
            return Err(refused("a setup can create up to eight scope rules of 94 bytes each"));
        }

        let count = u32::try_from(rules.len()).map_err(|error| refused(error.to_string()))?;
        let mut data = [
            &instruction_discriminator("scope_create")[..],
            &index.to_le_bytes(),
            &self.payer.0,
            &[0],
            &300u32.to_le_bytes(),
            &count.to_le_bytes(),
        ]
        .concat();
        for rule in rules {
            let length = u32::try_from(rule.len()).map_err(|error| refused(error.to_string()))?;
            data.extend_from_slice(&length.to_le_bytes());
            data.extend_from_slice(rule.as_bytes());
            data.extend_from_slice(&[0; 6]);
        }

        Ok(Instruction {
            program: REGISTRY_PROGRAM,
            accounts: vec![payer(self.payer), write(self.scope), read(Address::default())],
            data,
        })
    }

    fn stages(
        &self,
        create: Instruction,
        open: Instruction,
        limit: Option<NonZeroU64>,
    ) -> Result<Vec<Vec<Instruction>>, ServiceError> {
        let mut stages = vec![vec![create]];
        let mut finish = vec![own_scope_creation(self.payer, self.wallet)?];
        if let Some((config, limit)) = self.config.zip(limit) {
            let counter = find_program_address(&[GUARD_COUNTER_SEED, &self.scope.0, &self.wallet.0], &SCOPE_GUARD)
                .map_err(|error| refused(error.to_string()))?;
            stages.push(vec![self.configure(config, limit)]);
            let guard = KnownGuard::try_from(GuardAccounts { program: SCOPE_GUARD, config, counter })?;
            finish.extend([guard_registration(self.payer, self.scope, self.wallet, guard), self.attach(config)?]);
        }

        finish.push(self.authority()?);
        finish.push(open);
        stages.push(finish);

        Ok(stages)
    }

    fn configure(&self, config: Address, limit: NonZeroU64) -> Instruction {
        let header = [1, 1, 0, 0, 0, 0, 0, 0];
        let sol = [0; 32];
        let mint = [&sol[..], &60u32.to_le_bytes(), &[1, 0, 0, 0], &limit.get().to_le_bytes()].concat();
        let data = [&instruction_discriminator("configure")[..], &header, &self.scope.0, &mint, &[0; 656]].concat();

        Instruction {
            program: SCOPE_GUARD,
            accounts: vec![payer(self.payer), read(self.scope), write(config), read(Address::default())],
            data,
        }
    }

    fn attach(&self, config: Address) -> Result<Instruction, ServiceError> {
        self.update(UPDATE_ADD_GUARD, &[SCOPE_GUARD.0, config.0].concat())
    }

    fn authority(&self) -> Result<Instruction, ServiceError> {
        self.update(UPDATE_SET_AUTHORITY, &self.wallet.0)
    }

    fn update(&self, tag: u8, argument: &[u8]) -> Result<Instruction, ServiceError> {
        let pending = find_program_address(&[SCOPE_CHANGE_SEED, &self.scope.0], &REGISTRY_PROGRAM)
            .map_err(|error| refused(error.to_string()))?;

        Ok(Instruction {
            program: REGISTRY_PROGRAM,
            accounts: vec![write(self.scope), payer(self.payer), read(Address::default()), write(pending)],
            data: [&instruction_discriminator("update_scope")[..], &[tag], argument].concat(),
        })
    }
}

pub(super) fn guard_registration(
    payer_address: Address,
    scope: Address,
    wallet: Address,
    guard: KnownGuard,
) -> Instruction {
    let guard = guard.accounts();

    Instruction {
        program: guard.program,
        accounts: vec![
            payer(payer_address),
            read(scope),
            read(guard.config),
            read(wallet),
            write(guard.counter),
            read(Address::default()),
        ],
        data: instruction_discriminator("register").to_vec(),
    }
}

/// Creates the own scope of the wallet whose system wallet is `system`. The payer pays its rent.
pub(super) fn own_scope_creation(payer_address: Address, system: Address) -> Result<Instruction, ServiceError> {
    let created =
        intents_registry_client::create_own_scope(&payer_address, &system).map_err(|e| refused(e.to_string()))?;
    let accounts = created.accounts.iter().map(|meta| AccountMeta { address: meta.address, role: meta.role }).collect();

    Ok(Instruction { program: REGISTRY_PROGRAM, accounts, data: created.data })
}

/// A System Program transfer that `from` signs and pays.
pub(super) fn system_transfer(from: Address, to: Address, lamports: u64) -> Instruction {
    const TRANSFER: [u8; 4] = [2, 0, 0, 0];

    Instruction {
        program: Address::default(),
        accounts: vec![payer(from), write(to)],
        data: [&TRANSFER[..], &lamports.to_le_bytes()].concat(),
    }
}

fn read(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}

fn write(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}

fn payer(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::WritableSigner }
}
