//! A vote on a stored transaction: an approval or an execution. Both votes on a vault transaction
//! output what the transaction calls (`intents_engine::intent_output`), which the registry compares
//! with the nested intent of the text. They also output the expiry and the rent cap of the stored
//! `execute`. Both votes on a config transaction output the change in words.
//! A stored transaction that loads keys from lookup tables takes a `MoreAccounts` round for them.

use alloc::vec::Vec;
use core::ops::RangeInclusive;

use anchor_lang::prelude::*;
use intents_builder::account::{self, AddressOnly, Loaded};
use intents_builder::outputs;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use crate::batch::{Batch, BatchTransaction};
use crate::config::{ConfigTransaction, MembersChange};
use crate::refusal::{finish, Refusal, Stop};
use crate::review::Review;
use crate::squads::{
    fields, multisig_len, settings, Multisig, Proposal, Settings, SquadsSigners, StoredTransaction, VaultTransaction,
    ACTIVE, APPROVED, BATCH_EXECUTE_TRANSACTION, CONFIG_TRANSACTION_EXECUTE, EXECUTE, PROPOSAL_APPROVE_DATA,
    SEED_PREFIX, SEED_PROPOSAL, SEED_TRANSACTION, SQUADS, VAULT_TRANSACTION_EXECUTE, VOTE,
};
use crate::vault_execute::{StoredCalls, StoredForm};

/// The accounts of an approval and an execution. Every vote's arguments start with the index.
#[derive(Accounts)]
#[instruction(_transaction_index: u64)]
pub struct BuildVoteV1 {
    pub multisig: Loaded<Multisig>,
    pub member: AddressOnly,
    #[account(
        seeds = [SEED_PREFIX, multisig.address().as_ref(), SEED_TRANSACTION, &_transaction_index.to_le_bytes()],
        bump,
        seeds::program = SQUADS,
    )]
    pub transaction: Loaded<StoredTransaction>,
    #[account(
        seeds = [
            SEED_PREFIX,
            multisig.address().as_ref(),
            SEED_TRANSACTION,
            &_transaction_index.to_le_bytes(),
            SEED_PROPOSAL,
        ],
        bump,
        seeds::program = SQUADS,
    )]
    pub proposal: Loaded<Proposal<'static>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildVoteV1Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

/// The arguments of `BuildVoteV1Args`, and `transaction_number`, the place in the batch of the
/// transaction to execute.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildExecuteBatchV1Args<'a> {
    pub transaction_index: u64,
    pub transaction_number: u32,
    pub bumps: &'a [u8],
}

/// The arguments of `BuildVoteV1Args`, and the places in the batch of the first and the last
/// transaction that the approval states.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildApproveBatchV1Args<'a> {
    pub transaction_index: u64,
    pub first: u32,
    pub last: u32,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildVoteV1>, vote: Vote, args: BuildVoteV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let accounts = &ctx.accounts;
    finish(Ballot { vote, accounts }.build(&mut build), build)
}

#[derive(Clone, Copy)]
pub(crate) enum Vote {
    ApproveTransaction,
    ExecuteTransaction,
    /// A part of an approval, which states the transactions `first..=last`. The part that states the
    /// last transaction of the batch casts the vote.
    ApproveBatch {
        first: u32,
        last: u32,
    },
    /// An execution of one transaction of a batch, which must be the next one.
    ExecuteBatch {
        number: u32,
    },
    ApproveConfig,
    ExecuteConfig,
}

/// A vote and its accounts.
struct Ballot<'a> {
    vote: Vote,
    accounts: &'a BuildVoteV1,
}

impl Ballot<'_> {
    fn build(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let multisig = self.accounts.multisig.data()?;
        let settings = settings(&multisig)?;
        self.check(&settings)?;

        match self.vote {
            Vote::ApproveTransaction | Vote::ExecuteTransaction => self.build_transaction(build),
            Vote::ApproveBatch { first, last } => self.build_batch_approval(build, first..=last),
            Vote::ExecuteBatch { number } => self.build_batch_execution(build, number),
            Vote::ApproveConfig | Vote::ExecuteConfig => self.build_config(build, &settings),
        }
    }

    /// Squads executes a stale vault transaction, but refuses a stale config transaction.
    fn check(&self, settings: &Settings<'_>) -> core::result::Result<(), Stop> {
        let data = self.accounts.proposal.data()?;
        let proposal = Proposal::read(&data)?;
        let member = self.accounts.member.address();

        match self.vote {
            Vote::ApproveTransaction | Vote::ApproveBatch { .. } | Vote::ApproveConfig => {
                approvable(settings, &proposal, member)
            }
            Vote::ExecuteTransaction | Vote::ExecuteBatch { .. } => executable(settings, &proposal, member),
            Vote::ExecuteConfig => {
                executable(settings, &proposal, member)?;
                not_stale(settings, &proposal)
            }
        }
    }

    /// Both votes state what the transaction calls. Only the execution names its accounts.
    fn build_transaction(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let data = account::data::<VaultTransaction>(&self.accounts.transaction).ok_or(Refusal::NotSquads)?;
        let stored = VaultTransaction::read(fields(&data))?;
        let vault = stored.vault()?;

        let forms = StoredForm::read_all(build, &[stored.message], &vault)?;
        let calls = StoredCalls::of(&forms)?;
        let transaction = *calls.transactions.first().ok_or(Refusal::BadAccount)?;
        let outputs = TransactionOutputs { transaction, expires_at: calls.expires_at, rent_cap: calls.rent_cap };
        build.outputs(&outputs)?;

        if matches!(self.vote, Vote::ApproveTransaction) {
            return self.emit(build, &[]);
        }

        let signers = SquadsSigners::new(vault, self.accounts.transaction.address(), stored.ephemeral_bumps)?;
        let metas = execute_metas(&forms, &signers)?;

        self.emit(build, &metas)
    }

    /// Both votes state the change in words. Only the execution pays for an added member.
    fn build_config(&self, build: &mut Build<'_>, settings: &Settings<'_>) -> core::result::Result<(), Stop> {
        let data = account::data::<ConfigTransaction>(&self.accounts.transaction).ok_or(Refusal::NotSquads)?;
        let stored = ConfigTransaction::read(&data)?;
        build.outputs(&ConfigOutputs { change: &stored.change })?;

        if matches!(self.vote, Vote::ApproveConfig) {
            return self.emit(build, &[]);
        }

        self.emit(build, &config_funding(self.accounts, settings, stored.members_change)?)
    }

    /// The review records the stated transactions, and fails unless the member already read the ones
    /// before them. So the part that states the last transaction can cast the vote.
    fn build_batch_approval(
        &self,
        build: &mut Build<'_>,
        stated: RangeInclusive<u32>,
    ) -> core::result::Result<(), Stop> {
        let data = account::data::<Batch>(&self.accounts.transaction).ok_or(Refusal::NotSquads)?;
        let batch = Batch::read(&data)?;

        if stated.is_empty() {
            return Err(Refusal::NothingLeft.into());
        }

        let transactions = batch.transactions(build, stated.clone())?;
        let messages =
            transactions.iter().map(BatchTransaction::message).collect::<core::result::Result<Vec<_>, _>>()?;
        let forms = StoredForm::read_all(build, &messages, &batch.vault()?)?;

        let calls = StoredCalls::of(&forms)?;
        let outputs = BatchApprovalOutputs {
            size: batch.size,
            transactions: calls.transactions,
            expires_at: calls.expires_at,
            rent_cap: calls.rent_cap,
        };
        build.outputs(&outputs)?;

        let review = Review::of(build, self.accounts.proposal.address(), self.accounts.member.address())?;
        review.record(build, stated.clone())?;

        if *stated.end() == batch.size {
            self.emit(build, &[])?;
            review.close(build)?;
        }

        Ok(())
    }

    /// Squads executes the transactions in order, so `number` must be the next one.
    fn build_batch_execution(&self, build: &mut Build<'_>, number: u32) -> core::result::Result<(), Stop> {
        let data = account::data::<Batch>(&self.accounts.transaction).ok_or(Refusal::NotSquads)?;
        let batch = Batch::read(&data)?;

        if number != batch.next_to_execute().ok_or(Refusal::NothingLeft)? {
            return Err(Refusal::NotNextNumber.into());
        }

        let transactions = batch.transactions(build, number..=number)?;
        let transaction = transactions.first().ok_or(Refusal::NothingLeft)?;
        let vault = batch.vault()?;
        let forms = StoredForm::read_all(build, &[transaction.message()?], &vault)?;

        let calls = StoredCalls::of(&forms)?;
        let outputs = BatchExecutionOutputs {
            transactions: calls.transactions,
            expires_at: calls.expires_at,
            rent_cap: calls.rent_cap,
        };
        build.outputs(&outputs)?;

        let signers = SquadsSigners::new(vault, self.accounts.transaction.address(), transaction.ephemeral_bumps()?)?;
        let metas = execute_metas(&forms, &signers)?;
        let optional: Vec<Meta> = core::iter::once(Meta::readonly(&transaction.address)).chain(metas).collect();

        self.emit(build, &optional)
    }

    /// The vote's Squads instruction, with `optional` after its fixed accounts. A vault transaction's
    /// execution names the stored message's keys, and a config transaction's execution its funding.
    fn emit(&self, build: &mut Build<'_>, optional: &[Meta]) -> core::result::Result<(), Stop> {
        let multisig = self.accounts.multisig.address();
        let member = self.accounts.member.address();
        let proposal = self.accounts.proposal.address();
        let transaction = self.accounts.transaction.address();
        let (fixed, data): (Vec<Meta>, &[u8]) = match self.vote {
            Vote::ApproveTransaction | Vote::ApproveBatch { .. } | Vote::ApproveConfig => (
                alloc::vec![Meta::readonly(multisig), Meta::writable_signer(member), Meta::writable(proposal)],
                &PROPOSAL_APPROVE_DATA,
            ),
            Vote::ExecuteTransaction => (
                alloc::vec![
                    Meta::readonly(multisig),
                    Meta::writable(proposal),
                    Meta::readonly(transaction),
                    Meta::signer(member),
                ],
                &VAULT_TRANSACTION_EXECUTE,
            ),
            Vote::ExecuteBatch { .. } => (
                alloc::vec![
                    Meta::readonly(multisig),
                    Meta::signer(member),
                    Meta::writable(proposal),
                    Meta::writable(transaction),
                ],
                &BATCH_EXECUTE_TRANSACTION,
            ),
            Vote::ExecuteConfig => (
                alloc::vec![
                    Meta::writable(multisig),
                    Meta::signer(member),
                    Meta::writable(proposal),
                    Meta::readonly(transaction),
                ],
                &CONFIG_TRANSACTION_EXECUTE,
            ),
        };
        let metas: Vec<Meta> = fixed.into_iter().chain(optional.iter().copied()).collect();

        Ok(build.instruction(&SQUADS, &metas, data)?)
    }
}

/// The optional payer and System program of `config_transaction_execute`. Squads takes them only
/// for actions that add a member, and grows the multisig from the payer only when the members do not
/// fit. The rent payer funds that growth, and the member stands as the payer when nothing grows,
/// because the planner refuses a rent payer that funds no account.
fn config_funding(
    accounts: &BuildVoteV1,
    settings: &Settings<'_>,
    change: MembersChange,
) -> core::result::Result<Vec<Meta>, Stop> {
    if change.added == 0 {
        return Ok(Vec::new());
    }

    let needed_len = multisig_len(change.members_after(settings.members.len()));
    let payer = match needed_len > accounts.multisig.data()?.len() {
        true => Meta::rent_payer(),
        false => Meta::writable_signer(accounts.member.address()),
    };

    Ok(alloc::vec![payer, Meta::readonly(&SYSTEM)])
}

/// The member votes and did not approve yet, and the proposal takes votes. Squads refuses a second
/// approval by one member.
fn approvable(settings: &Settings<'_>, proposal: &Proposal<'_>, member: &Address) -> core::result::Result<(), Stop> {
    if settings.permissions_of(member.as_array()) & VOTE == 0 {
        return Err(Refusal::NotAVoter.into());
    }

    if proposal.status != ACTIVE {
        return Err(Refusal::NotActive.into());
    }

    not_stale(settings, proposal)?;

    match proposal.approved.contains(member.as_array()) {
        true => Err(Refusal::AlreadyVoted.into()),
        false => Ok(()),
    }
}

/// No later change of the multisig made the proposal stale.
fn not_stale(settings: &Settings<'_>, proposal: &Proposal<'_>) -> core::result::Result<(), Stop> {
    match proposal.transaction_index > settings.stale_transaction_index {
        true => Ok(()),
        false => Err(Refusal::Stale.into()),
    }
}

/// The member executes, the proposal is approved, and the time lock has passed since the approval.
fn executable(settings: &Settings<'_>, proposal: &Proposal<'_>, member: &Address) -> core::result::Result<(), Stop> {
    if settings.permissions_of(member.as_array()) & EXECUTE == 0 {
        return Err(Refusal::NotAnExecutor.into());
    }

    let approved_at = match (proposal.status, proposal.status_since) {
        (APPROVED, Some(approved_at)) => approved_at,
        _ => return Err(Refusal::NotApproved.into()),
    };

    if Clock::get()?.unix_timestamp.saturating_sub(approved_at) < i64::from(settings.time_lock) {
        return Err(Refusal::TimeLocked.into());
    }

    Ok(())
}

outputs! {
    /// The outputs of `multisig.approve` and `multisig.execute`.
    struct TransactionOutputs {
        transaction: [u8; 32],
        expires_at: Option<u64>,
        rent_cap: Option<u64>,
    }
}

outputs! {
    /// The outputs of `multisig.approveBatch`.
    struct BatchApprovalOutputs {
        size: u32,
        transactions: Vec<[u8; 32]>,
        expires_at: Option<u64>,
        rent_cap: Option<u64>,
    }
}

outputs! {
    /// The outputs of `multisig.executeBatch`.
    struct BatchExecutionOutputs {
        transactions: Vec<[u8; 32]>,
        expires_at: Option<u64>,
        rent_cap: Option<u64>,
    }
}

outputs! {
    /// The outputs of `multisig.approveConfig` and `multisig.executeConfig`.
    struct ConfigOutputs<'a> {
        change: &'a str,
    }
}

/// The accounts that Squads needs to execute `forms`.
fn execute_metas(forms: &[StoredForm<'_>], signers: &SquadsSigners) -> core::result::Result<Vec<Meta>, Refusal> {
    forms
        .iter()
        .map(|form| form.execute_metas(signers))
        .collect::<core::result::Result<Vec<_>, _>>()
        .map(|metas| metas.concat())
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(TransactionOutputs::FIELDS, "chewing.glass/multisig.approve");
        assert_outputs(TransactionOutputs::FIELDS, "chewing.glass/multisig.execute");
        assert_outputs(BatchApprovalOutputs::FIELDS, "chewing.glass/multisig.approveBatch");
        assert_outputs(BatchExecutionOutputs::FIELDS, "chewing.glass/multisig.executeBatch");
        assert_outputs(ConfigOutputs::FIELDS, "chewing.glass/multisig.approveConfig");
        assert_outputs(ConfigOutputs::FIELDS, "chewing.glass/multisig.executeConfig");
    }
}
