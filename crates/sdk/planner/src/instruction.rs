use intents_engine::{BuiltInstruction, Chain, EngineError, MessageInstruction};
use intents_spec::{AccountRole, Address};

use crate::PlanError;

/// An instruction that the planner owns, for a simulation or a plan. Its JSON is the
/// `EarnVaultInstruction` shape: base58 addresses, numeric roles, and base64 data.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Instruction {
    #[serde(rename = "programAddress", with = "crate::wire::base58")]
    pub program: Address,
    pub accounts: Vec<AccountMeta>,
    #[serde(with = "crate::wire::base64")]
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AccountMeta {
    #[serde(with = "crate::wire::base58")]
    pub address: Address,
    #[serde(with = "crate::wire::role")]
    pub role: AccountRole,
}

impl Instruction {
    /// A ComputeBudget instruction, which sets the budget of a legacy or v0 transaction.
    pub fn is_budget(&self) -> bool {
        self.program == crate::COMPUTE_BUDGET_PROGRAM
    }

    pub(crate) fn built<C: Chain>(built: &BuiltInstruction<'_, C>) -> Result<Self, EngineError> {
        let accounts = built
            .accounts()
            .map(|account| account.map(|account| AccountMeta { address: *account.address, role: account.role }))
            .collect::<Result<Vec<_>, _>>()?;
        let data =
            built.data().map(|bytes| bytes.map(|bytes| bytes.as_slice().to_vec())).collect::<Result<Vec<_>, _>>()?;

        Ok(Self { program: *built.program, accounts, data: data.concat() })
    }
}

impl MessageInstruction for Instruction {
    fn program(&self) -> Address {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(Address, AccountRole)> {
        self.accounts.get(index).map(|meta| (meta.address, meta.role))
    }

    fn data(&self) -> &[u8] {
        &self.data
    }
}

/// `IndexedInstructions` (`intents_spec::builder`) over `addresses`, which grows by each
/// address that it does not hold.
pub struct IndexedInstructionsWriter {
    pub addresses: Vec<Address>,
    pub bytes: Vec<u8>,
}

impl IndexedInstructionsWriter {
    /// The count of `instructions`, then each instruction.
    pub fn new<'i>(
        addresses: Vec<Address>,
        instructions: impl ExactSizeIterator<Item = &'i Instruction>,
    ) -> Result<Self, PlanError> {
        let count = u8::try_from(instructions.len()).map_err(|_| PlanError::too_many_accounts(instructions.len()))?;
        let mut writer = Self { addresses, bytes: vec![count] };
        instructions.into_iter().try_for_each(|instruction| writer.push(instruction))?;

        Ok(writer)
    }

    /// The index of `address`, which it appends when `addresses` does not hold it.
    pub fn index(&mut self, address: Address) -> Result<u8, PlanError> {
        let position = match self.addresses.iter().position(|known| *known == address) {
            Some(position) => position,
            None => {
                self.addresses.push(address);
                self.addresses.len().saturating_sub(1)
            }
        };

        u8::try_from(position).map_err(|_| PlanError::too_many_accounts(position))
    }

    fn push(&mut self, instruction: &Instruction) -> Result<(), PlanError> {
        let program = self.index(instruction.program)?;
        let num_accounts = u8::try_from(instruction.accounts.len())
            .map_err(|_| PlanError::too_many_accounts(instruction.accounts.len()))?;
        let data_len =
            u16::try_from(instruction.data.len()).map_err(|_| PlanError::too_many_accounts(instruction.data.len()))?;
        self.bytes.extend_from_slice(&[program, num_accounts]);
        self.bytes.extend_from_slice(&data_len.to_le_bytes());

        for meta in &instruction.accounts {
            let index = self.index(meta.address)?;
            self.bytes.extend_from_slice(&[index, u8::from(meta.role)]);
        }

        self.bytes.extend_from_slice(&instruction.data);

        Ok(())
    }
}
