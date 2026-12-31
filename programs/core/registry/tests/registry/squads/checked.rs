//! A proposal stores one instruction, the registry's `execute` of the intent (`DESIGN.md`, 4.7.1).
//! Squads calls it whenever it executes the transaction, through intents or not, so `execute` builds
//! and checks the intent then.

use anchor_v2_testing::{Keypair, Signer};
use intents_engine::MessageInstruction;
use intents_message::MessageKey;
use intents_spec::{AccountRole, Address as SpecAddress, Versioned};
use intents_squads::{VaultTransaction, ALL_PERMISSIONS};
use registry::RegistryError;
use squads_builder_layout::squads_message;

use super::*;
use crate::svm::send_plan;

/// A member proposes the transfer of 1 SOL at the next index, and the stored message that the
/// proposal holds.
pub(super) fn proposed(setup: &mut Setup, member: &Keypair) -> Result<Compact, Failure> {
    let plan = propose_plan(setup, &member.pubkey())?;
    send_plan(&mut setup.svm, &plan, &[member])?;

    Compact::of_plan(&plan)
}

/// The proposer stores `message` at `index`, with an active proposal.
pub(super) fn store(setup: &mut Setup, index: u64, message: &Compact) -> Result<(), Failure> {
    let multisig = spec_address(&setup.multisig);
    let proposer = spec_address(&setup.proposer.pubkey());
    let stored = VaultTransaction { multisig: &multisig, index, proposer: &proposer, instructions: &[] };
    let encoded = message.encode(&message.signers())?;
    let instructions = stored.create_encoded(&encoded, 0).map_err(failure)?;
    let signer = setup.proposer.insecure_clone();

    send(&mut setup.svm, &signer, &instructions, &[&signer])
}

/// [`store`], and the proposer approves it.
pub(super) fn store_and_approve(setup: &mut Setup, index: u64, message: &Compact) -> Result<(), Failure> {
    store(setup, index, message)?;
    let proposer = setup.proposer.insecure_clone();
    let approve = squads::approve(&spec_address(&setup.multisig), index, &spec_address(&proposer.pubkey()));

    send(&mut setup.svm, &proposer, &[approve.map_err(failure)?], &[&proposer])
}

/// Executes the transaction at `index` directly through Squads, with no intent.
pub(super) fn execute_directly(
    setup: &mut Setup,
    index: u64,
    message: &Compact,
    member: &Keypair,
) -> Result<(), Failure> {
    let keys = message.keys_for(&message.signers())?;
    let execute = squads::execute(&spec_address(&setup.multisig), index, &spec_address(&member.pubkey()), &keys)
        .map_err(failure)?;

    send(&mut setup.svm, member, &[execute], &[member])
}

/// The outputs of the `multisig.storedIntent` read.
pub(super) struct StoredRead {
    /// The stored intent with its version accounts first.
    pub(super) intent: Vec<u8>,
    /// The instruction data of the stored `execute` with its version accounts first.
    pub(super) execute: Vec<u8>,
}

/// The read of the transaction at `index`, which loads the keys of each lookup table that the
/// message names. `None` when the read refuses the message as unchecked.
pub(super) fn stored_read(setup: &Setup, index: u64) -> Result<Option<StoredRead>, Failure> {
    let definitions = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/solana.org/compiled");
    let definition = |path: &str| {
        std::fs::read_to_string(format!("{definitions}/{path}.json")).map_err(|error| failure(error.to_string()))
    };
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/multisig.storedIntent@^3",
             "implementation": "solana.org/squads.v4.storedIntent@^4",
             "inputs": {{ "multisig": "{}", "transactionIndex": "{index}" }} }}"#,
        setup.multisig,
    );
    let interface = definition("interfaces/multisig/storedIntent")?;
    let implementation = definition("implementations/squads/v4/storedIntent")?;
    let documents = intents_program_testing::Documents::compile(
        &[&interface],
        &[&implementation],
        &intent,
        &setup.proposer.pubkey(),
    )
    .map_err(failure)?;

    let outputs = match intents_program_testing::read(&setup.svm, &documents) {
        Ok(read) => read.result.outputs,
        Err(refused) if refused.contains("unchecked") => return Ok(None),
        Err(refused) => return Err(failure(refused)),
    };
    let short = || failure("the read's outputs end too soon".to_owned());
    let (intent, rest) = borsh_vec(&outputs).ok_or_else(short)?;
    let (execute, _) = borsh_vec(rest).ok_or_else(short)?;

    Ok(Some(StoredRead { intent: intent.to_vec(), execute: execute.to_vec() }))
}

/// A borsh `Vec<u8>` from the front of `bytes`, and the bytes after it.
pub(super) fn borsh_vec(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;

    rest.split_at_checked(usize::try_from(u32::from_le_bytes(*len)).ok()?)
}

/// A borsh `Vec<Vec<u8>>` from the front of `bytes`.
pub(super) fn borsh_vecs(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    let (count, mut rest) = bytes.split_first_chunk::<4>()?;

    (0..u32::from_le_bytes(*count))
        .map(|_| {
            let (item, after) = borsh_vec(rest)?;
            rest = after;

            Some(item.to_vec())
        })
        .collect()
}

/// The stored `execute` of the transaction at `index`.
fn stored(setup: &Setup, index: u64) -> Result<StoredRead, Failure> {
    stored_read(setup, index)?.ok_or_else(|| failure("the transaction stores no `execute`".to_owned()))
}

/// The intent that the stored transaction at `index` holds, without its version accounts.
pub(super) fn stored_intent(setup: &Setup, index: u64) -> Result<Vec<u8>, Failure> {
    let stored = stored(setup, index)?;

    Ok(versioned(&stored.intent)?.bytes.to_vec())
}

/// The `execute` that the transaction at `index` stores, with its version accounts first, as a
/// vote's planner takes it.
pub(super) fn stored_execute(setup: &Setup, index: u64) -> Result<Vec<u8>, Failure> {
    Ok(stored(setup, index)?.execute)
}

/// The instruction data of the `execute` that the transaction at `index` stores.
pub(super) fn stored_data(setup: &Setup, index: u64) -> Result<Vec<u8>, Failure> {
    Ok(versioned(&stored_execute(setup, index)?)?.bytes.to_vec())
}

pub(super) fn versioned(value: &[u8]) -> Result<Versioned<'_>, Failure> {
    Versioned::parse(value).map_err(|error| failure(format!("{error:?}")))
}

/// The registry and the Squads builder both number their errors from 6000, so a test names the
/// program whose error it expects. The failure's text holds the program logs.
pub(super) fn failed_in(failed: &Failure, program: &Address) -> bool {
    failed.to_string().contains(&format!("Program {program} failed"))
}

/// The proposal of `transfer` at the next index, which the member approves.
pub(super) fn proposed_and_approved(
    setup: &mut Setup,
    member: &Keypair,
    transfer: Transfer,
    options: &ProposalOptions,
) -> Result<Compact, Failure> {
    let plan = propose_transfer(setup, &member.pubkey(), transfer, options)?;
    send_plan(&mut setup.svm, &plan, &[member])?;
    let vote = vote_plan(setup, Vote::Approve, NEXT_INDEX, &member.pubkey())?;
    send_plan(&mut setup.svm, &vote, &[member])?;

    Compact::of_plan(&plan)
}

#[test]
fn a_vote_says_that_the_registry_checks_a_proposed_transaction_when_it_runs() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let message = proposed(&mut setup, &member).unwrap();

    let transfer = stated_transfer(&setup, Transfer::Static, SOL).unwrap();
    assert_eq!(stored_intent(&setup, NEXT_INDEX).unwrap(), transfer.intent);
    assert_eq!(stored_data(&setup, NEXT_INDEX).unwrap(), message.execute_data().unwrap());
    let stored = stored_read(&setup, NEXT_INDEX).unwrap().unwrap();
    assert_eq!(versioned(&stored.intent).unwrap().versions, versioned(&stored.execute).unwrap().versions);
    let implementation = *intents_spec::Implementation::parse(&transfer.implementation).unwrap().id();
    let implementation = intents_engine::version_address(DocumentKind::Implementation, &implementation);
    assert_eq!(Some(versioned(&stored.execute).unwrap().versions.implementation), implementation);

    let vote = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    assert!(vote.message.contains(&setup.transfer_block()), "{}", vote.message);
}

/// Squads calls `execute` when a member executes from any client.
#[test]
fn squads_runs_the_stored_execute_when_a_member_executes_directly() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let message = proposed_and_approved(&mut setup, &member, Transfer::Static, &ProposalOptions::default()).unwrap();

    execute_directly(&mut setup, NEXT_INDEX, &message, &member).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The pause authority pauses the stored transfer's implementation after the proposal and the
/// approval. `execute` reads the transfer's index accounts when Squads calls it, so the execution
/// fails, and it runs once the implementation is unpaused.
#[test]
fn a_definition_paused_after_the_proposal_stops_its_execution() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let message = proposed_and_approved(&mut setup, &member, Transfer::Static, &ProposalOptions::default()).unwrap();

    let pauser = crate::svm::pause_authority();
    let index = setup.organization.index(DocumentKind::Implementation, Transfer::Static.name());
    let pause = crate::client::set_definition_paused(&pauser.pubkey(), &index, true);
    crate::svm::send(&mut setup.svm, &[pause], &[&pauser]).unwrap();

    let refused = execute_directly(&mut setup, NEXT_INDEX, &message, &member).unwrap_err();
    assert!(refused.is(RegistryError::DefinitionPaused), "{refused}");
    assert_eq!(lamports(&setup.svm, &setup.to), 0);

    let pause_admin = crate::svm::pause_admin();
    let unpause = crate::client::set_definition_paused(&pause_admin.pubkey(), &index, false);
    crate::svm::send(&mut setup.svm, &[unpause], &[&pause_admin]).unwrap();
    execute_directly(&mut setup, NEXT_INDEX, &message, &member).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The stored intent states a transfer of 1 SOL, and its implementation sends 2 SOL. The declared
/// outflow is 1 SOL, so `execute` fails, from any client.
#[test]
fn the_stored_execute_refuses_an_intent_that_moves_more_than_its_outflow() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let message = proposed_and_approved(&mut setup, &member, Transfer::Overdrawn, &ProposalOptions::default()).unwrap();

    let refused = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey());
    assert!(refused.is_err_and(|failed| failed.error.contains("Violated")));

    let failed = execute_directly(&mut setup, NEXT_INDEX, &message, &member).unwrap_err();
    assert!(failed.is(RegistryError::PostconditionFailed) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.to), 0);
}

/// The proposer's expiry: the proposal and both votes name it. Once it passes, both votes refuse the
/// transaction and the stored `execute` refuses to run.
#[test]
fn the_stored_execute_refuses_to_run_after_the_proposers_expiry() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let now = u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).unwrap();
    let expires_at = now + 3_600;
    let expiry = format!(", expiry {expires_at}{}", setup.transfer_block());

    let options = ProposalOptions { expires_at: Some(expires_at), ..ProposalOptions::default() };
    let plan = propose_transfer(&setup, &member.pubkey(), Transfer::Static, &options).unwrap();
    assert!(plan.message.contains(&expiry), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    let message = Compact::of_plan(&plan).unwrap();

    let vote = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    assert!(vote.message.contains(&expiry), "{}", vote.message);
    send_plan(&mut setup.svm, &vote, &[&member]).unwrap();
    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    assert!(execute.message.contains(&expiry), "{}", execute.message);

    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = i64::try_from(expires_at + 1).unwrap();
    setup.svm.set_sysvar(&clock);

    let refused = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("expired"), "{refused}");

    let failed = execute_directly(&mut setup, NEXT_INDEX, &message, &member).unwrap_err();
    assert!(failed.is(RegistryError::IntentExpired) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.to), 0);
}

#[test]
fn the_builder_refuses_an_expiry_that_has_passed() {
    let (setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let now = u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).unwrap();

    let options = ProposalOptions { expires_at: Some(now), ..ProposalOptions::default() };
    let refused = propose_transfer(&setup, &member.pubkey(), Transfer::Static, &options).unwrap_err();
    assert!(refused.to_string().contains("expired"), "{refused}");
}

/// Nothing builds an endpoint's instructions again when the transaction runs, so the planner refuses
/// the proposal.
#[test]
fn a_proposal_of_a_remote_recipe_is_refused() {
    let (setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();

    let refused = propose_plan_of(&setup, &member.pubkey(), Transfer::Remote).unwrap_err();
    assert!(refused.to_string().contains("StatedRecipe"), "{refused}");
}

/// A vault transaction's message in Squads' compact form, as `vault_transaction_create` takes it.
#[derive(Clone)]
pub(super) struct Compact {
    pub(super) keys: Vec<MessageKey>,
    pub(super) instructions: Vec<CompactInstruction>,
}

#[derive(Clone)]
pub(super) struct CompactInstruction {
    pub(super) program: u8,
    pub(super) accounts: Vec<u8>,
    pub(super) data: Vec<u8>,
}

impl Compact {
    /// The message that the proposal's `vault_transaction_create` holds: the vault index, the
    /// ephemeral signers, the message's length, then the message.
    pub(super) fn of_plan(plan: &Plan) -> Result<Self, Failure> {
        Self::parse(Self::stored_bytes(plan)?).ok_or_else(|| failure("the stored message does not parse".to_owned()))
    }

    /// The message that holds only `instruction`.
    pub(super) fn of_instruction(instruction: &Instruction) -> Option<Self> {
        let program = MessageKey { address: instruction.program, role: AccountRole::Readonly };
        let named =
            instruction.accounts.iter().map(|account| MessageKey { address: account.address, role: account.role });
        let keys = named.chain([program]).fold(Vec::new(), |mut keys: Vec<MessageKey>, key| {
            if keys.iter().all(|known| known.address != key.address) {
                keys.push(key);
            }

            keys
        });
        let index = |address: &SpecAddress| {
            keys.iter().position(|key| key.address == *address).and_then(|at| u8::try_from(at).ok())
        };
        let accounts = instruction.accounts.iter().map(|account| index(&account.address)).collect::<Option<_>>()?;
        let program = index(&instruction.program)?;
        let instructions = vec![CompactInstruction { program, accounts, data: instruction.data.clone() }];

        Some(Self { keys, instructions })
    }

    /// The bytes of the message, which can load keys from tables.
    pub(super) fn stored_bytes(plan: &Plan) -> Result<&[u8], Failure> {
        let create = intents_registry_client::instruction_discriminator("vault_transaction_create");
        let data = plan
            .intents
            .iter()
            .flat_map(|intent| &intent.built)
            .find(|instruction| instruction.data.starts_with(&create))
            .map(|instruction| &instruction.data)
            .ok_or_else(|| failure("the proposal creates no vault transaction".to_owned()))?;
        // The create ends with an absent memo.
        let message = data.get(8 + 2 + 4..).and_then(|rest| rest.split_last()).map(|(_, message)| message);
        message.ok_or_else(|| failure("short create".to_owned()))
    }

    /// The static keys of the message, which loads no keys from tables.
    pub(super) fn keys(&self) -> &[MessageKey] {
        &self.keys
    }

    /// The keys that sign, which are only the vault in an honest message.
    pub(super) fn signers(&self) -> Vec<SpecAddress> {
        self.keys.iter().filter(|key| key.role.signer()).map(|key| key.address).collect()
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let [signers, writable_signers, writable_non_signers, count, rest @ ..] = bytes else { return None };
        let (keys, mut rest) = rest.split_at_checked(usize::from(*count) * 32)?;
        let keys = keys
            .as_chunks::<32>()
            .0
            .iter()
            .enumerate()
            .map(|(index, address)| {
                let signer = index < usize::from(*signers);
                let writable = match index.checked_sub(usize::from(*signers)) {
                    None => index < usize::from(*writable_signers),
                    Some(non_signer) => non_signer < usize::from(*writable_non_signers),
                };

                MessageKey { address: SpecAddress(*address), role: AccountRole::new(writable, signer) }
            })
            .collect();
        let (&count, tail) = rest.split_first()?;
        rest = tail;
        let instructions = (0..count)
            .map(|_| {
                let (&program, tail) = rest.split_first()?;
                let (&accounts_len, tail) = tail.split_first()?;
                let (accounts, tail) = tail.split_at_checked(usize::from(accounts_len))?;
                let (len, tail) = tail.split_first_chunk::<2>()?;
                let (data, tail) = tail.split_at_checked(usize::from(u16::from_le_bytes(*len)))?;
                rest = tail;

                Some(CompactInstruction { program, accounts: accounts.to_vec(), data: data.to_vec() })
            })
            .collect::<Option<Vec<_>>>()?;

        (rest == [0]).then_some(Self { keys, instructions })
    }

    /// The message with the keys in the order that `squads_message` gives them.
    pub(super) fn encode(&self, signers: &[SpecAddress]) -> Result<Vec<u8>, Failure> {
        let resolved = self.resolved()?;

        squads_message(&resolved, signers, &[])
            .map(|message| message.bytes)
            .map_err(|error| failure(format!("{error:?}")))
    }

    fn keys_for(&self, signers: &[SpecAddress]) -> Result<Vec<MessageKey>, Failure> {
        let resolved = self.resolved()?;

        squads_message(&resolved, signers, &[])
            .map(|message| message.keys.keys().to_vec())
            .map_err(|error| failure(format!("{error:?}")))
    }

    fn resolved(&self) -> Result<Vec<Resolved>, Failure> {
        let key = |index: &u8| self.keys.get(usize::from(*index)).copied().ok_or_else(|| failure("no key".to_owned()));

        self.instructions
            .iter()
            .map(|instruction| {
                let accounts = instruction.accounts.iter().map(|index| key(index).map(|key| (key.address, key.role)));

                Ok(Resolved {
                    program: key(&instruction.program)?.address,
                    accounts: accounts.collect::<Result<_, _>>()?,
                    data: instruction.data.clone(),
                })
            })
            .collect()
    }

    /// The one instruction of a proposal's message, which holds the stored `execute`.
    pub(super) fn execute_data(&self) -> Result<&[u8], Failure> {
        let [execute] = &self.instructions[..] else { return Err(failure("not one instruction".to_owned())) };

        Ok(&execute.data)
    }

    /// The message whose first instruction has `data`.
    pub(super) fn with_data(&self, data: Vec<u8>) -> Self {
        let mut message = self.clone();
        message.instructions.iter_mut().take(1).for_each(|instruction| instruction.data.clone_from(&data));

        message
    }
}

struct Resolved {
    program: SpecAddress,
    accounts: Vec<(SpecAddress, AccountRole)>,
    data: Vec<u8>,
}

impl MessageInstruction for Resolved {
    fn program(&self) -> SpecAddress {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(SpecAddress, AccountRole)> {
        self.accounts.get(index).copied()
    }

    fn data(&self) -> &[u8] {
        &self.data
    }
}
