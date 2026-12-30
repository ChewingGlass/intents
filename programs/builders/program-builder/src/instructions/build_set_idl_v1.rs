//! The IDL of a program in the program metadata program: the canonical metadata account at the PDA of
//! the program and the seed `"idl"`. `SetData` copies a buffer's bytes into it, and keeps its
//! encoding, compression, and format. The message names the SHA-256 of the bytes that it stores,
//! with that format, so a signer compares them with the file that they wrote to the buffer.
//!
//! The signer must hold the buffer's authority too. The message names the hash of the buffer's bytes
//! when it is planned, and only the buffer's authority can change those bytes before the set lands.
//!
//! A larger IDL grows the metadata account, and `SetData` adds no lamports. So the rent payer first
//! adds what the account lacks for its new size, up to `max_rent`. The runtime lets every
//! instruction under one top-level instruction grow an account by 10,240 bytes in total, so the
//! builder refuses a larger growth. When the account holds more than the rent of its new size,
//! `Trim` returns the rest to the authority. The buffer keeps its rent until its authority closes it.
//!
//! A metadata account's 96-byte header holds a discriminator, the program, an authority that is all
//! zeros when unset, the mutable and canonical flags, the seed, the encoding, the compression, the
//! format, the data source, the data length, and padding.

use alloc::format;
use alloc::string::String;

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded, ProgramAccount};
use intents_builder::loader::program_data_authority;
use intents_builder::outputs;
use intents_builder::programs::RENT_SYSVAR;
use intents_builder::{rent_exempt_minimum, Build, BuildError, Meta, RENT_PAYER};

use crate::build_upgrade_v1::LoaderState;
use crate::refusal::{finish, Refusal, Stop};

const PROGRAM_METADATA: Address = Address::from_str_const("ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S");
const HEADER_LEN: usize = 96;
const BUFFER: u8 = 1;
const METADATA: u8 = 2;
const PROGRAM: core::ops::Range<usize> = 1..33;
const AUTHORITY: core::ops::Range<usize> = 33..65;
const MUTABLE: usize = 65;
const CANONICAL: usize = 66;
const ENCODING: core::ops::Range<usize> = 83..86;
/// `SetData`, then the encoding, the compression, the format, and a direct data source, which takes
/// the bytes from the buffer.
const SET_DATA: u8 = 3;
const DIRECT: u8 = 0;
const TRIM: u8 = 5;
/// The runtime's `MAX_PERMITTED_DATA_INCREASE`. Every instruction under one top-level instruction
/// together grows an account by at most this, so an `Extend` in the same build cannot raise it.
const MAX_GROWTH: usize = 10_240;

/// A buffer or a metadata account. The first byte says which. The handler checks the kind of a
/// metadata account together with its program and its mutable flag.
pub struct MetadataState;

impl ProgramAccount for MetadataState {
    const OWNER: Address = PROGRAM_METADATA;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// A buffer of the program metadata program.
pub struct PmpBuffer;

impl ProgramAccount for PmpBuffer {
    const OWNER: Address = PROGRAM_METADATA;
    const DISCRIMINATOR: &'static [u8] = &[BUFFER];
}

#[derive(Accounts)]
pub struct BuildSetIdlV1 {
    pub authority: AddressOnly,
    pub program: AddressOnly,
    pub buffer: Loaded<PmpBuffer>,
    /// A program can have no IDL yet.
    pub metadata: Loaded<Option<MetadataState>>,
    pub program_data: Loaded<Option<LoaderState>>,
}

pub(crate) fn handler(ctx: &mut Context<BuildSetIdlV1>, max_rent: Option<u64>, bumps: &[u8]) -> Result<()> {
    let mut build = Build::from_context(ctx, bumps)?;

    let accounts = &ctx.accounts;
    let set_idl_accounts = SetIdlAccounts {
        authority: &accounts.authority,
        program: &accounts.program,
        buffer: &accounts.buffer,
        metadata: &accounts.metadata,
        program_data: &accounts.program_data,
    };

    finish(set_idl(&mut build, &set_idl_accounts, max_rent), build)
}

/// The accounts that an IDL set reads, which `build_release_v1` takes too.
pub(crate) struct SetIdlAccounts<'a> {
    pub authority: &'a Address,
    pub program: &'a Address,
    pub buffer: &'a Loaded<PmpBuffer>,
    pub metadata: &'a Loaded<Option<MetadataState>>,
    pub program_data: &'a Loaded<Option<LoaderState>>,
}

/// The authority is the metadata account's own, or the program's upgrade authority for a canonical
/// account, as the program metadata program decides.
pub(crate) fn set_idl(
    build: &mut Build<'_>,
    accounts: &SetIdlAccounts<'_>,
    max_rent: Option<u64>,
) -> core::result::Result<(), Stop> {
    let metadata = accounts.metadata.data_created().ok_or(Refusal::NotMetadata)?;
    let buffer = accounts.buffer.data()?;
    let names_program = metadata.get(PROGRAM) == Some(accounts.program.as_ref());

    if metadata.first() != Some(&METADATA) || !names_program || metadata.get(MUTABLE) != Some(&1) {
        return Err(Refusal::NotMetadata.into());
    }

    let own_authority = metadata.get(AUTHORITY) == Some(accounts.authority.as_ref());
    let upgrade_authority = metadata.get(CANONICAL) == Some(&1) && upgrades(accounts);

    if !own_authority && !upgrade_authority {
        return Err(Refusal::NotTheAuthority.into());
    }

    if buffer.get(AUTHORITY) != Some(accounts.authority.as_ref()) {
        return Err(Refusal::BufferAuthority.into());
    }

    let idl = buffer.get(HEADER_LEN..).ok_or(Refusal::NotMetadata)?;

    if idl.is_empty() {
        return Err(Refusal::EmptyIdl.into());
    }

    let [encoding, compression, format] =
        *metadata.get(ENCODING).and_then(|bytes| bytes.first_chunk::<3>()).ok_or(Refusal::NotMetadata)?;
    let resize = Resize::within_limits(accounts.metadata, metadata.len(), idl.len(), max_rent)?;

    let idl_hash = solana_sha256_hasher::hashv(&[idl]).to_bytes();
    build.outputs(&SetIdlOutputs { idl_hash: &idl_hash, format: &describe(encoding, compression, format) })?;

    if resize.rent_to_add > 0 {
        build.transfer_lamports(&RENT_PAYER, accounts.metadata.address(), resize.rent_to_add)?;
    }

    let metas = [
        Meta::writable(accounts.metadata.address()),
        Meta::signer(accounts.authority),
        // The upstream IDL marks the buffer writable. `processor/set_data.rs` only reads it.
        Meta::readonly(accounts.buffer.address()),
        Meta::readonly(accounts.program),
        Meta::readonly(accounts.program_data.address()),
    ];
    build.instruction(&PROGRAM_METADATA, &metas, &[SET_DATA, encoding, compression, format, DIRECT])?;

    if resize.holds_spare_rent {
        trim(build, accounts)?;
    }

    Ok(())
}

/// The rent change of a set whose growth fits one transaction and whose rent fits the cap.
struct Resize {
    rent_to_add: u64,
    holds_spare_rent: bool,
}

impl Resize {
    /// An absent `max_rent` adds no rent.
    fn within_limits(
        metadata: &Loaded<Option<MetadataState>>,
        current_len: usize,
        idl_len: usize,
        max_rent: Option<u64>,
    ) -> core::result::Result<Self, Stop> {
        let new_len = HEADER_LEN.checked_add(idl_len).ok_or(BuildError::TooLarge)?;

        if new_len.saturating_sub(current_len) > MAX_GROWTH {
            return Err(Refusal::GrowsTooMuch.into());
        }

        let minimum = rent_exempt_minimum(u64::try_from(new_len).map_err(|_| BuildError::TooLarge)?)?;
        // allow-account-check: the rent of the new size counts the lamports that the account holds
        let held = metadata.lamports();
        let rent_to_add = minimum.saturating_sub(held);

        if rent_to_add > max_rent.unwrap_or(0) {
            return Err(Refusal::RentAboveCap.into());
        }

        Ok(Self { rent_to_add, holds_spare_rent: held > minimum })
    }
}

/// `Trim` returns the lamports above the rent of the stored IDL to the authority.
fn trim(build: &mut Build<'_>, accounts: &SetIdlAccounts<'_>) -> core::result::Result<(), Stop> {
    let metas = [
        Meta::writable(accounts.metadata.address()),
        Meta::signer(accounts.authority),
        Meta::readonly(accounts.program),
        Meta::readonly(accounts.program_data.address()),
        Meta::writable(accounts.authority),
        Meta::readonly(&RENT_SYSVAR),
    ];

    Ok(build.instruction(&PROGRAM_METADATA, &metas, &[TRIM])?)
}

outputs! {
    /// The outputs of `program.setIdl`.
    pub(crate) struct SetIdlOutputs<'a> {
        idl_hash: &'a [u8],
        format: &'a str,
    }
}

fn upgrades(accounts: &SetIdlAccounts<'_>) -> bool {
    accounts
        .program_data
        .data_created()
        .is_some_and(|data| program_data_authority(&data) == Some(accounts.authority.as_array()))
}

/// The stored bytes' format, encoding and compression, such as `json/utf8/zlib`. Each word names one
/// value of one field, so the text names each combination once. The common forms are plain tokens,
/// so the text prints them without quotes.
fn describe(encoding: u8, compression: u8, format: u8) -> String {
    let word = |words: &[&'static str], value: u8| words.get(usize::from(value)).copied();
    let format = word(&["no format", "json", "yaml", "toml"], format).unwrap_or("unknown format");
    let encoding = word(&["no encoding", "utf8", "base58", "base64"], encoding).unwrap_or("unknown encoding");
    let compression = word(&["uncompressed", "gzip", "zlib"], compression).unwrap_or("unknown compression");

    format!("{format}/{encoding}/{compression}")
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(SetIdlOutputs::FIELDS, "solana.org/program.setIdl");
    }
}
