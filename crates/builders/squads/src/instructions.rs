use intents_planner::{AccountMeta, Instruction};
use intents_spec::{AccountRole, Address};
use squads_builder_layout::program::{
    create_multisig_data, Member as StoredMember, NO_MEMO, PROPOSAL_APPROVE, PROPOSAL_REJECT,
};

use crate::{multisig_address, program_config_address, proposal_address, SQUADS_PROGRAM, SYSTEM_PROGRAM};
/// A member's key and permissions.
pub struct Member {
    pub key: Address,
    pub permissions: u8,
}

impl Member {
    /// The key, then the permissions, as the multisig stores them.
    fn stored(&self) -> StoredMember {
        let mut stored = [self.permissions; 33];
        let [key @ .., _] = &mut stored;
        *key = self.key.0;

        stored
    }
}

/// A multisig of `members` with no config authority and no time lock. `create_key` signs, and seeds
/// the multisig's address. The first member pays its rent.
pub fn create_multisig(
    members: &[Member],
    threshold: u16,
    create_key: &Address,
    treasury: &Address,
) -> Result<Instruction, String> {
    let creator = members.first().ok_or("a multisig needs a member")?.key;
    let entries: Vec<StoredMember> = members.iter().map(Member::stored).collect();
    let data = create_multisig_data(&entries, threshold).ok_or("too many members")?;
    let accounts = vec![
        readonly(&program_config_address()?),
        writable(treasury),
        writable(&multisig_address(create_key)?),
        meta(create_key, AccountRole::ReadonlySigner),
        meta(&creator, AccountRole::WritableSigner),
        readonly(&SYSTEM_PROGRAM),
    ];

    Ok(Instruction { program: SQUADS_PROGRAM, accounts, data })
}

/// A vote for the proposal of the multisig's transaction at `index`.
pub fn approve(multisig: &Address, index: u64, member: &Address) -> Result<Instruction, String> {
    let accounts = vec![
        readonly(multisig),
        meta(member, AccountRole::WritableSigner),
        writable(&proposal_address(multisig, index)?),
    ];

    Ok(instruction(&PROPOSAL_APPROVE, &[NO_MEMO], accounts))
}

/// A vote against the proposal of the multisig's transaction at `index`.
pub fn reject(multisig: &Address, index: u64, member: &Address) -> Result<Instruction, String> {
    let accounts = vec![
        readonly(multisig),
        meta(member, AccountRole::WritableSigner),
        writable(&proposal_address(multisig, index)?),
    ];

    Ok(instruction(&PROPOSAL_REJECT, &[NO_MEMO], accounts))
}

pub(crate) fn instruction(discriminator: &[u8; 8], args: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
    Instruction { program: SQUADS_PROGRAM, accounts, data: [&discriminator[..], args].concat() }
}

pub(crate) fn meta(address: &Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address: *address, role }
}

pub(crate) fn readonly(address: &Address) -> AccountMeta {
    meta(address, AccountRole::Readonly)
}

pub(crate) fn writable(address: &Address) -> AccountMeta {
    meta(address, AccountRole::Writable)
}
