//! One instruction of a message, read in place from wherever the caller holds it.

use intents_spec::{AccountRole, Address};

pub trait MessageInstruction {
    fn program(&self) -> Address;
    fn account_count(&self) -> usize;
    fn account(&self, index: usize) -> Option<(Address, AccountRole)>;
    fn data(&self) -> &[u8];
}
