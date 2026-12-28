use anchor_lang::prelude::*;
use intents_builder::account::SolPayer;
use intents_spec::invocation::execute_args::OWN_SCOPE_POSITION;

use crate::intent_args::{AccountCount, AccountSlot, ChainedInput, LabelHints};
use crate::verify;

/// `verify::execute` reads the remaining accounts through each step's `accounts`.
#[derive(Accounts)]
pub struct Execute {
    #[account(mut)]
    pub fee_payer: Signer,
    /// Each step names it as its rent payer.
    pub rent_payer: SolPayer,
    pub system_program: Program<System>,
}

/// Where a call with a principal passes the principal's own scope.
pub const OWN_SCOPE: AccountSlot = AccountSlot::new(OWN_SCOPE_POSITION);

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ExecuteArgs<'a> {
    pub steps: Vec<StepArgs<'a>>,
    /// The Unix time after which `execute` refuses to run.
    pub expires_at: u64,
    /// The start of the validity window. Only `check_render` and `check_direct` read it.
    pub issued_at: u64,
    /// The account whose governing scope supplies the guards and that pays the relay fee. Its own
    /// scope is the remaining account at [`OWN_SCOPE`].
    pub principal: Option<AccountSlot>,
    /// Lamports from the principal to the fee payer, paid after the after hooks.
    pub relay_fee: Option<u64>,
    /// One entry for each guard of the principal's governing scope, in scope order.
    pub guards: Vec<GuardArgs<'a>>,
    /// The text checks read its entries. `execute` reads only its book, for an `in label book` limit.
    pub labels: Option<LabelHints<'a>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct GuardArgs<'a> {
    /// The guard's counter in the remaining accounts. The guard program must own it.
    pub counter: AccountSlot,
    /// The positions of the accounts that the guard reads after the tracked accounts.
    pub tail: &'a [u8],
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct StepArgs<'a> {
    /// The intent in its compact binary form, with its private inputs blanked.
    pub intent: &'a [u8],
    /// The interface's outputs in borsh. The step fails when the build's outputs differ.
    pub outputs: &'a [u8],
    /// The bytes that a builder call passes as `{builder.bumps}`: the count of the accounts that sign
    /// the call, then the choices that the builder made in the simulation.
    pub builder_stated: &'a [u8],
    /// The most that the rent payer spends on new accounts in this step.
    pub rent_cap: u64,
    /// The position of each account of the step in the remaining accounts: the two indexes and the
    /// two versions, `chain_len` accounts, any other account that the step reads, four document
    /// accounts for each of `nested_calls`, then `builder_program_data` accounts. A position may repeat.
    pub accounts: &'a [u8],
    /// The implementation's table and a builder's last `MoreAccounts` round.
    pub chain_len: AccountCount,
    /// `IndexedInstructions` over the step's accounts. A remote or a shielded recipe supplies its
    /// instructions here. It is empty for any other recipe.
    pub supplied: &'a [u8],
    /// The `execute` that the step stores, or each one that it approves, in the order of the intent
    /// outputs (`intents_spec::invocation::nested_call::NestedCalls`).
    pub nested_calls: &'a [u8],
    /// The program data accounts that end the step's accounts, which approve the builder's pin.
    pub builder_program_data: AccountCount,
    /// The inputs that read a measured output of an earlier step, in ascending order of the input.
    pub chained: Option<&'a [ChainedInput]>,
}

/// The fields of a [`StepArgs`] that a direct op holds too. A direct op supplies no instruction,
/// reads no earlier step and has no rent cap, so its step is only these.
#[derive(Clone, Copy, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct StepCore<'a> {
    pub intent: &'a [u8],
    pub outputs: &'a [u8],
    pub builder_stated: &'a [u8],
    pub accounts: &'a [u8],
    pub chain_len: AccountCount,
    pub nested_calls: &'a [u8],
    pub builder_program_data: AccountCount,
}

impl<'a> StepArgs<'a> {
    pub fn core(&self) -> StepCore<'a> {
        let Self { intent, outputs, builder_stated, accounts, chain_len, nested_calls, builder_program_data, .. } =
            *self;

        StepCore { intent, outputs, builder_stated, accounts, chain_len, nested_calls, builder_program_data }
    }
}

pub fn execute(ctx: &mut Context<Execute>, args: ExecuteArgs<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();

    verify::execute(&ctx.accounts, remaining, &args)
}

#[cfg(test)]
mod tests {
    use anchor_lang::{wincode, InstructionData, BORSH_CONFIG};
    use intents_spec::invocation::execute_args::{self as view, ExecuteArgsView, LabelHintsView};
    use intents_spec::wire::{Index, PodU16};

    use super::*;

    #[test]
    fn the_execute_view_reads_what_anchor_writes() {
        let entries = [PodU16::new(3), PodU16::new(4)];
        let chained = [view::ChainedInputV1 { input: Index::new(3), step: Index::new(0), output: Index::new(1) }];
        let step = view::StepView {
            intent: b"intent",
            outputs: b"out",
            builder_stated: &[1, 2],
            rent_cap: 5,
            accounts: &[0, 1, 2],
            chain_len: view::AccountCount::new(1),
            supplied: &[],
            nested_calls: &[7, 8],
            builder_program_data: view::AccountCount::new(2),
            chained: Some(&chained),
        };
        let written = ExecuteArgsView {
            steps: alloc::vec![step],
            expires_at: 6,
            issued_at: 7,
            principal: Some(view::AccountSlot::new(8)),
            relay_fee: Some(9),
            guards: alloc::vec![view::GuardView { counter: view::AccountSlot::new(10), tail: &[11, 12] }],
            labels: Some(LabelHintsView { book: intents_spec::Address([13; 32]), entries: &entries }),
        };
        let data = written.instruction_data().unwrap();
        let body = &data[8..];
        let args: ExecuteArgs<'_> = wincode::config::deserialize_exact(body, BORSH_CONFIG).unwrap();

        assert_eq!(crate::instruction::Execute { args }.data(), data);
        assert_eq!(ExecuteArgsView::parse(body), Ok(written));
    }
}
