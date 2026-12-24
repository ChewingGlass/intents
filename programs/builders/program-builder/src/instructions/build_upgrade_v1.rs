//! The upgradeable loader's `Upgrade` of a program from a buffer, which swaps the program's
//! executable for the buffer's. Its outputs are what a signer needs to know what runs next:
//!
//! - The executable hash: the SHA-256 of the buffer's executable with its trailing zeros trimmed, as
//!   `solana-verify get-program-hash` computes it. The builder reads the buffer, so the hash is the
//!   bytes that the upgrade installs.
//! - The repository and the commit that the authority's verify record names, at the PDA of
//!   `"otter_verify"`, the authority, and the program. The record is the authority's claim. A verified
//!   build service rebuilds the commit and compares its hash with the executable hash.
//!
//! The loader sends the buffer's lamports to `spill`. The accounts struct takes only the authority as
//! the spill, so the lamports return to the signer that the message names.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded, ProgramAccount};
use intents_builder::loader::{buffer_authority, program_data_authority, state, BUFFER_HEADER, LOADER, PROGRAM};
use intents_builder::outputs;
use intents_builder::programs::{CLOCK_SYSVAR, RENT_SYSVAR};
use intents_builder::{Build, Meta};

use crate::refusal::{finish, Refusal, Stop};

/// The loader's `Upgrade`, a `u32` variant.
const UPGRADE: [u8; 4] = [3, 0, 0, 0];

/// An account of the loader. The `loader` parsers check which of its states the account holds.
pub struct LoaderState;

impl ProgramAccount for LoaderState {
    const OWNER: Address = LOADER;
    const DISCRIMINATOR: &'static [u8] = &[];
}

#[derive(Accounts)]
pub struct BuildUpgradeV1 {
    pub authority: AddressOnly,
    pub program: Loaded<LoaderState>,
    /// A buffer that an upgrade used does not exist any more.
    pub buffer: Loaded<Option<LoaderState>>,
    #[account(address = *authority.address())]
    pub spill: AddressOnly,
    /// The program data of a closed program does not exist any more.
    pub program_data: Loaded<Option<LoaderState>>,
    pub verify_record: Loaded<Option<VerifyRecord>>,
}

pub(crate) fn handler(ctx: &mut Context<BuildUpgradeV1>, bumps: &[u8]) -> Result<()> {
    let mut build = Build::from_context(ctx, bumps)?;

    finish(upgrade(&mut build, &ctx.accounts), build)
}

pub(crate) fn upgrade(build: &mut Build<'_>, accounts: &BuildUpgradeV1) -> core::result::Result<(), Stop> {
    let authority = accounts.authority.address();
    let program = accounts.program.data()?;
    let buffer = accounts.buffer.data_created().ok_or(Refusal::NotUpgradeable)?;
    let program_data = accounts.program_data.data_created().ok_or(Refusal::NotUpgradeable)?;
    let named_data = state(&program, PROGRAM).and_then(|rest| rest.get(..32));

    if named_data != Some(accounts.program_data.address().as_ref()) {
        return Err(Refusal::NotUpgradeable.into());
    }

    if program_data_authority(&program_data) != Some(authority.as_array()) {
        return Err(Refusal::NotTheAuthority.into());
    }

    if buffer_authority(&buffer) != Some(authority.as_array()) {
        return Err(Refusal::BufferAuthority.into());
    }

    let executable = buffer.get(BUFFER_HEADER..).ok_or(Refusal::NotUpgradeable)?;
    let end = executable.iter().rposition(|byte| *byte != 0).map_or(0, |last| last.saturating_add(1));
    let hash = solana_sha256_hasher::hashv(&[executable.get(..end).unwrap_or_default()]).to_bytes();
    let record = RecordTexts::read(&accounts.verify_record);

    let outputs = UpgradeOutputs { executable_hash: &hash, repository: &record.repository, commit: &record.commit };
    build.outputs(&outputs)?;

    let metas = [
        Meta::writable(accounts.program_data.address()),
        Meta::writable(accounts.program.address()),
        Meta::writable(accounts.buffer.address()),
        Meta::writable(authority),
        Meta::readonly(&RENT_SYSVAR),
        Meta::readonly(&CLOCK_SYSVAR),
        Meta::signer(authority),
    ];

    Ok(build.instruction(&LOADER, &metas, &UPGRADE)?)
}

outputs! {
    /// The outputs of `program.upgrade`.
    pub(crate) struct UpgradeOutputs<'a> {
        executable_hash: &'a [u8],
        repository: &'a str,
        commit: &'a str,
    }
}

/// `BuildParams` of the verify program.
pub struct VerifyRecord;

impl ProgramAccount for VerifyRecord {
    const OWNER: Address = Address::from_str_const("verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC");
    const DISCRIMINATOR: &'static [u8] = &[0xce, 0x65, 0xc2, 0x88, 0x87, 0x71, 0x73, 0x0c];
}

/// What the authority's verify record names, or `none` when it has none.
struct RecordTexts {
    repository: alloc::string::String,
    commit: alloc::string::String,
}

impl RecordTexts {
    /// The record's program, its signer, and its version come before the repository and the commit.
    fn read(record: &Loaded<Option<VerifyRecord>>) -> Self {
        Self::parse(record).unwrap_or_else(|| Self { repository: "none".into(), commit: "none".into() })
    }

    fn parse(record: &Loaded<Option<VerifyRecord>>) -> Option<Self> {
        let data = record.data_created()?;
        let mut rest = data.get(72..)?;
        let mut text = || {
            let (len, tail) = rest.split_first_chunk::<4>()?;
            let (bytes, tail) = tail.split_at_checked(usize::try_from(u32::from_le_bytes(*len)).ok()?)?;
            rest = tail;

            core::str::from_utf8(bytes).ok().filter(|text| text.bytes().all(|byte| (b' '..=b'~').contains(&byte)))
        };
        let _version = text()?;

        Some(Self { repository: text()?.into(), commit: text()?.into() })
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(UpgradeOutputs::FIELDS, "chewing.glass/program.upgrade");
    }
}
