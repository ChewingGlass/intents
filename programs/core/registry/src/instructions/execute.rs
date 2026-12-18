use anchor_lang::prelude::*;

use crate::intent_args::{AccountCount, EncodedNestedIntents};
use crate::verify;

/// `verify::execute` reads the remaining accounts through each step's `accounts`.
#[derive(Accounts)]
pub struct Execute {
    #[account(mut)]
    pub fee_payer: Signer,
    /// Address only. Each step names it as its rent payer.
    pub rent_payer: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ExecuteArgs<'a> {
    pub steps: Vec<StepArgs<'a>>,
    /// The Unix time after which `execute` refuses to run.
    pub expires_at: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct StepArgs<'a> {
    /// The intent in its compact binary form, with its private inputs blanked.
    pub intent: &'a [u8],
    /// The interface's outputs in borsh. The step fails when the build's outputs differ.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    /// The most that the rent payer spends on new accounts in this step.
    pub rent_cap: u64,
    /// The position of each account of the step in the remaining accounts: the two indexes and the
    /// two versions, `chain_len` accounts, any other account that the step reads, then the nested
    /// intents' accounts and `builder_program_data` accounts. A position may repeat across steps.
    pub accounts: &'a [u8],
    /// The implementation's table and a builder's last `MoreAccounts` round.
    pub chain_len: AccountCount,
    /// `IndexedInstructions` over the step's accounts. A remote or a shielded recipe supplies its
    /// instructions here, and a builder whose result does not fit return data names its hash.
    pub supplied: &'a [u8],
    /// The output intents and the stated intent of a Squads step.
    pub nested: EncodedNestedIntents<'a>,
    /// The program data accounts that end the step's accounts, which approve the builder's pin.
    pub builder_program_data: AccountCount,
}

pub fn execute(ctx: &mut Context<Execute>, args: ExecuteArgs<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();

    verify::execute(&ctx.accounts, &remaining, &args)
}
