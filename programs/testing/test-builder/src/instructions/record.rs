use anchor_lang::prelude::*;

/// The seed of a record, before the address of its authority.
pub const RECORD_SEED: &[u8] = b"record";

/// A value that the authority writes. A measured field of the registry's tests reads it.
#[account]
pub struct Record {
    pub value: [u8; 8],
    pub spare: [u8; 8],
}

const _: () = assert!(core::mem::size_of::<Record>() == 16);
const _: () = assert!(core::mem::align_of::<Record>() == 1);
const _: () = assert!(core::mem::offset_of!(Record, value) == 0);
const _: () = assert!(core::mem::offset_of!(Record, spare) == 8);

#[derive(Accounts)]
pub struct RecordV1 {
    pub authority: Signer,
    #[account(mut, seeds = [RECORD_SEED, authority.address().as_ref()], bump)]
    pub record: Account<Record>,
}

pub(crate) fn record(ctx: &mut Context<RecordV1>, value: u64) -> Result<()> {
    ctx.accounts.record.value = value.to_le_bytes();

    Ok(())
}
