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
//! The loader sends the buffer's lamports to `spill`. The builder refuses a spill other than the
//! authority, so the lamports return to the signer that the message names.

use anchor_lang::prelude::*;
use intents_builder::account::{data, ProgramAccount};
use intents_builder::loader::{buffer_authority, program_data_authority, state, BUFFER_HEADER, LOADER, PROGRAM};
use intents_builder::programs::{CLOCK_SYSVAR, RENT_SYSVAR};
use intents_builder::{Build, Meta};
use pinocchio::account::AccountView;

use crate::refusal::{finish, Refusal, Stop};

/// The loader's `Upgrade`, a `u32` variant.
const UPGRADE: [u8; 4] = [3, 0, 0, 0];

/// An account of the loader. The `loader` parsers check which of its states the account holds.
pub(crate) struct LoaderState;

impl ProgramAccount for LoaderState {
    const OWNER: Address = LOADER;
    const DISCRIMINATOR: &'static [u8] = &[];
}

#[derive(Accounts)]
pub struct BuildUpgradeV1 {
    pub authority: UncheckedAccount,
    pub program: UncheckedAccount,
    pub buffer: UncheckedAccount,
    pub spill: UncheckedAccount,
    pub program_data: UncheckedAccount,
    pub verify_record: UncheckedAccount,
}

pub(crate) fn handler(ctx: &mut Context<BuildUpgradeV1>, bumps: &[u8]) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildUpgradeV1 as TryAccounts>::HEADER_SIZE, remaining, bumps)?;

    finish(upgrade(&mut build, &UpgradeAccounts::from(&ctx.accounts)), build)
}

/// The accounts that an upgrade reads, which `build_release_v1` takes too.
pub(crate) struct UpgradeAccounts<'a> {
    pub authority: &'a UncheckedAccount,
    pub program: &'a UncheckedAccount,
    pub buffer: &'a UncheckedAccount,
    pub spill: &'a UncheckedAccount,
    pub program_data: &'a UncheckedAccount,
    pub verify_record: &'a UncheckedAccount,
}

impl<'a> From<&'a BuildUpgradeV1> for UpgradeAccounts<'a> {
    fn from(accounts: &'a BuildUpgradeV1) -> Self {
        Self {
            authority: &accounts.authority,
            program: &accounts.program,
            buffer: &accounts.buffer,
            spill: &accounts.spill,
            program_data: &accounts.program_data,
            verify_record: &accounts.verify_record,
        }
    }
}

pub(crate) fn upgrade(build: &mut Build<'_>, accounts: &UpgradeAccounts<'_>) -> core::result::Result<(), Stop> {
    let authority = accounts.authority.address();

    if accounts.spill.address() != authority {
        return Err(Refusal::SpillNotAuthority.into());
    }

    let program = data::<LoaderState>(accounts.program).ok_or(Refusal::NotUpgradeable)?;
    let buffer = data::<LoaderState>(accounts.buffer).ok_or(Refusal::NotUpgradeable)?;
    let program_data = data::<LoaderState>(accounts.program_data).ok_or(Refusal::NotUpgradeable)?;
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
    let record = VerifyRecord::read(accounts.verify_record.account());

    build.output_bytes(&hash)?;
    build.output_bytes(record.repository.as_bytes())?;
    build.output_bytes(record.commit.as_bytes())?;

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

/// What the authority's verify record names, or `none` when it has none.
struct VerifyRecord {
    repository: alloc::string::String,
    commit: alloc::string::String,
}

/// `BuildParams` of the verify program.
impl ProgramAccount for VerifyRecord {
    const OWNER: Address = Address::from_str_const("verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC");
    const DISCRIMINATOR: &'static [u8] = &[0xce, 0x65, 0xc2, 0x88, 0x87, 0x71, 0x73, 0x0c];
}

impl VerifyRecord {
    /// The record's program, its signer, and its version come before the repository and the commit.
    fn read(view: &AccountView) -> Self {
        Self::parse(view).unwrap_or_else(|| Self { repository: "none".into(), commit: "none".into() })
    }

    fn parse(view: &AccountView) -> Option<Self> {
        let data = data::<Self>(view)?;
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
