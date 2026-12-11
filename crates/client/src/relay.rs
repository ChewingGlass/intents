//! A relayed transaction: a program checks onchain the text that its owner signed, and the fee
//! payer only pays. The bunker's `execute` and the ring program's private instructions are relayed.
//! A relayer's wallet signs one only in the shape that [`Relay::parse`] accepts, which it reads
//! from the transaction itself. A caller's list of instructions to accept unverified never applies
//! to a transaction that calls a relay program, so a service cannot append an instruction that the
//! fee payer then signs.
//!
//! Another key can sign a relay instruction, such as the new mint of a launch. The relayer's wallet
//! never signs for it: the caller that generated the key adds its signature. The fee payer signs or
//! is writable only where the relay program takes a payer, so its key never reaches the intent that
//! the program runs. The programs refuse that onchain too (`sdp-intents-inner-intent`).

use sdp_intents_check_call::relay_payer::{misplaced_fee_payer, shield_depositor, RELAY_SHAPES};
use sdp_intents_message::WireMessage;
use sdp_intents_planner::{AccountMeta, Instruction, Transaction};
use sdp_intents_spec::{AccountRole, Address};

use crate::bunker::{LoneOpen, OwnerSignatureBuf, RelayedSignature, BUNKER_PROGRAM};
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

/// The owner's signature of a bunker's text, which the owner's caller approved, and the vault that
/// runs it. The vault is an address of its bunker, so it names the bunker too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovedText {
    pub owner: Address,
    pub vault: Address,
    pub signature: OwnerSignatureBuf,
}

/// Fails unless `transaction`, which `wire` holds, runs the approved vault alone: the `open` of its
/// bunker for the owner, and the compact execute of the approved signature, or that open alone
/// ([`approved_open`]). A key that the caller generated then signs only a transaction that runs the
/// owner's intent. In any other transaction, such as one with another bunker's execute, the key
/// could act for someone else. An execute that reads its signature from a buffer fails, because its
/// transaction does not hold the signature to compare.
pub fn runs_only_approved_text(
    wire: &WireMessage,
    transaction: &Transaction,
    approved: &ApprovedText,
) -> Result<(), ClientError> {
    if let Some(open) = LoneOpen::parse(transaction).map_err(ClientError::Relay)? {
        return approved_open(wire, transaction, &open, approved);
    }

    let call = crate::bunker::RelayedCall::parse(transaction).map_err(ClientError::Relay)?;
    let owned = call.vault == approved.vault
        && call.signature == RelayedSignature::Args(approved.signature.clone())
        && call.open.is_none_or(|open| open.owner == approved.owner);

    match owned {
        true => Ok(()),
        false => Err(ClientError::Relay("the transaction runs more than the owner's approved text".to_owned())),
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

/// A lone open passes when it is the open that its owner signed (`LoneOpen::signed_by_owner`), of
/// the approved owner and vault, with the approved signature.
fn approved_open(
    wire: &WireMessage,
    transaction: &Transaction,
    open: &LoneOpen<'_>,
    approved: &ApprovedText,
) -> Result<(), ClientError> {
    let refused = |reason: &str| ClientError::Relay(format!("the lone open is refused: {reason}"));
    let opened = open.signed_by_owner(wire, transaction).map_err(|reason| refused(&reason))?;

    if open.open.owner != approved.owner || opened.vault() != approved.vault {
        return Err(refused("it opens another owner's or another vault's bunker"));
    }

    match open.signed.signature.signature.to_buf() == approved.signature {
        true => Ok(()),
        false => Err(refused("its signature is not the approved one")),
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
    use sdp_intents_planner::Budget;

    use sdp_intents_registry_client::instruction_discriminator;

    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);
    const BUNKER: Address = Address([3; 32]);

    fn meta(address: Address, role: AccountRole) -> AccountMeta {
        AccountMeta { address, role }
    }

    fn instruction(program: Address, signer: Address) -> Instruction {
        Instruction { program, accounts: vec![meta(signer, AccountRole::WritableSigner)], data: vec![] }
    }

    /// A bunker execute with no relay fee, whose check names `check` from its fee payer on, after
    /// the six fixed accounts.
    fn execute(check: &[AccountMeta]) -> Instruction {
        let fixed = [BUNKER, OTHER, OTHER, BUNKER_PROGRAM, BUNKER_PROGRAM, OTHER]
            .map(|address| meta(address, AccountRole::Readonly));

        Instruction {
            program: BUNKER_PROGRAM,
            accounts: fixed.into_iter().chain(check.iter().cloned()).collect(),
            data: [&instruction_discriminator("execute")[..], &[0]].concat(),
        }
    }

    fn transaction(instructions: Vec<Instruction>) -> Transaction {
        Transaction { fee_payer: FEE_PAYER, instructions, budget: Budget::MAXIMUM, priority_fee_lamports: 0 }
    }

    #[test]
    fn reads_a_bunker_execute_paid_by_the_fee_payer() {
        let relayed = transaction(vec![execute(&[meta(FEE_PAYER, AccountRole::WritableSigner)])]);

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
        let check = [meta(FEE_PAYER, AccountRole::WritableSigner)];
        let appended = transaction(vec![execute(&check), instruction(token_program, FEE_PAYER)]);

        assert!(Relay::parse(&appended).is_err());
    }

    /// The new mint of a launch signs the bunker's execute. The relayer still signs as the fee payer
    /// alone, so the key is a co-signer.
    #[test]
    fn reads_another_key_of_a_relay_instruction_as_a_co_signer() {
        let check = [meta(FEE_PAYER, AccountRole::WritableSigner), meta(OTHER, AccountRole::WritableSigner)];
        let relay = Relay::parse(&transaction(vec![execute(&check)])).unwrap().unwrap();

        assert_eq!(*relay.fee_payer(), FEE_PAYER);
        assert_eq!(relay.co_signers(), [OTHER]);
    }

    /// The relayer pays only where the program takes a payer. An intent that names it as the rent
    /// payer, as a signer input such as a transfer's source, or as an account that it writes, is
    /// refused, and so is an instruction of a relay program that takes no payer.
    #[test]
    fn refuses_the_fee_payer_where_the_program_takes_no_payer() {
        let paying = meta(FEE_PAYER, AccountRole::WritableSigner);
        let shapes = [
            ("the check's rent payer", execute(&[paying, paying])),
            ("a transfer's source", execute(&[paying, meta(OTHER, AccountRole::Writable), paying])),
            ("a written account", execute(&[paying, meta(FEE_PAYER, AccountRole::Writable)])),
            (
                "another instruction",
                Instruction { data: instruction_discriminator("configure").to_vec(), ..execute(&[paying]) },
            ),
        ];

        for (shape, relayed) in shapes {
            assert!(Relay::parse(&transaction(vec![relayed])).is_err(), "{shape}");
        }
    }

    /// The fee payer pays an ML-DSA-44 key's three `register_key` calls, and writes and closes its
    /// own signature buffer.
    #[test]
    fn reads_a_key_registration_and_a_signature_buffer_paid_by_the_fee_payer() {
        let registration =
            crate::bunker::register_key_transaction::<crate::bunker::MlDsa44>(FEE_PAYER, &[9; 1_312]).unwrap();
        let signature = crate::bunker::OwnerSignature::new(1, &[7; 2_420]);
        let write = crate::bunker::signature_buffer_transaction(&FEE_PAYER, &BUNKER, signature).unwrap();
        let close = transaction(vec![crate::bunker::close_signature_buffer(&FEE_PAYER, &BUNKER).unwrap()]);

        for relayed in [registration, write, close] {
            assert_eq!(Relay::parse(&relayed).unwrap().map(|relay| relay.co_signers().len()), Some(0));
        }
    }

    /// A relayer pays for the canonical open of the approved owner, which the owner signed. The
    /// open with another create key, of another owner, beside another instruction, or with the
    /// owner's signature of another text is refused.
    mod lone_open {
        use solana_keypair::Keypair;
        use solana_signer::Signer as _;

        use crate::bunker::{
            open_text, open_transaction, BunkerAddresses, BunkerOpen, OwnerKind, SignedOpen, TextSignature,
        };
        use crate::message::MessageVersion;

        use super::*;

        struct Owner {
            keypair: Keypair,
            create_key: Address,
        }

        impl Owner {
            fn new() -> Self {
                Self { keypair: Keypair::new(), create_key: Address(Keypair::new().pubkey().to_bytes()) }
            }

            fn address(&self) -> Address {
                Address(self.keypair.pubkey().to_bytes())
            }

            /// The owner's signature of the devnet open text of the bunker of `create_key`.
            fn signs_open(&self, create_key: &Address) -> [u8; 64] {
                let text = open_text(create_key, "devnet").unwrap();

                self.keypair.sign_message(text.as_bytes()).into()
            }

            fn approved(&self, signature: &[u8; 64]) -> ApprovedText {
                ApprovedText {
                    owner: self.address(),
                    vault: BunkerAddresses::opened_by(&self.create_key).unwrap().vault(),
                    signature: OwnerSignatureBuf::new(0, signature.to_vec()),
                }
            }
        }

        /// The canonical open of `owner` for the bunker of `create_key`, with `signature` and the
        /// instructions of `extra` after it.
        fn opened(owner: Address, create_key: Address, signature: &[u8; 64], extra: &[Instruction]) -> Transaction {
            let signed = SignedOpen { kind: OwnerKind::Ed25519, signature: TextSignature::ed25519_text(signature) };
            let mut transaction = open_transaction(FEE_PAYER, &BunkerOpen { create_key, owner, signed }).unwrap();
            transaction.instructions.extend_from_slice(extra);

            transaction
        }

        fn checked(transaction: &Transaction, approved: &ApprovedText) -> Result<(), ClientError> {
            let wire = WireMessage::compile(transaction, Default::default(), MessageVersion::V1, &[]).unwrap();

            runs_only_approved_text(&wire, &wire.decode(&[]).unwrap(), approved)
        }

        #[test]
        fn the_canonical_open_of_the_approved_owner_passes() {
            let owner = Owner::new();
            let signature = owner.signs_open(&owner.create_key);
            let transaction = opened(owner.address(), owner.create_key, &signature, &[]);

            assert!(Relay::parse(&transaction).unwrap().is_some_and(|relay| relay.co_signers() == [owner.create_key]));
            assert!(checked(&transaction, &owner.approved(&signature)).is_ok());
        }

        #[test]
        fn an_open_of_another_create_key_owner_or_shape_is_refused() {
            let owner = Owner::new();
            let signature = owner.signs_open(&owner.create_key);
            let approved = owner.approved(&signature);

            let other_key = Address(Keypair::new().pubkey().to_bytes());
            let keyed = owner.signs_open(&other_key);
            let another_key = opened(owner.address(), other_key, &keyed, &[]);
            assert!(checked(&another_key, &owner.approved(&keyed)).is_err());

            let another_owner = opened(Address(Keypair::new().pubkey().to_bytes()), owner.create_key, &signature, &[]);
            assert!(checked(&another_owner, &approved).is_err());

            let extra = instruction(Address([9; 32]), OTHER);
            assert!(checked(&opened(owner.address(), owner.create_key, &signature, &[extra]), &approved).is_err());
        }

        #[test]
        fn an_open_whose_signature_signs_another_text_is_refused() {
            let owner = Owner::new();
            let other_text = owner.keypair.sign_message(b"open another bunker").into();
            let transaction = opened(owner.address(), owner.create_key, &other_text, &[]);

            let refused = checked(&transaction, &owner.approved(&other_text)).unwrap_err();
            assert!(refused.to_string().contains("does not sign the open text"), "{refused}");

            let signature = owner.signs_open(&owner.create_key);
            let unapproved = opened(owner.address(), owner.create_key, &signature, &[]);
            assert!(checked(&unapproved, &owner.approved(&other_text)).is_err());
        }
    }

    /// A ring shield that only its depositor co-signs passes. Another co-signer, a depositor that
    /// does not sign, and a co-signed instruction that is no shield fail.
    mod shield {
        use sdp_intents_check_call::relay_payer::{PRIVATE_EARN, SHIELD_PRIVATE_DECLARED};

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
