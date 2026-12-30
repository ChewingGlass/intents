use intents_spec::Address;

use crate::{Instruction, Limit, PlanError};

/// `ComputeBudget111111111111111111111111111111`. A legacy or v0 transaction sets its budget with
/// this program's instructions.
pub const COMPUTE_BUDGET_PROGRAM: Address = Address([
    3, 6, 70, 111, 229, 33, 23, 50, 255, 236, 173, 186, 114, 195, 155, 231, 188, 140, 229, 187, 197, 247, 18, 107, 44,
    67, 155, 58, 64, 0, 0, 0,
]);
/// The runtime charges 5,000 lamports for each signature.
const SIGNATURE_FEE: u64 = 5_000;
const MAX_COMPUTE_UNITS: u32 = 1_400_000;
/// The heap frame that the runtime gives a transaction that requests none.
pub const DEFAULT_HEAP_SIZE: u32 = 32 * 1024;
/// The largest heap frame that a transaction can request.
pub const MAX_HEAP_SIZE: u32 = 256 * 1024;
/// The limits of a v1 message. An account index of an instruction is one byte.
const MAX_ACCOUNTS: usize = 64;
const MAX_INSTRUCTIONS: usize = 64;
const MAX_SIGNATURES: usize = 12;
const MAX_INSTRUCTION_ACCOUNTS: usize = 255;

/// A transaction before its blockhash and its signatures. The planner builds v1 transactions. A
/// legacy or v0 message decodes to one that holds its ComputeBudget instructions too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub fee_payer: Address,
    pub instructions: Vec<Instruction>,
    pub budget: Budget,
    /// The total priority fee, which the v1 header holds.
    pub priority_fee_lamports: u64,
}

/// The compute budget in the v1 header. Its limits default to zero, so every transaction sets them.
/// A legacy or v0 transaction that sets no limit decodes to zero, and the runtime default applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub compute_unit_limit: u32,
    pub loaded_accounts_data_size_limit: u32,
    pub heap_size: u32,
}

impl Budget {
    /// The highest limits. A Vector relay bounds a transaction's budget by them.
    pub const MAXIMUM: Self = Self {
        compute_unit_limit: MAX_COMPUTE_UNITS,
        loaded_accounts_data_size_limit: 64 * 1024 * 1024,
        heap_size: MAX_HEAP_SIZE,
    };

    /// The highest compute and loaded data limits in the default heap frame. A simulation runs
    /// under it, and so does a transaction that no simulation measured.
    pub const UNMEASURED: Self = Self { heap_size: DEFAULT_HEAP_SIZE, ..Self::MAXIMUM };

    /// What a simulation used, with a fifth more compute and a tenth more loaded data, in the heap
    /// frame that the simulations ran in. State can change before the transaction lands, and the
    /// service's LiteSVM charges some programs less compute than a cluster does, such as a Kamino
    /// vault withdrawal by about a tenth.
    pub(crate) fn measured(units_consumed: u64, loaded_accounts_data_size: Option<u32>, heap_size: u32) -> Self {
        let units = u32::try_from(units_consumed.saturating_add(units_consumed / 5))
            .unwrap_or(MAX_COMPUTE_UNITS)
            .min(MAX_COMPUTE_UNITS);
        let with_margin = |used: u64| used.saturating_add(used / 10);
        let loaded = loaded_accounts_data_size.map_or(Self::MAXIMUM.loaded_accounts_data_size_limit, |size| {
            u32::try_from(with_margin(u64::from(size))).unwrap_or(Self::MAXIMUM.loaded_accounts_data_size_limit)
        });

        Self { compute_unit_limit: units, loaded_accounts_data_size_limit: loaded, heap_size }
    }

    /// Whether the budget requests more heap than the default frame. The planner sets a larger frame
    /// only when a simulation ran out of heap in the default one.
    pub fn requests_larger_heap(&self) -> bool {
        self.heap_size > DEFAULT_HEAP_SIZE
    }
}

impl Transaction {
    /// A transaction for a simulation: the highest limits in the default heap frame, and no
    /// priority fee.
    pub(crate) fn unbudgeted(fee_payer: Address, instructions: Vec<Instruction>) -> Self {
        Self { fee_payer, instructions, budget: Budget::UNMEASURED, priority_fee_lamports: 0 }
    }

    /// Fails with the limit of a v1 message that the transaction breaks. The caller checks the
    /// size after it compiles the message.
    pub fn check_fit(&self) -> Result<(), PlanError> {
        let fits = |limit: Limit, used: usize, max: usize| {
            if used > max {
                return Err(PlanError::DoesNotFit { limit, used, max });
            }

            Ok(())
        };
        let widest = self.instructions.iter().map(|instruction| instruction.accounts.len()).max();

        fits(Limit::Accounts, self.accounts().len(), MAX_ACCOUNTS)?;
        fits(Limit::Instructions, self.instructions.len(), MAX_INSTRUCTIONS)?;
        fits(Limit::Signatures, self.signers().len(), MAX_SIGNATURES)?;
        fits(Limit::InstructionAccounts, widest.unwrap_or_default(), MAX_INSTRUCTION_ACCOUNTS)
    }

    /// Every account that the transaction names, the fee payer first, each once.
    pub fn accounts(&self) -> Vec<Address> {
        let named = self.instructions.iter().flat_map(|instruction| {
            core::iter::once(instruction.program).chain(instruction.accounts.iter().map(|meta| meta.address))
        });

        unique(core::iter::once(self.fee_payer).chain(named))
    }

    /// The accounts that these instructions can change after `earlier`: the fee payer, every
    /// account that they name writable, and every account that they name readonly and an earlier
    /// instruction names writable, because a transaction makes an account writable everywhere.
    pub fn changeable_after(&self, earlier: &[crate::Instruction]) -> Vec<Address> {
        let written_earlier = |address: &Address| {
            earlier
                .iter()
                .flat_map(|instruction| &instruction.accounts)
                .any(|meta| meta.address == *address && meta.role.writable())
        };
        let raised = self
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter_map(|meta| (!meta.role.writable() && written_earlier(&meta.address)).then_some(meta.address));

        unique(self.writable_accounts().into_iter().chain(raised))
    }

    /// The fee payer, then every account that an instruction can write, each once. Only these can
    /// change.
    pub fn writable_accounts(&self) -> Vec<Address> {
        let writable = self.instructions.iter().flat_map(|instruction| {
            instruction.accounts.iter().filter(|meta| meta.role.writable()).map(|meta| meta.address)
        });

        unique(core::iter::once(self.fee_payer).chain(writable))
    }

    /// The fee payer, then every other account that an instruction names as a signer, each once.
    pub fn signers(&self) -> Vec<Address> {
        let signers = self.instructions.iter().flat_map(|instruction| {
            instruction.accounts.iter().filter(|meta| meta.role.signer()).map(|meta| meta.address)
        });

        unique(core::iter::once(self.fee_payer).chain(signers))
    }

    pub fn fee(&self) -> u64 {
        let signatures = u64::try_from(self.signers().len()).unwrap_or(u64::MAX);

        estimated_fee(signatures, self.priority_fee_lamports)
    }
}

pub fn estimated_fee(signatures: u64, priority_fee_lamports: u64) -> u64 {
    SIGNATURE_FEE.saturating_mul(signatures).saturating_add(priority_fee_lamports)
}

fn unique(addresses: impl Iterator<Item = Address>) -> Vec<Address> {
    addresses.fold(Vec::new(), |mut unique, address| {
        if !unique.contains(&address) {
            unique.push(address);
        }

        unique
    })
}

/// A signature that the plan needs, and why the address signs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredSignature {
    pub address: Address,
    pub role: SignerRole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignerRole {
    FeePayer,
    RentPayer,
    /// A signer input of the interface, by name.
    Input(String),
    /// An account that the provider of a remote transaction signed for already.
    Provider,
}

impl SignerRole {
    /// The role as the plan JSON writes it: `payer:fee`, `payer:rent`, `input:<name>`, or `provider`.
    pub fn as_text(&self) -> String {
        match self {
            Self::FeePayer => "payer:fee".to_owned(),
            Self::RentPayer => "payer:rent".to_owned(),
            Self::Input(name) => format!("input:{name}"),
            Self::Provider => "provider".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measured_budget_keeps_a_margin_under_the_limit() {
        let budget = Budget::measured(60_000, Some(100_000), DEFAULT_HEAP_SIZE);

        assert_eq!(budget.compute_unit_limit, 72_000);
        assert_eq!(budget.loaded_accounts_data_size_limit, 110_000);
        assert!(!budget.requests_larger_heap());
        assert_eq!(Budget::measured(1_390_000, None, DEFAULT_HEAP_SIZE).compute_unit_limit, MAX_COMPUTE_UNITS);
        assert!(Budget::measured(60_000, None, 64 * 1024).requests_larger_heap());
    }
}
