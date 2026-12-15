//! A relayed transaction: a program checks onchain the text that its owner signed, and the fee
//! payer only pays. The ring program's private instructions are relayed.
//! A relayer's wallet signs one only in the shape that [`Relay::parse`] accepts, which it reads
//! from the transaction itself. A caller's list of instructions to accept unverified never applies
//! to a transaction that calls a relay program, so a service cannot append an instruction that the
//! fee payer then signs.
//!
//! Another key can sign a relay instruction, such as the depositor of a shield. The relayer's wallet
//! never signs for it: the caller that owns the key adds its signature. The fee payer signs or
//! is writable only where the relay program takes a payer, so its key never reaches the intent that
//! the program runs. The programs refuse that onchain too (`intents-inner-intent`).
//!
//! A Vector intent that creates an account, such as the mint of a launch, needs the signature of a
//! key that the caller generated. That key signs only the transaction whose owner text the caller
//! approved ([`runs_only_approved_text`]).

use intents_check_call::relay_payer::{misplaced_fee_payer, shield_depositor, PRIVATE_EARN, RELAY_SHAPES};
use intents_check_call::vector::{HeldSignature, ReviewedVector, SignedVector};
use intents_message::WireMessage;
use intents_planner::{AccountMeta, Instruction, Transaction};
use intents_spec::{AccountRole, Address};

use crate::ClientError;

/// The programs whose instructions check their owner's signed text onchain.
pub const RELAY_PROGRAMS: [Address; 1] = [PRIVATE_EARN];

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

        if let Some((position, at)) = transaction.instructions.iter().enumerate().find_map(|(position, instruction)| {
            let relayed = calls_relay_program(instruction);

            relayed.then(|| misplaced_fee_payer(instruction, &transaction.fee_payer)).flatten().map(|at| (position, at))
        }) {
            return Err(ClientError::Relay(format!(
                "instruction {position} names the fee payer as a signer or writable at account {at}, where its \
                 program takes no payer"
            )));
        }

        if !supported_operation(transaction) {
            return Err(ClientError::Relay("the message is not a supported relay operation".to_owned()));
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

/// Fails unless the transaction is one ring `shield_private` whose only co-signer is its depositor.
/// The depositor signs the whole message itself and the ring program checks the proof onchain, so
/// the relayer's key only pays the fee. The relay checks refuse that key as the depositor.
pub fn runs_only_shield(transaction: &Transaction) -> Result<(), ClientError> {
    let refused = || ClientError::Relay("the co-signed relay is no ring shield of its depositor".to_owned());
    let instructions: Vec<&Instruction> =
        transaction.instructions.iter().filter(|instruction| !instruction.is_budget()).collect();
    let [shield] = instructions.as_slice() else { return Err(refused()) };
    let depositor = shield_depositor(shield).ok_or_else(refused)?;
    let co_signers: Vec<Address> =
        transaction.signers().into_iter().filter(|signer| *signer != transaction.fee_payer).collect();

    match co_signers == [depositor] {
        true => Ok(()),
        false => Err(refused()),
    }
}

/// The owner's approval of a Vector text: the reviewed form of the unsigned transaction that
/// `prepare` answered, and the owner's signature of the text that the review rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovedText {
    reviewed: ReviewedVector,
    signature: Vec<u8>,
}

impl ApprovedText {
    /// `reviewed` is the unsigned message whose text the caller reviewed and the owner signed.
    pub fn new(reviewed: &WireMessage, signature: Vec<u8>) -> Result<Self, ClientError> {
        let unsigned = reviewed.decode(&[])?;
        let reviewed = ReviewedVector::of_unsigned(&unsigned).map_err(|error| ClientError::Relay(error.to_string()))?;

        Ok(Self { reviewed, signature })
    }
}

/// Fails unless `transaction`, which `wire` holds, is the approved transaction with the owner's
/// signature where `held` says that its `Verify` reads it. A key that the caller generated then signs
/// only the operation that the owner's text names. In any other transaction, such as one with another
/// instruction, the key could act for someone else. The header lists no signer that no instruction names.
pub fn runs_only_approved_text(
    wire: &WireMessage,
    transaction: &Transaction,
    approved: &ApprovedText,
    held: &HeldSignature,
) -> Result<(), ClientError> {
    let refused = |reason: &str| ClientError::Relay(format!("the transaction is not the approved one: {reason}"));
    let signers = transaction.signers();
    let listed = wire.signers();
    if listed.len() != signers.len() || !listed.iter().all(|address| signers.contains(address)) {
        return Err(refused("its header lists another signer set"));
    }

    let signed = SignedVector::split(transaction, held).map_err(|error| refused(&error.to_string()))?;
    if signed.signature != approved.signature {
        return Err(refused("it holds another owner signature"));
    }

    match signed.reviewed == approved.reviewed {
        true => Ok(()),
        false => Err(refused("it differs from the reviewed transaction")),
    }
}

fn supported_operation(transaction: &Transaction) -> bool {
    let operations: Vec<&Instruction> =
        transaction.instructions.iter().filter(|instruction| !instruction.is_budget()).collect();

    RELAY_SHAPES.iter().any(|shape| shape.admits(&operations))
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
    use intents_planner::Budget;

    use intents_registry_client::instruction_discriminator;

    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);

    fn meta(address: Address, role: AccountRole) -> AccountMeta {
        AccountMeta { address, role }
    }

    fn instruction(program: Address, signer: Address) -> Instruction {
        Instruction { program, accounts: vec![meta(signer, AccountRole::WritableSigner)], data: vec![] }
    }

    /// A ring `register` whose accounts after the payer are `rest`.
    fn register(rest: &[AccountMeta]) -> Instruction {
        let payer = meta(FEE_PAYER, AccountRole::WritableSigner);

        Instruction {
            program: PRIVATE_EARN,
            accounts: [payer].into_iter().chain(rest.iter().cloned()).collect(),
            data: instruction_discriminator("register").to_vec(),
        }
    }

    fn transaction(instructions: Vec<Instruction>) -> Transaction {
        Transaction { fee_payer: FEE_PAYER, instructions, budget: Budget::MAXIMUM, priority_fee_lamports: 0 }
    }

    #[test]
    fn reads_a_ring_instruction_paid_by_the_fee_payer() {
        let relayed = transaction(vec![register(&[])]);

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
        let appended = transaction(vec![register(&[]), instruction(token_program, FEE_PAYER)]);

        assert!(Relay::parse(&appended).is_err());
    }

    /// The relayer still signs as the fee payer alone, so another key of a relay instruction is a
    /// co-signer.
    #[test]
    fn reads_another_key_of_a_relay_instruction_as_a_co_signer() {
        let relay =
            Relay::parse(&transaction(vec![register(&[meta(OTHER, AccountRole::WritableSigner)])])).unwrap().unwrap();

        assert_eq!(*relay.fee_payer(), FEE_PAYER);
        assert_eq!(relay.co_signers(), [OTHER]);
    }

    /// The relayer pays only where the program takes a payer. An intent that names it as a signer or
    /// as an account that it writes is refused, and so is an instruction of a relay program that
    /// takes no payer.
    #[test]
    fn refuses_the_fee_payer_where_the_program_takes_no_payer() {
        let paying = meta(FEE_PAYER, AccountRole::WritableSigner);
        let shapes = [
            ("a signer", register(&[paying])),
            ("a written account", register(&[meta(FEE_PAYER, AccountRole::Writable)])),
            (
                "another instruction",
                Instruction { data: instruction_discriminator("init_users").to_vec(), ..register(&[]) },
            ),
        ];

        for (shape, relayed) in shapes {
            assert!(Relay::parse(&transaction(vec![relayed])).is_err(), "{shape}");
        }
    }

    /// A ring shield that only its depositor co-signs passes. Another co-signer, a depositor that
    /// does not sign, and a co-signed instruction that is no shield fail.
    mod shield {
        use intents_check_call::relay_payer::{PRIVATE_EARN, SHIELD_PRIVATE_DECLARED};

        use super::*;

        const DEPOSITOR: Address = Address([7; 32]);

        fn shield(name: &str, signers: &[Address]) -> Transaction {
            let accounts = (0..SHIELD_PRIVATE_DECLARED + 5).map(|at| match at == SHIELD_PRIVATE_DECLARED + 2 {
                true => meta(DEPOSITOR, AccountRole::WritableSigner),
                false => meta(Address([1; 32]), AccountRole::Writable),
            });
            let pool_payer = meta(FEE_PAYER, AccountRole::WritableSigner);
            let mut accounts: Vec<AccountMeta> = accounts.collect();
            accounts[SHIELD_PRIVATE_DECLARED] = pool_payer;
            for (at, signer) in signers.iter().enumerate() {
                accounts[at] = meta(*signer, AccountRole::ReadonlySigner);
            }
            let data = [&instruction_discriminator(name)[..], &[0; 8]].concat();

            Transaction {
                fee_payer: FEE_PAYER,
                instructions: vec![Instruction { program: PRIVATE_EARN, accounts, data }],
                budget: Budget::MAXIMUM,
                priority_fee_lamports: 0,
            }
        }

        #[test]
        fn only_the_depositor_co_signs_a_shield() {
            assert!(runs_only_shield(&shield("shield_private", &[])).is_ok());
            assert!(runs_only_shield(&shield("shield_private", &[OTHER])).is_err());
            assert!(runs_only_shield(&shield("transfer_private", &[])).is_err());
        }
    }
}
