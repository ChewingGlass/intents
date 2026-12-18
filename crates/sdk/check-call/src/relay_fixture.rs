//! Relayed Vector transactions for unit tests, in the shapes that
//! [`crate::relay_payer::vector_fee`] reads: an intent's `execute`, a direct op, and a relayed cancel.

use intents_planner::{AccountMeta, Instruction, Transaction};
use intents_spec::chain::cluster::Cluster;
use intents_spec::invocation::execute_args::{AccountSlot, ExecuteArgsWriter};
use intents_spec::{AccountRole, Address, REGISTRY_PROGRAM};

use crate::relay_payer::RELAY_BUDGET;
use crate::vector::{VectorPrograms, TRANSFER};

const SYSTEM_PROGRAM: Address = Address([0; 32]);
const VECTOR: Address = Address([2; 32]);
/// The tags of `Execute`, `Direct` and `RelayedCancel` in the head of `Verify` (`VerifyRequestV2`).
const EXECUTE_HEAD: [u8; 7] = [1, 0, 0, 0, 0, 0, 0];
const DIRECT_HEAD: [u8; 7] = [2, 0, 0, 0, 0, 0, 0];
const RELAYED_CANCEL_HEAD: [u8; 7] = [4, 0, 0, 0, 0, 0, 0];

/// A relay that pays `amount` lamports to `payer`.
pub struct RelayFixture {
    pub programs: VectorPrograms,
    pub payer: Address,
    pub amount: u64,
}

impl RelayFixture {
    pub fn new(payer: Address, amount: u64) -> Self {
        Self { programs: VectorPrograms::for_cluster(Cluster::Localnet), payer, amount }
    }

    /// The system wallet of the fixture's Vector account, which pays the relay fee.
    pub fn wallet(&self) -> Result<Address, &'static str> {
        intents_registry_client::find_program_address(&[&VECTOR.0], &self.programs.core)
            .map_err(|_| "no Vector system wallet")
    }

    /// An intent's relay: a `Passthrough` of an `execute` with no step that pays the fee.
    pub fn transaction(&self) -> Result<Transaction, &'static str> {
        self.relay(EXECUTE_HEAD, self.programs.ed25519, &[self.fee_only_execute(&[])?])
    }

    /// An intent's relay whose `execute` also names `extra`.
    pub fn execute_naming(&self, extra: AccountMeta) -> Result<Transaction, &'static str> {
        self.relay(EXECUTE_HEAD, self.programs.ed25519, &[self.fee_only_execute(&[extra])?])
    }

    /// An intent's relay whose `execute` declares `principal` in place of the system wallet.
    pub fn execute_with_principal(&self, principal: Address) -> Result<Transaction, &'static str> {
        let mut execute = self.fee_only_execute(&[])?;
        let slot = execute.accounts.get_mut(3).ok_or("execute has no principal")?;
        slot.address = principal;

        self.relay(EXECUTE_HEAD, self.programs.ed25519, &[execute])
    }

    /// A direct op's relay: `primary`, then the transfer of the fee.
    pub fn transaction_with(&self, primary: Instruction) -> Result<Transaction, &'static str> {
        let fee = transfer(self.wallet()?, self.payer, self.amount);

        self.relay(DIRECT_HEAD, self.programs.ed25519, &[primary, fee])
    }

    /// A relayed cancel of `verifier`, whose `Passthrough` holds `calls`.
    pub fn cancel_with(&self, verifier: Address, calls: &[Instruction]) -> Result<Transaction, &'static str> {
        self.relay(RELAYED_CANCEL_HEAD, verifier, calls)
    }

    /// A relayed cancel that pays the fee and does nothing else.
    pub fn cancel(&self) -> Result<Transaction, &'static str> {
        self.cancel_with(self.programs.ed25519, &[self.fee_only_execute(&[])?])
    }

    /// `execute` with no step, whose principal is the system wallet, then `extra`.
    pub fn fee_only_execute(&self, extra: &[AccountMeta]) -> Result<Instruction, &'static str> {
        let wallet = self.wallet()?;
        let writer = ExecuteArgsWriter {
            steps: Vec::new(),
            expires_at: 0,
            issued_at: 0,
            principal: Some(AccountSlot::new(0)),
            relay_fee: Some(self.amount),
            guards: Vec::new(),
            labels: None,
        };
        let fixed = [signer(self.payer), readonly(wallet), readonly(SYSTEM_PROGRAM), signer(wallet)];

        Ok(Instruction {
            program: REGISTRY_PROGRAM,
            accounts: fixed.into_iter().chain(extra.iter().copied()).collect(),
            data: writer.instruction_data().map_err(|_| "no execute data")?,
        })
    }

    fn relay(&self, head: [u8; 7], verifier: Address, calls: &[Instruction]) -> Result<Transaction, &'static str> {
        let instructions = vec![
            Instruction { program: verifier, accounts: vec![readonly(VECTOR)], data: [&[0][..], &head].concat() },
            Instruction { program: self.programs.core, accounts: vec![writable(VECTOR)], data: vec![0] },
            passthrough(self.programs.core, self.wallet()?, calls)?,
        ];

        Ok(Transaction { fee_payer: self.payer, instructions, budget: RELAY_BUDGET, priority_fee_lamports: 0 })
    }
}

pub fn transfer(from: Address, to: Address, lamports: u64) -> Instruction {
    Instruction {
        program: SYSTEM_PROGRAM,
        accounts: vec![writable(from), writable(to)],
        data: [&TRANSFER[..], &lamports.to_le_bytes()].concat(),
    }
}

/// A Passthrough of `calls` that the Vector account makes as its system wallet `wallet`, which
/// signs by seeds.
fn passthrough(core: Address, wallet: Address, calls: &[Instruction]) -> Result<Instruction, &'static str> {
    let count = u8::try_from(calls.len()).map_err(|_| "too many calls")?;
    let encoded = calls
        .iter()
        .map(|call| {
            let accounts = u8::try_from(call.accounts.len()).map_err(|_| "too many accounts")?;
            let len = u16::try_from(call.data.len()).map_err(|_| "too much data")?;

            Ok([&[accounts][..], &len.to_le_bytes(), &call.data].concat())
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let unsigned = |meta: &AccountMeta| AccountMeta {
        role: AccountRole::new(meta.role.writable(), meta.role.signer() && meta.address != wallet),
        ..*meta
    };
    let call_accounts = calls
        .iter()
        .flat_map(|call| core::iter::once(readonly(call.program)).chain(call.accounts.iter().map(unsigned)));

    Ok(Instruction {
        program: core,
        accounts: [readonly(VECTOR), readonly(VECTOR)].into_iter().chain(call_accounts).collect(),
        data: [&[1, 1, 1, count][..], &encoded.concat()].concat(),
    })
}

fn signer(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::WritableSigner }
}

fn writable(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}

fn readonly(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}
