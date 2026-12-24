use intents_message::{MessageKey, MessageVersion, WireMessage};
use intents_planner::{AccountMeta, Budget, Instruction, Limit, Transaction};
use intents_registry_client::borsh_bytes;
use intents_spec::{AccountRole, Address};
use squads_builder_layout::program::{PROPOSAL_CREATE, VAULT_TRANSACTION_CREATE, VAULT_TRANSACTION_EXECUTE};
use squads_builder_layout::{squads_message, SquadsMessage, SquadsMessageError};

use crate::instructions::{instruction, meta, readonly, writable};
use crate::{approve, proposal_address, transaction_address, vault_address, SYSTEM_PROGRAM};

/// The runtime locks at most 64 accounts in one transaction.
const MAX_ACCOUNTS: usize = 64;

/// The transaction of a vault transaction that is over a limit of a v1 transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoesNotFit {
    pub step: VaultStep,
    pub limit: Limit,
    pub used: usize,
    pub max: usize,
}

/// `vault_transaction_create` holds the message in its data. `vault_transaction_execute` names
/// every account of the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultStep {
    Create,
    Execute,
}

/// A vault transaction that runs `instructions` with the vault as their signer.
pub struct VaultTransaction<'v> {
    pub multisig: &'v Address,
    pub index: u64,
    pub proposer: &'v Address,
    pub instructions: &'v [Instruction],
}

impl VaultTransaction<'_> {
    /// Creates the vault transaction and its proposal. The proposer pays their rent.
    pub fn create(&self) -> Result<Vec<Instruction>, String> {
        let message = vault_message(self.instructions, &vault_address(self.multisig)?)?;

        self.create_encoded(&message.bytes, 0)
    }

    /// `create` for a message that the caller encoded in Squads' compact form, such as one that
    /// loads keys from lookup tables or names `ephemeral_signers` ephemeral signers. `instructions`
    /// is unused.
    pub fn create_encoded(&self, message: &[u8], ephemeral_signers: u8) -> Result<Vec<Instruction>, String> {
        let message = borsh_bytes(message).ok_or("the message is too long")?;
        let args = [&[0u8, ephemeral_signers][..], &message, &[0]].concat();
        let create = instruction(
            &VAULT_TRANSACTION_CREATE,
            &args,
            vec![
                writable(self.multisig),
                writable(&transaction_address(self.multisig, self.index)?),
                meta(self.proposer, AccountRole::ReadonlySigner),
                meta(self.proposer, AccountRole::WritableSigner),
                readonly(&SYSTEM_PROGRAM),
            ],
        );

        let proposal = instruction(
            &PROPOSAL_CREATE,
            &[&self.index.to_le_bytes()[..], &[0]].concat(),
            vec![
                readonly(self.multisig),
                writable(&proposal_address(self.multisig, self.index)?),
                meta(self.proposer, AccountRole::ReadonlySigner),
                meta(self.proposer, AccountRole::WritableSigner),
                readonly(&SYSTEM_PROGRAM),
            ],
        );

        Ok(vec![create, proposal])
    }

    /// The first v1 limit that the proposer's create transaction or execute transaction is over.
    pub fn exceeded_limit(&self) -> Result<Option<DoesNotFit>, String> {
        let message = vault_message(self.instructions, &vault_address(self.multisig)?)?;
        let execute = execute(self.multisig, self.index, self.proposer, message.keys.keys())?;
        let steps = [(VaultStep::Create, self.create()?), (VaultStep::Execute, vec![execute])];

        for (step, instructions) in steps {
            let transaction = Transaction {
                fee_payer: *self.proposer,
                instructions,
                budget: Budget::MAXIMUM,
                priority_fee_lamports: 0,
            };
            let accounts = transaction.accounts().len();

            if accounts > MAX_ACCOUNTS {
                return Ok(Some(DoesNotFit { step, limit: Limit::Accounts, used: accounts, max: MAX_ACCOUNTS }));
            }

            let wire = WireMessage::compile(&transaction, Default::default(), MessageVersion::V1, &[])
                .map_err(|error| error.to_string())?;

            if wire.signed_len() > wire.size_limit() {
                return Ok(Some(DoesNotFit {
                    step,
                    limit: Limit::Bytes,
                    used: wire.signed_len(),
                    max: wire.size_limit(),
                }));
            }
        }

        Ok(None)
    }

    /// Approves the proposal and executes the vault transaction. The proposer must meet the
    /// threshold alone.
    pub fn approve_and_execute(&self) -> Result<Vec<Instruction>, String> {
        let approve = approve(self.multisig, self.index, self.proposer)?;
        let message = vault_message(self.instructions, &vault_address(self.multisig)?)?;

        Ok(vec![approve, execute(self.multisig, self.index, self.proposer, message.keys.keys())?])
    }
}

/// `vault_transaction_execute` by `member` of the transaction at `index`, whose stored message
/// loads no keys from tables and holds `keys`.
pub fn execute(multisig: &Address, index: u64, member: &Address, keys: &[MessageKey]) -> Result<Instruction, String> {
    let fixed = [
        readonly(multisig),
        writable(&proposal_address(multisig, index)?),
        readonly(&transaction_address(multisig, index)?),
        meta(member, AccountRole::ReadonlySigner),
    ];

    Ok(instruction(&VAULT_TRANSACTION_EXECUTE, &[], fixed.into_iter().chain(execute_accounts(keys)).collect()))
}

/// The compact message of a vault transaction. Every signer must be the vault.
fn vault_message(instructions: &[Instruction], vault: &Address) -> Result<SquadsMessage, String> {
    squads_message(instructions, &[*vault], &[]).map_err(|error| {
        match error {
            SquadsMessageError::NotMultisigSigner => "a vault transaction can need only the vault's signature",
            SquadsMessageError::TooManyAccounts => "a vault transaction names more than 255 accounts",
            SquadsMessageError::TooManyInstructions => "a vault transaction holds more than 255 instructions",
            SquadsMessageError::DataTooLong => "the instruction data exceeds 65,535 bytes",
            SquadsMessageError::UnusedTable => "a lookup table loads no key of the vault transaction",
        }
        .to_owned()
    })
}

/// Each message account for `vault_transaction_execute`, with the role that the message gives it.
/// The vault and the ephemeral signers sign by their seeds, so the transaction marks no signer.
fn execute_accounts(keys: &[MessageKey]) -> impl Iterator<Item = AccountMeta> + '_ {
    keys.iter().map(|key| AccountMeta { address: key.address, role: AccountRole::new(key.role.writable(), false) })
}
