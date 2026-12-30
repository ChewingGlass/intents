//! A builder that the tests of the builder library and the planner call. The first round asks for
//! [`EXTRA_ACCOUNT`], as a real builder asks for accounts that depend on data, such as the accounts
//! of a transfer hook. The second round returns a System transfer of `amount` from `from` to `to`.
//! An amount of zero is refused. `record_v1` writes a value that a measured field reads.
//! `log_accounts_v1` logs each account that a call passes it.

use anchor_lang::prelude::*;

mod instructions;

pub use instructions::*;

declare_id!("4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS");

/// The account that the first round asks for.
pub const EXTRA_ACCOUNT: Address = Address::from_str_const("DB9QdA21RvPVZzgtB7Pq8n7jDFckv4rc2bRpmegXiQSZ");

#[program]
pub mod test_builder {
    use super::*;

    pub fn build_transfer_v1(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
        instructions::transfer::build_transfer(ctx, args)
    }

    /// The rent payer funds an account of the builder at a seed of `from`, when it does not exist
    /// yet, then `from` transfers `amount`. A round asks for that account.
    pub fn build_paid_transfer_v1(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
        instructions::transfer::build_paid_transfer(ctx, args)
    }

    /// A transfer that also names `from` where it does not sign.
    pub fn build_named_twice_transfer_v1(
        ctx: &mut Context<BuildTransferV1>,
        args: BuildTransferV1Args<'_>,
    ) -> Result<()> {
        instructions::named_twice::build_named_twice_transfer(ctx, args)
    }

    /// A transfer that names `from` without the signer role.
    pub fn build_unsigned_transfer_v1(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
        instructions::named_twice::build_unsigned_transfer(ctx, args)
    }

    /// One call of `program` with any data, and one empty string output. A hostile builder of a
    /// proposal can return such a call.
    pub fn build_call_v1(ctx: &mut Context<BuildCallV1>, args: BuildCallV1Args<'_>) -> Result<()> {
        instructions::call::build_call(ctx, args)
    }

    pub fn note_v1(_ctx: &mut Context<NoteV1>) -> Result<()> {
        Ok(())
    }

    pub fn log_accounts_v1(ctx: &mut Context<LogAccountsV1>) -> Result<()> {
        instructions::log_accounts::log_accounts(ctx)
    }

    /// One call of `log_accounts_v1` that names `from` and `to` in turn, `count` times in all.
    pub fn build_logged_call_v1(ctx: &mut Context<BuildTransferV1>, args: BuildLoggedCallV1Args<'_>) -> Result<()> {
        instructions::log_accounts::build_logged_call(ctx, args)
    }

    /// Writes `value` to the authority's record, an account that the tests create.
    pub fn record_v1(ctx: &mut Context<RecordV1>, value: u64) -> Result<()> {
        instructions::record::record(ctx, value)
    }
}
