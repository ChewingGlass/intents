//! Signs and sends. Before it signs, the wallet verifies the transaction against its own RPC:
//! every instruction must sit in a segment that the verifier proves, unless the caller lists it as
//! one that it accepts unverified, as an intent with its onchain checks off needs. Such an
//! instruction can use a wallet key only through the development route. The wallet signs only
//! with the keys that the message requires. Each spend from the Privacy Rings pool must sit in a
//! shielded segment, and be exactly an instruction that the wallet built from the statement that
//! the segment's intent requires. The notes are hidden onchain, so the key holder is the one party
//! that can check them.

use serde_json::{json, Value};

use intents_client::message::WireMessage;
use std::collections::HashMap;

use intents_planner::{supplied_instructions, Instruction, ShieldedSpend, VerifiedTransaction, REGISTRY_PROGRAM};
use intents_privacy_rings::pool_program;
use intents_spec::{Address, EXECUTE};

use super::fee::FeeDebit;
use crate::error::WalletError;
use crate::state::SigningPolicy;
use crate::{fingerprint, Wallet};

impl Wallet {
    /// A body of `{ "message": base64, "presigned"?: [...], "unverified"?: [positions],
    /// "intents"?: [base64] }`: checks the transaction, signs with each key that the message requires,
    /// and sends. `unverified` lists the instructions that the caller accepts with no proof, which
    /// must be exactly the ones that no segment proves. `intents` are the plan's whole intents, which
    /// a private intent's message renders from.
    pub fn send(&self, body: &Value) -> Result<Value, WalletError> {
        self.send_request(crate::requests::parse(body)?)
    }

    pub(crate) fn send_request(&self, request: crate::requests::SendRequest) -> Result<Value, WalletError> {
        self.send_with_policy(request, SigningPolicy::Verified)
    }

    pub(crate) fn development_send(&self, request: crate::requests::SendRequest) -> Result<Value, WalletError> {
        self.send_with_policy(request, self.signing_policy)
    }

    fn send_with_policy(
        &self,
        request: crate::requests::SendRequest,
        policy: SigningPolicy,
    ) -> Result<Value, WalletError> {
        let crate::requests::SendRequest {
            message,
            unverified: accepted,
            intents: known,
            labels: book,
            presigned,
            allowed_signers,
        } = request;
        let wire = WireMessage::parse(&message)?;
        let approved = self.check(&wire, &accepted, &known, book.as_ref())?;
        authorized_operation(&approved, policy)?;
        let signing = signing(&approved, |address| self.keys.keypair_of(address).is_some(), policy)?;
        let signers: Vec<_> = signing
            .keys
            .iter()
            .filter(|address| allowed_signers.as_ref().is_none_or(|allowed| allowed.contains(address)))
            .filter_map(|address| self.keys.keypair_of(address))
            .collect();

        approved.fee.check(&self.client, &wire)?;

        let signature = self.client.send_presigned(wire.bytes(), &signers, &presigned)?;
        self.forget(&approved.spent)?;

        Ok(match signing.overridden {
            true => json!({ "signature": signature.to_string(), "override": "unverifiedSigners" }),
            false => json!({ "signature": signature.to_string() }),
        })
    }

    fn check(
        &self,
        wire: &WireMessage,
        accepted: &[usize],
        known: &[Vec<u8>],
        book: Option<&Address>,
    ) -> Result<Approved, WalletError> {
        let known: Vec<&[u8]> = known.iter().map(Vec::as_slice).collect();
        let inspection = self.client.inspect_signing_transaction(wire, &known, book)?;
        let transaction = inspection.transaction();
        let fee = FeeDebit::from_message(wire, transaction)?;
        let verified = inspection.verified();

        let built = self.built.lock().map_err(|_| WalletError::failed("wallet", "the record of spends is poisoned"))?;
        let pool = Address(pool_program().to_bytes());
        let spent =
            review(&Review { verified, instructions: &transaction.instructions, pool, accepted, built: &built })?;

        let unverified_signers = accepted
            .iter()
            .filter_map(|position| transaction.instructions.get(*position))
            .flat_map(|instruction| &instruction.accounts)
            .filter(|meta| meta.role.signer())
            .map(|meta| meta.address)
            .collect();

        let checked = !verified.intents.is_empty();

        Ok(Approved { spent, required: wire.signers(), unverified_signers, checked, fee })
    }

    fn forget(&self, spent: &[Vec<u8>]) -> Result<(), WalletError> {
        let mut built =
            self.built.lock().map_err(|_| WalletError::failed("wallet", "the record of spends is poisoned"))?;
        spent.iter().for_each(|key| {
            built.remove(key);
        });

        Ok(())
    }
}

/// What the review allows. `spent` holds the fingerprints of the spends that the transaction signs,
/// which the wallet forgets once it sends, so that it signs each spend once. The wallet signs with
/// the keys of the message's header alone.
/// `unverified_signers` are the signers that the instructions with no proof name.
struct Approved {
    spent: Vec<Vec<u8>>,
    required: Vec<Address>,
    unverified_signers: Vec<Address>,
    checked: bool,
    fee: FeeDebit,
}

fn authorized_operation(approved: &Approved, policy: SigningPolicy) -> Result<(), WalletError> {
    if !approved.checked && policy == SigningPolicy::Verified {
        return Err(WalletError::refused("noAuthorizedOperation", "the message has no checked operation"));
    }

    Ok(())
}

/// The keys of the wallet that sign, and whether the development override let an unverified
/// instruction name one of them as a signer.
struct Signing {
    keys: Vec<Address>,
    overridden: bool,
}

/// The wallet signs with the held keys of the message's header. An instruction that no segment proves names no held key as a signer, unless
/// the development route allows it.
fn signing(
    approved: &Approved,
    holds: impl Fn(&Address) -> bool,
    policy: SigningPolicy,
) -> Result<Signing, WalletError> {
    let overridden = approved.unverified_signers.iter().any(&holds);

    if overridden && policy == SigningPolicy::Verified {
        return Err(WalletError::refused(
            "unverifiedSigner",
            "an instruction that no segment proves names a key of the wallet as a signer",
        ));
    }

    let keys = approved.required.iter().filter(|address| holds(address)).copied().collect();

    Ok(Signing { keys, overridden })
}

/// What the wallet reviews before it signs.
struct Review<'r> {
    verified: &'r VerifiedTransaction,
    instructions: &'r [Instruction],
    pool: Address,
    accepted: &'r [usize],
    built: &'r HashMap<Vec<u8>, ShieldedSpend>,
}

/// Every instruction is proven, or accepted by the caller, and every pool instruction is a spend
/// that the wallet built from the statement that its segment requires. The registry runs the
/// instructions that a step of `execute` supplies by CPI, so the review reads those too.
fn review(review: &Review<'_>) -> Result<Vec<Vec<u8>>, WalletError> {
    if review.verified.unverified != review.accepted {
        return Err(WalletError::refused(
            "unverified",
            format!(
                "no segment proves instructions {:?}, and the caller accepted {:?}",
                review.verified.unverified, review.accepted
            ),
        ));
    }

    let supplied = supplied_pool_instructions(review)?;

    top_level_pool_instructions(review).chain(supplied).map(|pool| review_spend(review.built, &pool)).collect()
}

fn top_level_pool_instructions<'r>(review: &'r Review<'r>) -> impl Iterator<Item = PoolInstruction<'r>> {
    let required = |position: usize| {
        let holder = review.verified.intents.iter().find(|intent| intent.built.contains(&position));

        holder.and_then(|intent| intent.spend.as_ref())
    };

    review.instructions.iter().enumerate().filter(|(_, instruction)| instruction.program == review.pool).map(
        move |(position, instruction)| PoolInstruction {
            place: Place::TopLevel(position),
            instruction: instruction.clone(),
            required: required(position),
        },
    )
}

/// Where a pool instruction sits: at the top level of the transaction, or among the instructions
/// that a step of an `execute` supplies.
#[derive(Clone, Copy)]
enum Place {
    TopLevel(usize),
    Supplied { execute: usize, step: usize },
}

impl std::fmt::Display for Place {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TopLevel(position) => write!(formatter, "instruction {position}"),
            Self::Supplied { execute, step } => write!(formatter, "step {step} of instruction {execute}"),
        }
    }
}

/// A pool instruction, and the spend that its intent requires. `required` is `None` when no
/// shielded intent holds the instruction.
struct PoolInstruction<'r> {
    place: Place,
    instruction: Instruction,
    required: Option<&'r ShieldedSpend>,
}

/// The pool instructions that each step of each `execute` supplies. `VerifiedTransaction.intents`
/// holds one intent for each step, in the order of the steps.
fn supplied_pool_instructions<'r>(review: &Review<'r>) -> Result<Vec<PoolInstruction<'r>>, WalletError> {
    let executes =
        review.instructions.iter().enumerate().filter(|(_, instruction)| {
            instruction.program == REGISTRY_PROGRAM && instruction.data.starts_with(&EXECUTE)
        });

    let per_execute = executes
        .map(|(execute, instruction)| execute_pool_instructions(review, execute, instruction))
        .collect::<Result<Vec<_>, WalletError>>()?;

    Ok(per_execute.into_iter().flatten().collect())
}

fn execute_pool_instructions<'r>(
    review: &Review<'r>,
    execute: usize,
    instruction: &Instruction,
) -> Result<Vec<PoolInstruction<'r>>, WalletError> {
    let steps = supplied_instructions(instruction).map_err(|error| {
        WalletError::refused("badExecute", format!("instruction {execute} does not decode: {error}"))
    })?;
    let intents: Vec<_> = review.verified.intents.iter().filter(|intent| intent.verify == execute).collect();

    Ok(steps
        .into_iter()
        .enumerate()
        .flat_map(|(step, instructions)| {
            let required = intents.get(step).and_then(|intent| intent.spend.as_ref());

            instructions.into_iter().filter(|instruction| instruction.program == review.pool).map(move |instruction| {
                PoolInstruction { place: Place::Supplied { execute, step }, instruction, required }
            })
        })
        .collect())
}

fn review_spend(built: &HashMap<Vec<u8>, ShieldedSpend>, pool: &PoolInstruction<'_>) -> Result<Vec<u8>, WalletError> {
    let place = pool.place;
    let required = pool.required.ok_or_else(|| {
        WalletError::refused(
            "unverifiedSpend",
            format!("{place} spends from the pool, and no intent of the transaction says what it must do"),
        )
    })?;

    let key = fingerprint(&pool.instruction);
    let recorded = built.get(&key).ok_or_else(|| {
        WalletError::refused("unknownSpend", format!("the wallet did not build the spend at {place}"))
    })?;

    if recorded != required {
        return Err(WalletError::refused(
            "wrongStatement",
            format!("the spend at {place} does not do what its intent requires"),
        ));
    }

    Ok(key)
}

#[cfg(test)]
mod signing_tests {
    use super::*;

    const HELD: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);

    fn approved(unverified_signers: Vec<Address>) -> Approved {
        Approved {
            spent: Vec::new(),
            required: vec![HELD, OTHER],
            unverified_signers,
            checked: true,
            fee: FeeDebit::for_test(HELD),
        }
    }

    #[test]
    fn verified_signing_refuses_a_message_with_no_operation() {
        let empty = Approved { checked: false, ..approved(Vec::new()) };

        assert_eq!(authorized_operation(&empty, SigningPolicy::Verified).unwrap_err().code, "noAuthorizedOperation");
    }

    #[test]
    fn an_unverified_instruction_names_no_held_signer_without_the_override() {
        let holds = |address: &Address| *address == HELD;

        assert!(signing(&approved(vec![HELD]), holds, SigningPolicy::Verified).is_err());

        let overridden = signing(&approved(vec![HELD]), holds, SigningPolicy::Development).unwrap();
        assert!(overridden.overridden);

        let plain = signing(&approved(vec![OTHER]), holds, SigningPolicy::Verified).unwrap();
        assert_eq!((plain.keys, plain.overridden), (vec![HELD], false));
    }
}

#[cfg(test)]
mod tests {
    use intents_planner::{AccountMeta, IndexedInstructionsWriter, ShieldedCircuit, ShieldedNote, VerifiedIntent};
    use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsWriter, StepView};
    use intents_spec::wire::DocumentIdV1;
    use intents_spec::{AccountRole, ShieldedProtocol};

    use super::*;

    const POOL: Address = Address([9; 32]);
    const SPENDER: Address = Address([1; 32]);
    const OTHER_KEY: Address = Address([2; 32]);

    fn spend(amount: u64) -> ShieldedSpend {
        ShieldedSpend {
            protocol: ShieldedProtocol::PrivacyRings,
            circuit: ShieldedCircuit { id: DocumentIdV1::default(), name: "circuit".into(), proving_keys: [7; 32] },
            spender: SPENDER,
            notes: vec![ShieldedNote { owner: OTHER_KEY, asset: Address([0; 32]), amount, data: Vec::new() }],
            deposits: Vec::new(),
            withdrawals: Vec::new(),
        }
    }

    fn pool_instruction(signer: Address) -> Instruction {
        Instruction {
            program: POOL,
            accounts: vec![AccountMeta { address: signer, role: AccountRole::WritableSigner }],
            data: vec![1, 2, 3],
        }
    }

    fn transfer() -> Instruction {
        Instruction { program: Address([0; 32]), accounts: Vec::new(), data: vec![2, 0, 0, 0] }
    }

    /// A registry `execute`, as the planner writes it. Each step supplies its instructions as
    /// `IndexedInstructions` over its recipe accounts, which follow the indexes and the versions.
    fn execute(steps: &[Vec<Instruction>]) -> Instruction {
        let indexes_and_versions = [Address([20; 32]), Address([21; 32]), Address([22; 32]), Address([23; 32])];
        let writers: Vec<IndexedInstructionsWriter> =
            steps.iter().map(|step| IndexedInstructionsWriter::new(Vec::new(), step.iter()).unwrap()).collect();
        let owned_by_step: Vec<(usize, Address)> = writers
            .iter()
            .enumerate()
            .flat_map(|(step, writer)| {
                indexes_and_versions.iter().chain(&writer.addresses).map(move |address| (step, *address))
            })
            .collect();

        let positions = |step: usize| -> Vec<u8> {
            owned_by_step
                .iter()
                .enumerate()
                .filter(|(_, (owner, _))| *owner == step)
                .map(|(position, _)| u8::try_from(position).unwrap())
                .collect()
        };
        let positions: Vec<Vec<u8>> = (0..steps.len()).map(positions).collect();
        let supplied: Vec<&[u8]> = steps
            .iter()
            .zip(&writers)
            .map(|(step, writer)| if step.is_empty() { &[][..] } else { writer.bytes.as_slice() })
            .collect();

        let views = positions.iter().zip(&supplied).map(|(accounts, supplied)| StepView {
            intent: &[],
            outputs: &[],
            bumps: &[],
            builder_bumps: &[],
            rent_cap: 0,
            accounts,
            chain_len: AccountCount::of_len(accounts.len()).unwrap(),
            supplied,
            nested: &NO_NESTED,
        });
        let writer = ExecuteArgsWriter {
            steps: views.collect(),
            expires_at: 0,
            issued_at: 0,
            principal: None,
            relay_fee: None,
            guards: Vec::new(),
            labels: None,
        };

        let fixed = [SPENDER, SPENDER, Address([0; 32])];
        let accounts = fixed.into_iter().chain(owned_by_step.iter().map(|(_, address)| *address));

        Instruction {
            program: REGISTRY_PROGRAM,
            accounts: accounts.map(|address| AccountMeta { address, role: AccountRole::Readonly }).collect(),
            data: writer.instruction_data().unwrap(),
        }
    }

    /// No output intent, no stated build, and no builder program data.
    const NO_NESTED: [u8; 5] = [0; 5];

    /// One verified intent for each of `spends`, each a step of the `execute` at `position`.
    fn verified_steps(
        position: usize,
        spends: Vec<Option<ShieldedSpend>>,
        unverified: Vec<usize>,
    ) -> VerifiedTransaction {
        let segment = position..position.saturating_add(1);
        let intents = spends
            .into_iter()
            .map(|spend| VerifiedIntent { verify: position, built: segment.clone(), segment: segment.clone(), spend })
            .collect();

        VerifiedTransaction { message: String::new(), intents, unverified }
    }

    /// One step at the `execute` of instruction 0.
    fn verified(unverified: Vec<usize>, required: Option<ShieldedSpend>) -> VerifiedTransaction {
        verified_steps(0, vec![required], unverified)
    }

    fn reviewed(
        verified: &VerifiedTransaction,
        instructions: &[Instruction],
        accepted: &[usize],
        built: &HashMap<Vec<u8>, ShieldedSpend>,
    ) -> Result<Vec<Vec<u8>>, String> {
        review(&Review { verified, instructions, pool: POOL, accepted, built }).map_err(|error| error.code.to_owned())
    }

    fn built_with(instruction: &Instruction, spend: ShieldedSpend) -> HashMap<Vec<u8>, ShieldedSpend> {
        HashMap::from([(fingerprint(instruction), spend)])
    }

    /// The transaction of a shielded recipe: the pool instruction is in the step's supplied
    /// instructions, after a transfer that the spend also needs.
    fn shielded(pool: Instruction) -> [Instruction; 1] {
        [execute(&[vec![transfer(), pool]])]
    }

    /// The registry runs the supplied spend by CPI, so the wallet checks it and forgets its notes.
    #[test]
    fn signs_a_spend_inside_execute_that_it_built_from_the_required_statement() {
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        let signed = reviewed(&verified(Vec::new(), Some(spend(5))), &shielded(pool_instruction(SPENDER)), &[], &built);

        assert_eq!(signed, Ok(vec![fingerprint(&pool_instruction(SPENDER))]));
    }

    /// Each step's spend is checked against the intent of that step, not of another step.
    #[test]
    fn checks_each_step_against_its_own_intent() {
        let instructions = [execute(&[Vec::new(), vec![pool_instruction(SPENDER)]])];
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified_steps(0, vec![None, Some(spend(5))], Vec::new()), &instructions, &[], &built),
            Ok(vec![fingerprint(&pool_instruction(SPENDER))])
        );
        assert_eq!(
            reviewed(&verified_steps(0, vec![Some(spend(5)), None], Vec::new()), &instructions, &[], &built),
            Err("unverifiedSpend".to_owned())
        );
    }

    /// A transaction with no pool instruction still passes the verifier, so an instruction that no
    /// segment proves is refused.
    #[test]
    fn refuses_an_instruction_that_no_segment_proves() {
        let instructions = [transfer(), transfer(), transfer(), transfer()];

        let refused = reviewed(&verified(vec![3], None), &instructions, &[], &HashMap::new());

        assert_eq!(refused, Err("unverified".to_owned()));
    }

    #[test]
    fn signs_unverified_instructions_only_when_the_caller_lists_exactly_them() {
        let instructions = [transfer(), transfer(), transfer(), transfer(), transfer()];

        assert_eq!(reviewed(&verified(vec![3, 4], None), &instructions, &[3, 4], &HashMap::new()), Ok(Vec::new()));
        assert_eq!(
            reviewed(&verified(vec![3, 4], None), &instructions, &[3], &HashMap::new()),
            Err("unverified".to_owned())
        );
    }

    #[test]
    fn refuses_a_pool_instruction_outside_a_shielded_step() {
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), None), &shielded(pool_instruction(SPENDER)), &[], &built),
            Err("unverifiedSpend".to_owned())
        );
    }

    /// A built spend that a shielded intent requires is still refused at the top level, where no
    /// step holds it, even when the caller accepts it unverified.
    #[test]
    fn refuses_a_pool_instruction_at_the_top_level() {
        let instructions = [execute(&[vec![transfer()]]), pool_instruction(SPENDER)];
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified(vec![1], Some(spend(5))), &instructions, &[1], &built),
            Err("unverifiedSpend".to_owned())
        );
    }

    /// The same data with another signer is another instruction, such as a deposit from another key.
    #[test]
    fn refuses_a_built_spend_whose_accounts_changed() {
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), Some(spend(5))), &shielded(pool_instruction(OTHER_KEY)), &[], &built),
            Err("unknownSpend".to_owned())
        );
    }

    #[test]
    fn refuses_a_spend_built_from_another_statement() {
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), Some(spend(6))), &shielded(pool_instruction(SPENDER)), &[], &built),
            Err("wrongStatement".to_owned())
        );
    }
}
