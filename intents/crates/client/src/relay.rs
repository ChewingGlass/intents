//! A relayed transaction: a program checks onchain the text that its owner signed, and the fee
//! payer only pays. The bunker's `execute` and the ring program's private instructions are relayed.
//! A relayer's wallet signs one only in the shape that [`Relay::parse`] accepts, which it reads
//! from the transaction itself. A caller's list of instructions to accept unverified never applies
//! to a transaction that calls a relay program, so a service cannot append an instruction that the
//! fee payer then signs.
//!
//! Another key can sign a relay instruction, such as the new mint of a launch. The relayer's wallet
//! never signs for it: the caller that generated the key adds its signature.

use sdp_intents_planner::{AccountMeta, Instruction, Transaction};
use sdp_intents_spec::{AccountRole, Address};

use crate::bunker::BUNKER_PROGRAM;
use crate::ClientError;

/// The programs whose instructions check their owner's signed text onchain.
pub const RELAY_PROGRAMS: [Address; 2] = [BUNKER_PROGRAM, sdp_intents_bunker_text::PRIVATE_EARN_PROGRAM];

/// A transaction of relay instructions alone. [`Relay::parse`] is its one constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    fee_payer: Address,
    co_signers: Vec<Address>,
}

impl Relay {
    /// `None` when no instruction calls a relay program. Otherwise every instruction is a
    /// ComputeBudget instruction or a relay program's. Each key that signs beside the fee payer is a
    /// co-signer. A relay program checks onchain what the rest does.
    pub fn parse(transaction: &Transaction) -> Result<Option<Self>, ClientError> {
        if !transaction.instructions.iter().any(calls_relay_program) {
            return Ok(None);
        }

        if let Some(position) = transaction
            .instructions
            .iter()
            .position(|instruction| !instruction.is_budget() && !calls_relay_program(instruction))
        {
            return Err(ClientError::Relay(format!("instruction {position} calls no relay program")));
        }

        let co_signers = transaction
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter(|meta| signs(meta) && meta.address != transaction.fee_payer)
            .fold(Vec::new(), |mut co_signers, meta| {
                if !co_signers.contains(&meta.address) {
                    co_signers.push(meta.address);
                }

                co_signers
            });

        Ok(Some(Self { fee_payer: transaction.fee_payer, co_signers }))
    }

    /// The one key that a relayer's wallet signs with.
    pub fn fee_payer(&self) -> &Address {
        &self.fee_payer
    }

    /// The keys that sign beside the fee payer. The relayer's wallet never signs for them.
    pub fn co_signers(&self) -> &[Address] {
        &self.co_signers
    }
}

/// The owner's signature of a bunker's text, which the owner's caller approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApprovedText {
    pub owner: Address,
    pub signature: [u8; 64],
}

/// Fails unless the transaction runs the owner's bunker alone: its `open`, and the compact execute
/// of the approved signature. A key that the caller generated then signs only a transaction that
/// runs the owner's intent. In any other transaction, such as one with another bunker's execute, the
/// key could act for someone else.
pub fn runs_only_approved_text(transaction: &Transaction, approved: &ApprovedText) -> Result<(), ClientError> {
    let addresses = crate::bunker::addresses(&approved.owner).map_err(ClientError::Relay)?;
    let names = |instruction: &Instruction, position: usize, address: &Address| {
        instruction.accounts.get(position).is_some_and(|meta| meta.address == *address)
    };
    let opens = |instruction: &Instruction| {
        instruction.data == [&instruction_discriminator("open")[..], &approved.owner.0].concat()
            && names(instruction, 1, &addresses.bunker)
    };
    let executes = |instruction: &Instruction| {
        let compact = ["execute_compact", "execute_compact_with_fee"]
            .iter()
            .any(|name| instruction.data.starts_with(&instruction_discriminator(name)));

        compact
            && names(instruction, 0, &addresses.bunker)
            && names(instruction, 1, &addresses.vault)
            && instruction.data.ends_with(&approved.signature)
    };
    let owned = |instruction: &&Instruction| {
        instruction.is_budget()
            || (instruction.program == BUNKER_PROGRAM && (opens(instruction) || executes(instruction)))
    };
    let executes_once = transaction
        .instructions
        .iter()
        .filter(|instruction| instruction.program == BUNKER_PROGRAM && executes(instruction))
        .count()
        == 1;

    match transaction.instructions.iter().all(|instruction| owned(&instruction)) && executes_once {
        true => Ok(()),
        false => Err(ClientError::Relay("the transaction runs more than the owner's approved text".to_owned())),
    }
}

/// The first 8 bytes of the SHA-256 of `global:<name>`, as Anchor names an instruction.
pub(crate) fn instruction_discriminator(name: &str) -> [u8; 8] {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(format!("global:{name}").as_bytes());
    let [discriminator, ..] = digest.as_chunks::<8>().0 else { return [0; 8] };

    *discriminator
}

fn calls_relay_program(instruction: &Instruction) -> bool {
    RELAY_PROGRAMS.contains(&instruction.program)
}

fn signs(meta: &AccountMeta) -> bool {
    match meta.role {
        AccountRole::ReadonlySigner | AccountRole::WritableSigner => true,
        AccountRole::Readonly | AccountRole::Writable => false,
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::Budget;

    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);

    fn instruction(program: Address, signer: Address) -> Instruction {
        Instruction {
            program,
            accounts: vec![AccountMeta { address: signer, role: AccountRole::WritableSigner }],
            data: vec![],
        }
    }

    fn transaction(instructions: Vec<Instruction>) -> Transaction {
        Transaction { fee_payer: FEE_PAYER, instructions, budget: Budget::MAXIMUM, priority_fee_lamports: 0 }
    }

    #[test]
    fn reads_a_bunker_execute_paid_by_the_fee_payer() {
        let relayed = transaction(vec![instruction(BUNKER_PROGRAM, FEE_PAYER)]);

        assert_eq!(Relay::parse(&relayed).unwrap().map(|relay| *relay.fee_payer()), Some(FEE_PAYER));
    }

    #[test]
    fn a_transaction_that_calls_no_relay_program_is_no_relay() {
        let plain = transaction(vec![instruction(Address([0; 32]), FEE_PAYER)]);

        assert_eq!(Relay::parse(&plain).unwrap(), None);
    }

    /// A service appends a transfer from the fee payer to a relayed transaction (F57).
    #[test]
    fn refuses_an_instruction_beside_a_relay_instruction() {
        let token_program = Address([6; 32]);
        let appended = transaction(vec![instruction(BUNKER_PROGRAM, FEE_PAYER), instruction(token_program, FEE_PAYER)]);

        assert!(Relay::parse(&appended).is_err());
    }

    /// The new mint of a launch signs the bunker's execute. The relayer still signs as the fee payer
    /// alone, so the key is a co-signer.
    #[test]
    fn reads_another_key_of_a_relay_instruction_as_a_co_signer() {
        let execute = Instruction {
            program: BUNKER_PROGRAM,
            accounts: vec![
                AccountMeta { address: FEE_PAYER, role: AccountRole::WritableSigner },
                AccountMeta { address: OTHER, role: AccountRole::WritableSigner },
            ],
            data: vec![],
        };
        let relay = Relay::parse(&transaction(vec![execute])).unwrap().unwrap();

        assert_eq!(*relay.fee_payer(), FEE_PAYER);
        assert_eq!(relay.co_signers(), [OTHER]);
    }
}
