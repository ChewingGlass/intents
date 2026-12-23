//! `squads.v4.state` and `squads.v4.proposals` against the mainnet Squads v4 program: a multisig's
//! settings, and its open proposals with their votes and changes.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{prepare, read, send as send_plan, Documents};
use intents_spec::Address;
use intents_squads::{self as squads, VaultTransaction, ALL_PERMISSIONS};

use common::{cancel_vote, debug, send, set_account, solana, spec, squad, squad_of, Squad};

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass");
const TIME_LOCK_OFFSET: usize = 8 + 32 + 32 + 2;
const STALE_INDEX_OFFSET: usize = TIME_LOCK_OFFSET + 4 + 8;
const PROPOSAL_STATUS_OFFSET: usize = 8 + 32 + 8;
const CONFIG_ACTIONS_OFFSET: usize = 8 + 32 + 32 + 8 + 1;

fn definition(path: &str) -> Result<String, String> {
    std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).map_err(debug)
}

/// The outputs of `chewing.glass/multisig.{name}@{range}` by `squads.v4.{name}@{by}`.
fn read_multisig(squad: &Squad, name: &str, range: &str, by: &str, fee_payer: &Keypair) -> Result<Vec<u8>, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/multisig.{name}@{range}",
             "implementation": "chewing.glass/squads.v4.{name}@{by}", "inputs": {{ "multisig": "{}" }} }}"#,
        solana(&squad.multisig),
    );
    let interface = definition(&format!("interfaces/multisig/{name}"))?;
    let implementation = definition(&format!("implementations/squads/v4/{name}"))?;
    let documents = Documents::compile(&[&interface], &[&implementation], &intent, &fee_payer.pubkey())?;

    Ok(read(&squad.svm, &documents)?.result.outputs)
}

/// Borsh values in order, as a read's outputs hold them. `None` means the outputs end too soon.
struct Outputs<'o>(&'o [u8]);

impl<'o> Outputs<'o> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*taken)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.take()?)).ok()
    }

    fn list<const N: usize>(&mut self) -> Option<Vec<[u8; N]>> {
        (0..self.count()?).map(|_| self.take()).collect()
    }

    fn strings(&mut self) -> Option<Vec<String>> {
        (0..self.count()?)
            .map(|_| {
                let len = self.count()?;
                let (text, rest) = self.0.split_at_checked(len)?;
                self.0 = rest;
                String::from_utf8(text.to_vec()).ok()
            })
            .collect()
    }
}

#[test]
fn reads_the_members_the_threshold_and_vault_0() {
    let squad = squad(2).unwrap();
    let fee_payer = squad.members[0].insecure_clone();

    let outputs = read_multisig(&squad, "state", "^1", "^1", &fee_payer).unwrap();
    let mut read = Outputs(&outputs);
    let mut members: Vec<[u8; 32]> = squad.members.iter().map(|member| member.pubkey().to_bytes()).collect();
    members.sort_unstable();

    assert_eq!(read.list::<32>().unwrap(), members);
    assert_eq!(read.list::<1>().unwrap(), [[ALL_PERMISSIONS], [ALL_PERMISSIONS]]);
    assert_eq!(read.take().map(u16::from_le_bytes), Some(1));
    assert_eq!(read.take().map(u32::from_le_bytes), Some(0));
    assert_eq!(read.take::<32>(), Some([0; 32]));
    assert_eq!(read.take().map(u64::from_le_bytes), Some(1));
    assert_eq!(read.take().map(Address), Some(squad.vault));
    assert!(read.0.is_empty());
}

#[test]
fn lists_open_proposals_with_votes_changes_and_execution_readiness() {
    let mut squad = squad(2).unwrap();
    let member = squad.members[0].insecure_clone();
    let proposer = spec(&member.pubkey());
    let vault_proposal =
        VaultTransaction { multisig: &squad.multisig, index: 1, proposer: &proposer, instructions: &[] };
    let create = vault_proposal.create().unwrap();
    send(&mut squad.svm, &member, &create, &[&member]).unwrap();
    let approve = squads::approve(&squad.multisig, 1, &proposer).unwrap();
    send(&mut squad.svm, &member, &[approve], &[&member]).unwrap();
    propose_threshold(&mut squad, &member, 2).unwrap();
    let reject = squads::reject(&squad.multisig, 2, &proposer).unwrap();
    send(&mut squad.svm, &member, &[reject], &[&member]).unwrap();

    let outputs = read_multisig(&squad, "proposals", "^4", "^3", &member).unwrap();
    let mut read = Outputs(&outputs);
    let transactions: Vec<[u8; 32]> =
        [1, 2].map(|index| squads::transaction_address(&squad.multisig, index).unwrap().0).to_vec();

    assert_eq!(read.take().map(u64::from_le_bytes), Some(1));
    assert_eq!(read.list::<8>().unwrap(), [1u64.to_le_bytes(), 2u64.to_le_bytes()]);
    assert_eq!(read.strings().unwrap(), ["approved", "active"]);
    assert_eq!(read.list::<2>().unwrap(), [1u16.to_le_bytes(), 0u16.to_le_bytes()]);
    assert_eq!(read.list::<32>().unwrap(), [proposer.0]);
    assert_eq!(read.list::<32>().unwrap(), transactions);
    assert_eq!(read.strings().unwrap(), ["", "set the threshold to 2"]);
    assert_eq!(read.list::<2>().unwrap(), [0u16.to_le_bytes(), 1u16.to_le_bytes()]);
    assert_eq!(read.list::<32>().unwrap(), [proposer.0]);
    assert_eq!(read.list::<2>().unwrap(), [[0; 2]; 2]);
    assert_eq!(read.list::<32>().unwrap(), [[0; 32]; 0]);
    assert_eq!(read.list::<1>().unwrap(), [[1], [0]]);
    assert!(read.0.is_empty());

    let multisig = solana(&squad.multisig);
    write(&mut squad, &multisig, TIME_LOCK_OFFSET, &60u32.to_le_bytes()).unwrap();
    let locked = read_multisig(&squad, "proposals", "^4", "^3", &member).unwrap();
    assert_eq!(locked.last_chunk::<2>(), Some(&[0, 0]));
}

#[test]
fn lists_who_voted_to_cancel_an_approved_proposal() {
    let mut squad = squad_of(2, 2).unwrap();
    let [first, second] = [0, 1].map(|at: usize| squad.members[at].insecure_clone());
    create_vault_proposal(&mut squad, &first, 1).unwrap();

    for member in [&first, &second] {
        let approve = squads::approve(&squad.multisig, 1, &spec(&member.pubkey())).unwrap();
        send(&mut squad.svm, member, &[approve], &[member]).unwrap();
    }

    let cancel = cancel_vote(&squad.multisig, 1, &second).unwrap();
    send(&mut squad.svm, &second, &[cancel], &[&second]).unwrap();

    let outputs = read_multisig(&squad, "proposals", "^4", "^3", &first).unwrap();
    let cancellations = [
        &0u32.to_le_bytes()[..],
        &1u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u32.to_le_bytes(),
        &second.pubkey().to_bytes(),
    ]
    .concat();
    let executable = [&1u32.to_le_bytes()[..], &[1]].concat();

    assert!(outputs.ends_with(&[cancellations, executable].concat()));
}

/// The first index that the read covers, and one row for each proposal that it lists.
#[derive(Debug, PartialEq, Eq)]
struct Listed {
    first_index: u64,
    rows: Vec<Row>,
}

#[derive(Debug, PartialEq, Eq)]
struct Row {
    index: u64,
    status: String,
    change: String,
}

fn listed(squad: &Squad, member: &Keypair) -> Result<Listed, String> {
    const SHORT: &str = "the outputs end too soon";

    let outputs = read_multisig(squad, "proposals", "^4", "^3", member)?;
    let mut read = Outputs(&outputs);
    let first_index = read.take().map(u64::from_le_bytes).ok_or(SHORT)?;
    let indexes = read.list::<8>().ok_or(SHORT)?;
    let statuses = read.strings().ok_or(SHORT)?;
    read.list::<2>().ok_or(SHORT)?;
    read.list::<32>().ok_or(SHORT)?;
    read.list::<32>().ok_or(SHORT)?;
    let changes = read.strings().ok_or(SHORT)?;

    let rows = indexes
        .into_iter()
        .zip(statuses)
        .zip(changes)
        .map(|((index, status), change)| Row { index: u64::from_le_bytes(index), status, change })
        .collect();

    Ok(Listed { first_index, rows })
}

fn row(index: u64, status: &str, change: &str) -> Row {
    Row { index, status: status.into(), change: change.into() }
}

fn write(squad: &mut Squad, address: &solana_address::Address, offset: usize, bytes: &[u8]) -> Result<(), String> {
    let mut account = squad.svm.get_account(address).ok_or("no account")?;
    let end = offset.saturating_add(bytes.len());
    account.data.get_mut(offset..end).ok_or("a short account")?.copy_from_slice(bytes);

    squad.svm.set_account(*address, account).map_err(debug)
}

fn create_vault_proposal(squad: &mut Squad, member: &Keypair, index: u64) -> Result<(), String> {
    let proposer = spec(&member.pubkey());
    let create = VaultTransaction { multisig: &squad.multisig, index, proposer: &proposer, instructions: &[] };
    let create = create.create()?;
    send(&mut squad.svm, member, &create, &[member])
}

const BATCH_WORDS: &str = "a batch, whose transactions this list does not show";

#[test]
fn lists_a_batch_and_keeps_it_when_it_is_approved_and_stale() {
    let mut squad = squad(2).unwrap();
    let member = squad.members[0].insecure_clone();
    propose(&mut squad, &member, "createBatch", 1, "").unwrap();
    propose(&mut squad, &member, "activateBatch", 1, "").unwrap();
    assert_eq!(listed(&squad, &member).unwrap().rows, [row(1, "active", BATCH_WORDS)]);

    let approve = squads::approve(&squad.multisig, 1, &spec(&member.pubkey())).unwrap();
    send(&mut squad.svm, &member, &[approve], &[&member]).unwrap();
    let multisig = solana(&squad.multisig);
    write(&mut squad, &multisig, STALE_INDEX_OFFSET, &1u64.to_le_bytes()).unwrap();

    assert_eq!(listed(&squad, &member).unwrap().rows, [row(1, "approved", BATCH_WORDS)]);
}

#[test]
fn a_stale_config_change_is_not_listed_because_squads_never_runs_it() {
    let mut squad = squad(2).unwrap();
    let member = squad.members[0].insecure_clone();
    propose_threshold(&mut squad, &member, 1).unwrap();
    let approve = squads::approve(&squad.multisig, 1, &spec(&member.pubkey())).unwrap();
    send(&mut squad.svm, &member, &[approve], &[&member]).unwrap();
    let multisig = solana(&squad.multisig);
    write(&mut squad, &multisig, STALE_INDEX_OFFSET, &1u64.to_le_bytes()).unwrap();

    assert_eq!(listed(&squad, &member).unwrap().rows, []);
}

#[test]
fn lists_what_it_cannot_read_as_unknown() {
    let mut squad = squad(2).unwrap();
    let member = squad.members[0].insecure_clone();
    create_vault_proposal(&mut squad, &member, 1).unwrap();
    create_vault_proposal(&mut squad, &member, 2).unwrap();
    create_vault_proposal(&mut squad, &member, 3).unwrap();

    let proposal = |index| solana(&squads::proposal_address(&squad.multisig, index).unwrap());
    let [unknown_status, unknown_account] = [1, 2].map(proposal);
    let transaction = solana(&squads::transaction_address(&squad.multisig, 3).unwrap());
    write(&mut squad, &unknown_status, PROPOSAL_STATUS_OFFSET, &[7]).unwrap();
    write(&mut squad, &unknown_account, 0, &[0xff; 8]).unwrap();
    write(&mut squad, &transaction, 0, &[0xff; 8]).unwrap();

    assert_eq!(
        listed(&squad, &member).unwrap().rows,
        [
            row(1, "unknown", ""),
            row(2, "unknown", ""),
            row(3, "active", "a transaction of a kind that this list cannot read"),
        ]
    );
}

#[test]
fn a_change_with_a_spending_limit_does_not_hide_its_other_actions() {
    let mut squad = squad(2).unwrap();
    let member = squad.members[0].insecure_clone();
    propose_threshold(&mut squad, &member, 1).unwrap();

    let add_member = [&[0][..], &[9; 32], &[ALL_PERMISSIONS]].concat();
    let set_threshold = [&[2][..], &1u16.to_le_bytes()].concat();
    let remove_spending_limit = [&[5][..], &[8; 32]].concat();
    let actions = [&3u32.to_le_bytes()[..], &add_member, &set_threshold, &remove_spending_limit].concat();
    let transaction = solana(&squads::transaction_address(&squad.multisig, 1).unwrap());
    let account = squad.svm.get_account(&transaction).unwrap();
    let data = [&account.data[..CONFIG_ACTIONS_OFFSET], &actions].concat();
    set_account(&mut squad.svm, &transaction, &squads::SQUADS_PROGRAM, data).unwrap();

    let words = "a change of the multisig that this list cannot read; it can change members, the threshold or \
                 spending limits";
    assert_eq!(listed(&squad, &member).unwrap().rows, [row(1, "active", words)]);
}

#[test]
fn states_the_first_index_when_an_open_proposal_is_older_than_the_window() {
    let mut squad = squad(1).unwrap();
    let member = squad.members[0].insecure_clone();
    (1..=21).for_each(|index| create_vault_proposal(&mut squad, &member, index).unwrap());

    let listed = listed(&squad, &member).unwrap();
    assert_eq!(listed.first_index, 2);
    assert_eq!(listed.rows.len(), 20);
}

/// A transaction that no intent proposed stores no `execute`, so the read has no intent to give.
#[test]
fn refuses_the_intent_of_a_transaction_with_no_stored_execute() {
    let mut squad = squad(1).unwrap();
    let member = squad.members[0].insecure_clone();
    let proposer = spec(&member.pubkey());
    let bare = VaultTransaction { multisig: &squad.multisig, index: 1, proposer: &proposer, instructions: &[] };
    let create = bare.create().unwrap();
    send(&mut squad.svm, &member, &create, &[&member]).unwrap();

    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/multisig.storedIntent@^3",
             "implementation": "chewing.glass/squads.v4.storedIntent@^3",
             "inputs": {{ "multisig": "{}", "transactionIndex": "1" }} }}"#,
        solana(&squad.multisig),
    );
    let interface = definition("interfaces/multisig/storedIntent").unwrap();
    let implementation = definition("implementations/squads/v4/storedIntent").unwrap();
    let documents = Documents::compile(&[&interface], &[&implementation], &intent, &member.pubkey()).unwrap();
    let refused = read(&squad.svm, &documents).map(|_| ()).unwrap_err();

    assert!(refused.contains("unchecked"), "{refused}");
}

/// `squads.v4.proposeThreshold` at `index`, planned and sent by `member`.
fn propose_threshold(squad: &mut Squad, member: &Keypair, index: u64) -> Result<(), String> {
    propose(squad, member, "proposeThreshold", index, r#", "threshold": "2""#)
}

/// `squads.v4.{name}` of transaction `index` with `more_inputs`, planned and sent by `member`.
fn propose(squad: &mut Squad, member: &Keypair, name: &str, index: u64, more_inputs: &str) -> Result<(), String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/multisig.{name}@^1",
             "implementation": "chewing.glass/squads.v4.{name}@^1",
             "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}"{more_inputs} }} }}"#,
        member.pubkey(),
        solana(&squad.multisig),
    );
    let interface = definition(&format!("interfaces/multisig/{name}"))?;
    let implementation = definition(&format!("implementations/squads/v4/{name}"))?;
    let documents =
        Documents::compile(&[&interface], &[&implementation], &intent, &member.pubkey()).map(Documents::built_only)?;
    let plan = prepare(&squad.svm, &documents).map_err(|error| error.to_string())?;
    send_plan(&mut squad.svm, &plan, &[member]).map_err(debug)?;
    squad.svm.expire_blockhash();

    Ok(())
}
