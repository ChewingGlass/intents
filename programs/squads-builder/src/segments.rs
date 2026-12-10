//! The segments of a stored message (`DESIGN.md`, 4.7.1). A message is bare, with no check of this
//! program, or covered: each instruction is a `verify_intent_v1` at the position that its data
//! names, one of the instructions of the check before it, or the registry's `end_intent` after
//! them when the check says so. No instruction of a segment is this program's or names the binding
//! signer, which only a check takes.

use alloc::vec::Vec;
use core::ops::Range;

use sdp_intents_spec::AccountRole;
use sdp_intents_spec::{Address, END_INTENT, REGISTRY_PROGRAM};
use squads_builder_layout::{ExpandedCheck, StoredCheck, StoredSegment};

use crate::message::{LoadedInstruction, StatedSpan};
use crate::refusal::Refusal;

/// How the instructions of a stored message are checked when it runs.
pub enum Coverage {
    Bare,
    Checked(Vec<Segment>),
}

/// A check's position, the positions of the instructions that it checks, and the position of the
/// `end_intent` after them.
pub struct Segment {
    pub check: usize,
    pub span: Range<usize>,
    pub assert: usize,
}

/// `binding` is the transaction's first ephemeral signer, which a transaction with no ephemeral
/// signer lacks. A check there cannot run, so the message is uncovered.
pub fn coverage(instructions: &[LoadedInstruction<'_>], binding: Option<&Address>) -> Result<Coverage, Refusal> {
    let ours = Address(crate::ID.to_bytes());
    let check_at = |position: usize| {
        let instruction = instructions.get(position)?;

        (instruction.program == ours).then(|| StoredSegment::of(instruction.data)).flatten()
    };

    if !(0..instructions.len()).any(|position| check_at(position).is_some()) {
        return Ok(Coverage::Bare);
    }

    let binding = binding.ok_or(Refusal::NotBindable)?;

    let mut segments = Vec::new();
    let mut position = 0;

    while position < instructions.len() {
        let check = check_at(position).ok_or(Refusal::Uncovered)?;

        if usize::from(check.at) != position || check.built == 0 {
            return Err(Refusal::Uncovered);
        }

        let start = position.checked_add(1).ok_or(Refusal::Uncovered)?;
        let span = start..start.checked_add(usize::from(check.built)).ok_or(Refusal::Uncovered)?;
        let built = instructions.get(span.clone()).ok_or(Refusal::Uncovered)?;
        let foreign = |instruction: &LoadedInstruction<'_>| {
            instruction.program != ours && instruction.accounts.iter().all(|key| key.address != *binding)
        };

        if !built.iter().all(foreign) {
            return Err(Refusal::Uncovered);
        }

        if !check.asserted {
            return Err(Refusal::AssertionsRequired);
        }

        let assert = span.end;
        if !instructions.get(assert).is_some_and(is_end_intent) {
            return Err(Refusal::Uncovered);
        }

        position = span.end.checked_add(1).ok_or(Refusal::Uncovered)?;
        segments.push(Segment { check: check.at.into(), span, assert });
    }

    Ok(Coverage::Checked(segments))
}

/// The registry's `end_intent`. `verify_intent_v1` checks the accounts that it names.
fn is_end_intent(instruction: &LoadedInstruction<'_>) -> bool {
    instruction.program == REGISTRY_PROGRAM && instruction.data == END_INTENT
}

/// Each segment's check, expanded once, for what a vote says and for the intent output that a
/// witness matches.
pub struct ReadChecks {
    expanded: Vec<ExpandedCheck>,
    spans: Vec<Range<usize>>,
}

impl ReadChecks {
    pub fn read(instructions: &[LoadedInstruction<'_>], segments: &[Segment]) -> Result<Self, Refusal> {
        let expanded = segments
            .iter()
            .map(|segment| {
                let check = instructions.get(segment.check).ok_or(Refusal::BadCheck)?;
                let accounts: Vec<Address> = check.accounts.iter().map(|key| key.address).collect();

                ExpandedCheck::read(check.data, &accounts).map_err(|_| Refusal::BadCheck)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let spans = segments.iter().map(|segment| segment.span.clone()).collect();

        Ok(Self { expanded, spans })
    }

    pub fn checks(&self) -> Result<Vec<StoredCheck<'_>>, Refusal> {
        self.expanded.iter().map(|expanded| expanded.check().map_err(|_| Refusal::BadCheck)).collect()
    }

    /// Each segment with the roles that its check states.
    pub fn stated(&self, checks: &[StoredCheck<'_>]) -> Result<Vec<StatedSpan>, Refusal> {
        self.spans
            .iter()
            .zip(checks)
            .map(|(span, check)| {
                let roles = check.roles.iter().map(|role| AccountRole::try_from(*role).map_err(|_| Refusal::BadCheck));

                Ok(StatedSpan { span: span.clone(), roles: roles.collect::<Result<Vec<_>, _>>()? })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use squads_builder_layout::VERIFY_STORED_INTENT;

    use super::*;
    use crate::message::StoredMessage;
    use crate::squads::VaultTransaction;

    /// Transaction 3 of the devnet multisig `FCr6FRnrhVRFoz35b8P4MUcry1mwBcJXHMMu5YgpEshD`, which
    /// Squads stored at `BFGsNw4BLhTokBKYaHPnDKkc6j2U8krkbrKSp4cbHvxy` before the post-quantum
    /// upgrade. It ends with the registry's earlier `assert_intent`, not with `end_intent`.
    const STORED_BEFORE_THE_UPGRADE: &[u8] = include_bytes!("../fixtures/vault-transaction-before-pq.bin");
    const STORED_BEFORE_THE_UPGRADE_AT: [u8; 32] = [
        152, 60, 241, 121, 139, 146, 108, 199, 65, 144, 161, 60, 23, 72, 155, 4, 111, 22, 183, 45, 153, 140, 150, 30,
        196, 48, 83, 154, 234, 150, 9, 226,
    ];

    #[test]
    fn a_transaction_stored_before_the_upgrade_is_uncovered() {
        let stored = VaultTransaction::read(STORED_BEFORE_THE_UPGRADE).unwrap();
        let binding = stored.binding_signer(&Address(STORED_BEFORE_THE_UPGRADE_AT)).unwrap();
        let message = StoredMessage::read(stored.message).unwrap().load(&[]).unwrap();
        let instructions = message.instructions().unwrap();

        assert!(matches!(coverage(&instructions, Some(&binding)), Err(Refusal::Uncovered)));
    }

    #[test]
    fn coverage_requires_an_assertion_for_each_stored_segment() {
        let binding = Address([1; 32]);
        let header = [&VERIFY_STORED_INTENT[..], &2u32.to_le_bytes(), &[0, 1]].concat();
        let instructions = [
            LoadedInstruction { program: Address(crate::ID.to_bytes()), accounts: Vec::new(), data: &header },
            LoadedInstruction { program: Address([2; 32]), accounts: Vec::new(), data: &[] },
        ];

        assert!(matches!(coverage(&instructions, Some(&binding)), Err(Refusal::AssertionsRequired)));
    }
}
