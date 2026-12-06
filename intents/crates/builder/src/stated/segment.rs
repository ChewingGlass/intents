//! A stated intent as the builder holds it: its built instructions, and the inputs of the stored
//! check that the registry runs before them.

use alloc::vec::Vec;

use sdp_intents_engine::MessageInstruction;
use sdp_intents_spec::{AccountRole, Address};

/// One instruction that the engine built, held whole for the compile.
#[derive(Clone)]
pub struct BuiltInstruction {
    pub program: Address,
    pub accounts: Vec<(Address, AccountRole)>,
    pub data: Vec<u8>,
}

impl MessageInstruction for BuiltInstruction {
    fn program(&self) -> Address {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(Address, AccountRole)> {
        self.accounts.get(index).copied()
    }

    fn data(&self) -> &[u8] {
        &self.data
    }
}

/// One intent's instructions and what its check needs: the fields of the stored check, the
/// registry's two indexes and two versions, the chain, the guarded accounts, and a program recipe's
/// builder, which the registry calls.
pub struct CheckedSegment {
    pub intent: Vec<u8>,
    pub outputs: Vec<u8>,
    pub bumps: Vec<u8>,
    pub builder_bumps: Vec<u8>,
    pub indexes_and_versions: [Address; 4],
    pub chain: Vec<Address>,
    pub guarded: Vec<Address>,
    /// Whether the intent keeps its assertions, so that `check_intent` writes its guards and
    /// `assert_intent` evaluates them after the instructions.
    pub asserted: bool,
    pub builder: Option<Address>,
    pub instructions: Vec<BuiltInstruction>,
    /// The intent's signer inputs other than the stated payer, in the interface's order.
    pub new_accounts: Vec<Address>,
}

impl CheckedSegment {
    /// Each account of the instructions with the builder's role, in order.
    pub fn named(&self) -> impl Iterator<Item = (Address, AccountRole)> + '_ {
        self.instructions.iter().flat_map(|instruction| instruction.accounts.iter().copied())
    }

    /// The accounts that the instructions name, their programs, and the builder, which neither the
    /// chain nor the guarded accounts hold. `check_intent` indexes the instructions into these.
    pub fn others(&self) -> Vec<Address> {
        let programs = self.instructions.iter().map(|instruction| instruction.program);
        let named = self.named().map(|(address, _)| address).chain(programs).chain(self.builder);

        named.fold(Vec::new(), |mut others, address| {
            let held = self.chain.contains(&address) || self.guarded.contains(&address) || others.contains(&address);

            if !held {
                others.push(address);
            }

            others
        })
    }
}
