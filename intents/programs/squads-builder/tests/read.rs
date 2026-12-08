//! `squads.v4.state` and `squads.v4.proposals` against the mainnet Squads v4 program: a multisig's
//! settings, and its open proposals with their approvals and changes.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_program_testing::{prepare, read, send as send_plan, Documents};
use sdp_intents_spec::Address;
use sdp_intents_squads::{self as squads, VaultTransaction, ALL_PERMISSIONS};

use common::{debug, send, solana, spec, squad, Squad};

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
const TIME_LOCK_OFFSET: usize = 8 + 32 + 32 + 2;

fn definition(path: &str) -> Result<String, String> {
    std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).map_err(debug)
}

/// The outputs of `chewing.glass/multisig.{name}@{range}` by `squads.v4.{name}`.
fn read_multisig(squad: &Squad, name: &str, range: &str, fee_payer: &Keypair) -> Result<Vec<u8>, String> {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/multisig.{name}@{range}",
             "implementation": "chewing.glass/squads.v4.{name}@^1", "inputs": {{ "multisig": "{}" }} }}"#,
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

    let outputs = read_multisig(&squad, "state", "^1", &fee_payer).unwrap();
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

    let outputs = read_multisig(&squad, "proposals", "^2", &member).unwrap();
    let mut read = Outputs(&outputs);
    let transactions: Vec<[u8; 32]> =
        [1, 2].map(|index| squads::transaction_address(&squad.multisig, index).unwrap().0).to_vec();

    assert_eq!(read.list::<8>().unwrap(), [1u64.to_le_bytes(), 2u64.to_le_bytes()]);
    assert_eq!(read.strings().unwrap(), ["approved", "active"]);
    assert_eq!(read.list::<2>().unwrap(), [1u16.to_le_bytes(), 0u16.to_le_bytes()]);
    assert_eq!(read.list::<32>().unwrap(), [proposer.0]);
    assert_eq!(read.list::<32>().unwrap(), transactions);
    assert_eq!(read.strings().unwrap(), ["", "set the threshold to 2"]);
    assert_eq!(read.list::<2>().unwrap(), [0u16.to_le_bytes(), 1u16.to_le_bytes()]);
    assert_eq!(read.list::<32>().unwrap(), [proposer.0]);
    assert_eq!(read.list::<1>().unwrap(), [[1], [0]]);
    assert!(read.0.is_empty());

    let multisig = solana(&squad.multisig);
    let mut account = squad.svm.get_account(&multisig).unwrap();
    let time_lock = account.data.get_mut(TIME_LOCK_OFFSET..).and_then(<[u8]>::first_chunk_mut::<4>).unwrap();
    *time_lock = 60u32.to_le_bytes();
    squad.svm.set_account(multisig, account).unwrap();
    let locked = read_multisig(&squad, "proposals", "^2", &member).unwrap();
    assert_eq!(locked.last_chunk::<2>(), Some(&[0, 0]));
}

/// A transaction that no intent proposed holds no stored check, so the read has no intent to give.
#[test]
fn refuses_the_intent_of_a_transaction_with_no_stored_check() {
    let mut squad = squad(1).unwrap();
    let member = squad.members[0].insecure_clone();
    let proposer = spec(&member.pubkey());
    let bare = VaultTransaction { multisig: &squad.multisig, index: 1, proposer: &proposer, instructions: &[] };
    let create = bare.create().unwrap();
    send(&mut squad.svm, &member, &create, &[&member]).unwrap();

    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/multisig.storedIntent@^2",
             "implementation": "chewing.glass/squads.v4.storedIntent@^2",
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
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/multisig.proposeThreshold@^1",
             "implementation": "chewing.glass/squads.v4.proposeThreshold@^1",
             "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}", "threshold": "2" }},
             "options": {{ "verifyIntent": false }} }}"#,
        member.pubkey(),
        solana(&squad.multisig),
    );
    let interface = definition("interfaces/multisig/proposeThreshold")?;
    let implementation = definition("implementations/squads/v4/proposeThreshold")?;
    let documents = Documents::compile(&[&interface], &[&implementation], &intent, &member.pubkey())?;
    let plan = prepare(&squad.svm, &documents).map_err(|error| error.to_string())?;
    send_plan(&mut squad.svm, &plan, &[member]).map_err(debug)?;
    squad.svm.expire_blockhash();

    Ok(())
}
