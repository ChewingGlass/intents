//! A Vector relay transaction for unit tests: one primary System transfer, `end_intent` and the
//! relay payment, in the shape that [`crate::relay_payer::vector_fee`] admits.

use intents_planner::{AccountMeta, Instruction, Transaction};
use intents_spec::chain::cluster::Cluster;
use intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};

use crate::relay_payer::RELAY_BUDGET;
use crate::vector::{VectorPrograms, TRANSFER};

const SYSTEM_PROGRAM: Address = Address([0; 32]);
const VECTOR: Address = Address([2; 32]);
const RECIPIENT: Address = Address([3; 32]);
const SCRATCH: Address = Address([4; 32]);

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

    /// The relay with a transfer of one lamport from the wallet as its primary call.
    pub fn transaction(&self) -> Result<Transaction, &'static str> {
        let wallet = self.wallet()?;

        self.transaction_with(transfer(wallet, RECIPIENT, 1))
    }

    /// The relay with `primary` as its primary call.
    pub fn transaction_with(&self, primary: Instruction) -> Result<Transaction, &'static str> {
        let end = Instruction {
            program: REGISTRY_PROGRAM,
            accounts: vec![writable(self.payer), writable(SCRATCH)],
            data: END_INTENT.to_vec(),
        };
        let fee = transfer(self.wallet()?, self.payer, self.amount);
        let instructions = vec![
            Instruction { program: self.programs.ed25519, accounts: vec![readonly(VECTOR)], data: vec![0] },
            Instruction { program: self.programs.core, accounts: vec![writable(VECTOR)], data: vec![0] },
            passthrough(self.programs.core, &[primary, end, fee])?,
        ];

        Ok(Transaction { fee_payer: self.payer, instructions, budget: RELAY_BUDGET, priority_fee_lamports: 0 })
    }
}

impl RelayFixture {
    /// A relayed cancel: its `Verify`, its `Advance`, and a `Passthrough` of `calls`.
    pub fn cancel_with(&self, verifier: Address, calls: &[Instruction]) -> Result<Transaction, &'static str> {
        let instructions = vec![
            Instruction { program: verifier, accounts: vec![readonly(VECTOR)], data: vec![0] },
            Instruction { program: self.programs.core, accounts: vec![writable(VECTOR)], data: vec![0] },
            passthrough(self.programs.core, calls)?,
        ];

        Ok(Transaction { fee_payer: self.payer, instructions, budget: RELAY_BUDGET, priority_fee_lamports: 0 })
    }

    /// A relayed cancel that pays the fee and does nothing else.
    pub fn cancel(&self) -> Result<Transaction, &'static str> {
        self.cancel_with(self.programs.ed25519, &[transfer(self.wallet()?, self.payer, self.amount)])
    }
}

pub fn transfer(from: Address, to: Address, lamports: u64) -> Instruction {
    Instruction {
        program: SYSTEM_PROGRAM,
        accounts: vec![writable(from), writable(to)],
        data: [&TRANSFER[..], &lamports.to_le_bytes()].concat(),
    }
}

/// A Passthrough of `calls` that the Vector account signs, in Vector's call encoding.
fn passthrough(core: Address, calls: &[Instruction]) -> Result<Instruction, &'static str> {
    let count = u8::try_from(calls.len()).map_err(|_| "too many calls")?;
    let encoded = calls
        .iter()
        .map(|call| {
            let accounts = u8::try_from(call.accounts.len()).map_err(|_| "too many accounts")?;
            let len = u16::try_from(call.data.len()).map_err(|_| "too much data")?;

            Ok([&[accounts][..], &len.to_le_bytes(), &call.data].concat())
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let call_accounts =
        calls.iter().flat_map(|call| core::iter::once(readonly(call.program)).chain(call.accounts.iter().copied()));

    Ok(Instruction {
        program: core,
        accounts: [readonly(VECTOR), readonly(VECTOR)].into_iter().chain(call_accounts).collect(),
        data: [&[1, 1, 1, count][..], &encoded.concat()].concat(),
    })
}

fn writable(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}

fn readonly(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}
