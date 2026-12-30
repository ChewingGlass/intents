//! The simulations that the planner asks for, and the answers it reads.

use intents_engine::{BuiltInstruction, Chain, EngineError, Recipe, Rent};
use intents_spec::builder::{
    Built, BuiltAddress, IndexedInstruction, IndexedMetaV1, ResultPointerV1, StagedResult, MAX_RETURN_DATA,
    PAYER_RENT_PLACEHOLDER,
};
use intents_spec::{AccountRole, AccountV1, Address};

use crate::run_first::RunFirstAction;
use crate::{Account, AccountMeta, Instruction, PlanError, Transaction};

const SCRATCH_LEN: u64 = 10_240;
const SYSTEM_CREATE_ACCOUNT: [u8; 4] = [0, 0, 0, 0];

/// A transaction for the caller to simulate, with signatures unchecked and any blockhash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Simulation {
    pub transaction: Transaction,
    /// The accounts whose state after the run the result must hold, in this order.
    pub observe: Vec<Address>,
    /// The message to run in place of `transaction` when it is set. `transaction` then holds what
    /// the message decodes to, so the caller can load its accounts.
    pub fixed: Option<FixedMessage>,
    /// Accounts that start in this state, over what the simulator loads: what a spend that cannot
    /// run in the simulation leaves (`projection.rs`). A simulator that cannot set accounts must
    /// refuse a simulation that has any.
    pub state: Vec<(Address, Account)>,
}

/// A serialized message that the simulation runs as it is, such as a provider's signed message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedMessage {
    pub bytes: Vec<u8>,
    pub lookup_tables: Vec<Address>,
}

/// What a simulation returned. `accounts` follows the order of `Simulation::observe`, and `None`
/// is an account that does not exist after the run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimulationResult {
    pub error: Option<String>,
    pub logs: Vec<String>,
    pub return_data: Option<ReturnData>,
    pub accounts: Vec<Option<Account>>,
    pub units_consumed: Option<u64>,
    pub loaded_accounts_data_size: Option<u32>,
    /// The fee that the runtime charged, when the RPC reports it.
    pub fee: Option<u64>,
}

/// The builder of a staged simulation, and the accounts of its call, into which its result's indexes
/// point. The last account is the rent payer's placeholder in place of scratch.
#[derive(Clone, Debug)]
pub(crate) struct StagedCall {
    pub(crate) builder: Address,
    accounts: Vec<Address>,
}

/// What a builder wrote in a staged simulation: its return data, which points into scratch, and
/// the data of scratch.
struct BuilderAnswer {
    call: StagedCall,
    return_data: Vec<u8>,
    scratch: Vec<u8>,
}

/// A builder's staged result that is not a refusal.
enum BuilderResult<'a> {
    Built(StagedBuild),
    MoreAccounts(&'a [Address]),
}

/// A builder's instructions with each index looked up in its call's accounts, its outputs, and the
/// bytes that the registry states back.
pub(crate) struct StagedBuild {
    pub(crate) instructions: Vec<Instruction>,
    pub(crate) outputs: Vec<u8>,
    pub(crate) stated: Vec<u8>,
}

impl StagedBuild {
    fn of(built: &Built<'_>, accounts: &[Address]) -> Result<Self, PlanError> {
        let address = |index: intents_spec::builder::PassedAccountIndex| match built.locate(index, accounts) {
            Some(BuiltAddress::Account(address) | BuiltAddress::Inline(address)) => Ok(*address),
            None => Err(PlanError::NoBuilderResult),
        };
        let meta = |meta: &IndexedMetaV1| Ok(AccountMeta { address: address(meta.account)?, role: meta.role()? });
        let instruction = |indexed: IndexedInstruction<'_>| -> Result<Instruction, PlanError> {
            Ok(Instruction {
                program: address(indexed.program)?,
                accounts: indexed.accounts.iter().map(meta).collect::<Result<_, PlanError>>()?,
                data: indexed.data.to_vec(),
            })
        };
        let instructions = built.instructions.map(|indexed| instruction(indexed?)).collect::<Result<_, _>>()?;

        Ok(Self { instructions, outputs: built.outputs.to_vec(), stated: built.stated.to_vec() })
    }
}

/// A builder asks for accounts in at most 4 rounds. The census needs at most 3.
const MAX_BUILDER_ROUNDS: usize = 4;

/// Where the build that lands puts its result. A build under `execute` without a result account
/// returns it in the return data. Any other build, such as a built-only step, has no bound.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum ResultRoom {
    #[default]
    Unbounded,
    ReturnData,
}

impl ResultRoom {
    /// The room of a build of `recipe` under `execute`.
    pub(crate) fn executed(recipe: &Recipe<'_>) -> Result<Self, PlanError> {
        match recipe.implementation().accounts()?.iter().any(AccountV1::result) {
            true => Ok(Self::Unbounded),
            false => Ok(Self::ReturnData),
        }
    }

    /// Refuses a built result of `len` bytes that the build that lands cannot return. The staged
    /// result has the same layout, so the executed result has the same length.
    fn holds(self, len: usize) -> Result<(), PlanError> {
        match self {
            Self::Unbounded => Ok(()),
            Self::ReturnData if len <= MAX_RETURN_DATA => Ok(()),
            Self::ReturnData => Err(PlanError::ResultTooLarge { len }),
        }
    }
}

/// The accounts that a builder asked for so far, the count of its staged simulations, and where
/// the build that lands returns its result.
#[derive(Default)]
pub(crate) struct BuilderRounds {
    pub(crate) extra_accounts: Vec<Address>,
    pub(crate) simulations: usize,
    pub(crate) room: ResultRoom,
}

impl BuilderRounds {
    /// The next staged simulation of the builder, after `earlier`, with its result in `scratch`.
    pub(crate) fn stage<C: Chain>(
        &mut self,
        recipe: &mut Recipe<'_>,
        chain: &C,
        nested_call: &[u8],
        earlier: &[Instruction],
        funder: Address,
        scratch: Address,
    ) -> Result<Simulation, PlanError> {
        if self.simulations == MAX_BUILDER_ROUNDS {
            return Err(PlanError::TooManyRounds);
        }

        let signing = state_signing_accounts(recipe, chain, &self.extra_accounts, nested_call)?;
        let call = recipe.nesting_builder_call(chain, &self.extra_accounts, nested_call)?;
        let simulation = Simulation::staged(&call, &signing, earlier, funder, scratch)?;
        self.simulations = self.simulations.saturating_add(1);

        Ok(simulation)
    }

    /// The builder's build, or `None` when it asked for more accounts, which the next stage passes.
    pub(crate) fn answer(
        &mut self,
        call: StagedCall,
        result: SimulationResult,
    ) -> Result<Option<StagedBuild>, PlanError> {
        match BuilderAnswer::read(call, result)?.result(self.room)? {
            BuilderResult::Built(built) => Ok(Some(built)),
            BuilderResult::MoreAccounts(addresses) => {
                self.extra_accounts.extend_from_slice(addresses);
                Ok(None)
            }
        }
    }
}

impl BuilderAnswer {
    /// The length of the result that the return data points at. `StagedResult::parse` read the
    /// pointer first.
    fn built_len(&self) -> Result<usize, PlanError> {
        let pointer: &ResultPointerV1 =
            bytemuck::try_from_bytes(&self.return_data).map_err(|_| PlanError::NoBuilderResult)?;

        usize::try_from(pointer.len.get()).map_err(|_| PlanError::NoBuilderResult)
    }

    /// The answer of `builder` in a staged simulation. A failed simulation is an error.
    fn read(call: StagedCall, result: SimulationResult) -> Result<Self, PlanError> {
        if let Some(error) = result.error {
            return Err(PlanError::Simulation { error, logs: result.logs });
        }

        let return_data =
            result.return_data.filter(|data| data.program == call.builder).ok_or(PlanError::NoBuilderResult)?;
        let scratch = result.accounts.into_iter().next().flatten().ok_or(PlanError::NoScratch)?;

        Ok(Self { call, return_data: return_data.data, scratch: scratch.data })
    }

    /// The staged result. A refusal is an error, and so is a build that `room` cannot hold.
    fn result(&self, room: ResultRoom) -> Result<BuilderResult<'_>, PlanError> {
        match StagedResult::parse(&self.return_data, &self.scratch)? {
            StagedResult::Built(built) => {
                room.holds(self.built_len()?)?;

                Ok(BuilderResult::Built(StagedBuild::of(&built, &self.call.accounts)?))
            }
            StagedResult::MoreAccounts(addresses) => Ok(BuilderResult::MoreAccounts(addresses)),
            StagedResult::Refused(refused) => {
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
                let (code, message) = (text(refused.code), text(refused.message));

                Err(match refused.run_first.as_ref().map(RunFirstAction::from) {
                    Some(action) => PlanError::RunFirst { code, message, action: Box::new(action) },
                    None => PlanError::Refused { code, message },
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An executed build without a result account returns its result in the return data.
    #[test]
    fn a_result_longer_than_the_return_data_needs_a_result_account() {
        assert_eq!(ResultRoom::ReturnData.holds(MAX_RETURN_DATA), Ok(()));
        assert_eq!(
            ResultRoom::ReturnData.holds(MAX_RETURN_DATA + 1),
            Err(PlanError::ResultTooLarge { len: MAX_RETURN_DATA + 1 })
        );
        assert_eq!(ResultRoom::Unbounded.holds(4_096), Ok(()));
        assert_eq!(MAX_RETURN_DATA, 1_024);
    }

    /// A builtin logs no units, and an inner call's units count in its top-level instruction.
    #[test]
    fn reads_the_units_of_each_top_level_instruction() {
        let logs: Vec<String> = [
            "Program 11111111111111111111111111111111 invoke [1]",
            "Program 11111111111111111111111111111111 success",
            "Program Reg invoke [1]",
            "Program Token invoke [2]",
            "Program Token consumed 4645 of 190000 compute units",
            "Program Token success",
            "Program Reg consumed 21000 of 199850 compute units",
            "Program Reg success",
            "Program Light invoke [1]",
            "Program Light consumed 900 of 178850 compute units",
            "Program Light failed: custom program error: 0x1",
        ]
        .map(String::from)
        .to_vec();

        assert_eq!(units_by_instruction(&logs), [None, Some(21_000), Some(900)]);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReturnData {
    pub program: Address,
    pub data: Vec<u8>,
}

/// The compute units of each top-level instruction, read from the program logs. A builtin
/// program, such as the System program, logs no units, so its entry is `None`.
pub(crate) fn units_by_instruction(logs: &[String]) -> Vec<Option<u64>> {
    logs.iter().fold(Tally::default(), |tally, line| tally.read(line)).units
}

/// The units of each top-level instruction so far, and the depth of the running invocation.
#[derive(Default)]
struct Tally {
    units: Vec<Option<u64>>,
    depth: usize,
}

impl Tally {
    /// `Program <id> invoke [<depth>]`, `Program <id> consumed <n> of <m> compute units`, and
    /// `Program <id> success` or `Program <id> failed: <reason>`.
    fn read(mut self, line: &str) -> Self {
        let words: Vec<&str> = line.split_whitespace().collect();

        match words.as_slice() {
            ["Program", _, "invoke", depth] => {
                self.depth = depth.trim_matches(['[', ']']).parse().unwrap_or(self.depth);
                if self.depth == 1 {
                    self.units.push(None);
                }
            }
            ["Program", _, "consumed", units, "of", _, "compute", "units"] if self.depth == 1 => {
                if let Some(last) = self.units.last_mut() {
                    *last = units.parse().ok();
                }
            }
            ["Program", _, "success"] => self.depth = self.depth.saturating_sub(1),
            ["Program", _, failed, ..] if failed.starts_with("failed") => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }

        self
    }
}

impl Simulation {
    /// A staged builder call. The transaction runs `earlier`, then creates scratch, owned by the
    /// builder, then calls the builder with `signing`, then scratch, as its last accounts. `funder` pays the fee and
    /// the scratch rent.
    pub(crate) fn staged<C: Chain>(
        call: &BuiltInstruction<'_, C>,
        signing: &[Address],
        earlier: &[Instruction],
        funder: Address,
        scratch: Address,
    ) -> Result<Self, EngineError> {
        let builder = *call.program;
        // A simulation reads no Rent sysvar, and lands nothing. The highest rate covers any cluster's
        // minimum, and only has to be in the funder's balance.
        let scratch_rent = Rent::HIGHEST.exempt_minimum(SCRATCH_LEN).ok_or(EngineError::Compute)?;
        let create_scratch = Instruction {
            program: Address::default(),
            accounts: vec![
                AccountMeta { address: funder, role: AccountRole::WritableSigner },
                AccountMeta { address: scratch, role: AccountRole::WritableSigner },
            ],
            data: [&SYSTEM_CREATE_ACCOUNT[..], &scratch_rent.to_le_bytes(), &SCRATCH_LEN.to_le_bytes(), &builder.0]
                .concat(),
        };

        let mut call = Instruction::built(call)?;
        let signing = signing.iter().map(|address| AccountMeta { address: *address, role: AccountRole::Readonly });
        call.accounts.extend(signing);
        call.accounts.push(AccountMeta { address: scratch, role: AccountRole::WritableSigner });

        let instructions = earlier.iter().cloned().chain([create_scratch, call]).collect();
        let transaction = Transaction::unbudgeted(funder, instructions);

        Ok(Self { transaction, observe: vec![scratch], fixed: None, state: Vec::new() })
    }

    /// The call of a staged simulation, its last instruction.
    pub(crate) fn staged_call(&self) -> Result<StagedCall, PlanError> {
        let call = self.transaction.instructions.last().ok_or(PlanError::NoBuilderResult)?;
        let (_, named) = call.accounts.split_last().ok_or(PlanError::NoBuilderResult)?;
        let accounts = named.iter().map(|meta| meta.address).chain([PAYER_RENT_PLACEHOLDER]).collect();

        Ok(StagedCall { builder: call.program, accounts })
    }
}

/// States `{builder.bumps}` as the count of the builder call's accounts that sign the intent
/// ([`Recipe::signs_intent`]), and returns those accounts once each. The registry passes the same
/// accounts in its call, so the builder raises the same entries in both modes.
fn state_signing_accounts<C: Chain>(
    recipe: &mut Recipe<'_>,
    chain: &C,
    extra_accounts: &[Address],
    nested_call: &[u8],
) -> Result<Vec<Address>, EngineError> {
    let call = recipe.nesting_builder_call(chain, extra_accounts, nested_call)?;
    let signing = call.accounts().try_fold(Vec::new(), |mut signing: Vec<Address>, account| {
        let address = *account?.address;
        if !signing.contains(&address) && recipe.signs_intent(&address)? {
            signing.push(address);
        }

        Ok::<_, EngineError>(signing)
    })?;
    let count = u8::try_from(signing.len()).map_err(|_| EngineError::TooManyAccounts)?;
    recipe.state_to_builder(&[count])?;

    Ok(signing)
}
