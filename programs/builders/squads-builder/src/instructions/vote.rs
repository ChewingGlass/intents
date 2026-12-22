//! A vote on a stored transaction: an approval, a rejection, a cancellation or an execution. A vault
//! transaction's approval outputs what the transaction calls (`intents_engine::intent_output`), which
//! the registry compares with the nested intent of the text. It also outputs the expiry and the rent
//! cap of the stored `execute`. A config transaction's approval and execution output the change in
//! words. A rejection and a cancellation output nothing: each names the proposal by its multisig and
//! index, and authorizes nothing that the transaction holds, so it reads neither kind of transaction.
//! A vault transaction's execution outputs nothing: the approvals bind what it runs.
//! A stored transaction that loads keys from lookup tables takes a `MoreAccounts` round for them.

use alloc::vec::Vec;
use core::ops::RangeInclusive;

use anchor_lang::prelude::*;
use intents_builder::account::{self, AccountData, AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use crate::batch::{Batch, BatchTransaction};
use crate::config::{ConfigTransaction, MembersChange};
use crate::message::LoadedMessage;
use crate::refusal::{finish, Refusal, Stop};
use crate::review::Review;
use crate::squads::{
    multisig_len, Multisig, Proposal, Reader, Settings, SquadsSigners, StoredTransaction, VaultTransaction, ACTIVE,
    APPROVED, BATCH_EXECUTE_TRANSACTION, CONFIG_TRANSACTION_EXECUTE, EXECUTE, PROPOSAL_APPROVE, PROPOSAL_CANCEL,
    PROPOSAL_REJECT, SQUADS, VAULT_TRANSACTION_EXECUTE, VOTE,
};
use crate::vault_execute::{bounds_outputs, StoredForm, VaultExecute};

/// The accounts of an approval, a rejection, a cancellation and an execution.
#[derive(Accounts)]
pub struct BuildVoteV1 {
    pub multisig: Loaded<Settings<'static>>,
    pub member: AddressOnly,
    pub transaction: Loaded<StoredTransaction>,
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
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildVoteV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(vote.build(&mut build, &ctx.accounts, args.transaction_index), build)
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
    /// A rejection of a vault or a config transaction.
    Reject,
    /// A cancellation of an approved vault or config transaction.
    Cancel,
}

impl Vote {
    fn build(
        self,
        build: &mut Build<'_>,
        accounts: &BuildVoteV1,
        transaction_index: u64,
    ) -> core::result::Result<(), Stop> {
        let multisig = accounts.multisig.data()?;
        let proposal_data = accounts.proposal.data()?;
        let settings = Multisig::read(&multisig, accounts.member.address())?;
        let proposal = Proposal::read(&proposal_data)?;
        let ours = |key: &[u8; 32]| key == accounts.multisig.address().as_array();
        require_ours(ours(proposal.multisig) && proposal.transaction_index == transaction_index)?;

        let member = accounts.member.address().as_array();

        match self {
            Self::ApproveTransaction | Self::ApproveBatch { .. } | Self::ApproveConfig => {
                approvable(&settings, &proposal, transaction_index)?;
                not_cast(proposal.approved, member)?;
            }
            Self::Reject => {
                approvable(&settings, &proposal, transaction_index)?;
                not_cast(proposal.rejected, member)?;
            }
            Self::Cancel => {
                cancellable(&settings, &Settings::read(&multisig)?, &proposal, member, proposal_data.len())?
            }
            Self::ExecuteTransaction | Self::ExecuteBatch { .. } => executable(&settings, &proposal)?,
            Self::ExecuteConfig => {
                executable(&settings, &proposal)?;

                if transaction_index <= settings.stale_transaction_index {
                    return Err(Refusal::Stale.into());
                }
            }
        }

        match self {
            Self::Reject | Self::Cancel => self.emit(build, accounts, &[]),
            Self::ApproveTransaction | Self::ExecuteTransaction => {
                let data = account::data::<VaultTransaction>(&accounts.transaction).ok_or(Refusal::NotSquads)?;
                let stored = VaultTransaction::read(Reader::fields(&data))?;
                require_ours(ours(stored.multisig) && stored.index == transaction_index)?;

                self.build_transaction(build, accounts, &stored)
            }
            Self::ApproveBatch { first, last } => {
                let data = batch_data(accounts)?;
                let batch = Batch::read(&data)?;
                batch.require(accounts.multisig.address(), transaction_index)?;

                self.build_batch_approval(build, accounts, &batch, first..=last)
            }
            Self::ExecuteBatch { number } => {
                let data = batch_data(accounts)?;
                let batch = Batch::read(&data)?;
                batch.require(accounts.multisig.address(), transaction_index)?;

                self.build_batch_execution(build, accounts, &batch, number)
            }
            Self::ApproveConfig | Self::ExecuteConfig => {
                let data = account::data::<ConfigTransaction>(&accounts.transaction).ok_or(Refusal::NotSquads)?;
                let stored = ConfigTransaction::read(&data)?;
                require_ours(ours(stored.multisig) && stored.index == transaction_index)?;
                build.output_bytes(stored.change.as_bytes())?;

                let funding = match self {
                    Self::ExecuteConfig => {
                        config_funding(&settings, multisig.len(), stored.members_change, accounts.member.address())
                    }
                    Self::ApproveTransaction
                    | Self::ExecuteTransaction
                    | Self::ApproveBatch { .. }
                    | Self::ExecuteBatch { .. }
                    | Self::ApproveConfig
                    | Self::Reject
                    | Self::Cancel => None,
                };

                self.emit(build, accounts, funding.as_ref().map_or(&[], |funding| funding.as_slice()))
            }
        }
    }

    /// Only the approval states what the transaction calls.
    fn build_transaction(
        self,
        build: &mut Build<'_>,
        accounts: &BuildVoteV1,
        stored: &VaultTransaction<'_>,
    ) -> core::result::Result<(), Stop> {
        let vault = stored.vault()?;

        if matches!(self, Self::ApproveTransaction) {
            let forms = StoredForm::read_all(build, &[stored.message], &vault)?;
            output_forms(build, &forms)?;

            return self.emit(build, accounts, &[]);
        }

        let signers = SquadsSigners::new(vault, accounts.transaction.address(), stored.ephemeral_bumps)?;
        let metas = execute_metas(build, stored.message, &signers)?;

        self.emit(build, accounts, &metas)
    }

    /// The review records the stated transactions, and fails unless the member already read the ones
    /// before them. So the part that states the last transaction can cast the vote.
    fn build_batch_approval(
        self,
        build: &mut Build<'_>,
        accounts: &BuildVoteV1,
        batch: &Batch<'_>,
        stated: RangeInclusive<u32>,
    ) -> core::result::Result<(), Stop> {
        if stated.is_empty() {
            return Err(Refusal::NothingLeft.into());
        }

        let transactions = batch.transactions(build, stated.clone())?;
        let messages =
            transactions.iter().map(BatchTransaction::message).collect::<core::result::Result<Vec<_>, _>>()?;
        let forms = StoredForm::read_all(build, &messages, &batch.vault()?)?;

        build.output(&batch.size.to_le_bytes());
        build.output_count(forms.len())?;
        output_forms(build, &forms)?;

        let review = Review::of(build, accounts.proposal.address(), accounts.member.address())?;
        review.record(build, stated.clone())?;

        if *stated.end() == batch.size {
            self.emit(build, accounts, &[])?;
            review.close(build)?;
        }

        Ok(())
    }

    /// Squads executes the transactions in order, so `number` must be the next one.
    fn build_batch_execution(
        self,
        build: &mut Build<'_>,
        accounts: &BuildVoteV1,
        batch: &Batch<'_>,
        number: u32,
    ) -> core::result::Result<(), Stop> {
        if number != batch.next_to_execute().ok_or(Refusal::NothingLeft)? {
            return Err(Refusal::NotNextNumber.into());
        }

        let transactions = batch.transactions(build, number..=number)?;
        let transaction = transactions.first().ok_or(Refusal::NothingLeft)?;
        let signers =
            SquadsSigners::new(batch.vault()?, accounts.transaction.address(), transaction.ephemeral_bumps()?)?;
        let metas = execute_metas(build, transaction.message()?, &signers)?;
        let optional: Vec<Meta> = core::iter::once(Meta::readonly(&transaction.address)).chain(metas).collect();

        self.emit(build, accounts, &optional)
    }

    /// The vote's Squads instruction, with `optional` after its fixed accounts. A vault transaction's
    /// execution names the stored message's keys, and a config transaction's execution its funding.
    fn emit(self, build: &mut Build<'_>, accounts: &BuildVoteV1, optional: &[Meta]) -> core::result::Result<(), Stop> {
        let multisig = accounts.multisig.address();
        let member = accounts.member.address();
        let proposal = accounts.proposal.address();
        let transaction = accounts.transaction.address();
        let (metas, data): (Vec<Meta>, &[u8]) = match self {
            Self::ApproveTransaction | Self::ApproveBatch { .. } | Self::ApproveConfig => (
                alloc::vec![Meta::readonly(multisig), Meta::writable_signer(member), Meta::writable(proposal)],
                &PROPOSAL_APPROVE,
            ),
            Self::Reject => (
                alloc::vec![Meta::readonly(multisig), Meta::writable_signer(member), Meta::writable(proposal)],
                &PROPOSAL_REJECT,
            ),
            Self::Cancel => (
                alloc::vec![Meta::readonly(multisig), Meta::writable_signer(member), Meta::writable(proposal)],
                &PROPOSAL_CANCEL,
            ),
            Self::ExecuteTransaction => {
                let fixed = [
                    Meta::readonly(multisig),
                    Meta::writable(proposal),
                    Meta::readonly(transaction),
                    Meta::signer(member),
                ];

                (fixed.into_iter().chain(optional.iter().copied()).collect(), &VAULT_TRANSACTION_EXECUTE)
            }
            Self::ExecuteBatch { .. } => {
                let fixed = [
                    Meta::readonly(multisig),
                    Meta::signer(member),
                    Meta::writable(proposal),
                    Meta::writable(transaction),
                ];

                (fixed.into_iter().chain(optional.iter().copied()).collect(), &BATCH_EXECUTE_TRANSACTION)
            }
            Self::ExecuteConfig => {
                let fixed = [
                    Meta::writable(multisig),
                    Meta::signer(member),
                    Meta::writable(proposal),
                    Meta::readonly(transaction),
                ];

                (fixed.into_iter().chain(optional.iter().copied()).collect(), &CONFIG_TRANSACTION_EXECUTE)
            }
        };

        Ok(build.instruction(&SQUADS, &metas, data)?)
    }
}

/// The optional payer and System program of `config_transaction_execute`. Squads takes them only
/// for actions that add a member, and grows the multisig from the payer only when the members do not
/// fit. The rent payer funds that growth, and the member stands as the payer when nothing grows,
/// because the planner refuses a rent payer that funds no account.
fn config_funding(
    settings: &Multisig,
    multisig_data_len: usize,
    change: MembersChange,
    member: &Address,
) -> Option<[Meta; 2]> {
    if change.added == 0 {
        return None;
    }

    let payer = match multisig_len(change.members_after(settings.members)) > multisig_data_len {
        true => Meta::rent_payer(),
        false => Meta::writable_signer(member),
    };

    Some([payer, Meta::readonly(&SYSTEM)])
}

fn batch_data(accounts: &BuildVoteV1) -> core::result::Result<AccountData<'_, Batch<'static>>, Refusal> {
    account::data::<Batch>(&accounts.transaction).ok_or(Refusal::NotSquads)
}

fn require_ours(ours: bool) -> core::result::Result<(), Stop> {
    match ours {
        true => Ok(()),
        false => Err(Refusal::WrongTransaction.into()),
    }
}

/// The member votes, the proposal takes votes, and no later change of the multisig made it stale.
fn approvable(settings: &Multisig, proposal: &Proposal<'_>, transaction_index: u64) -> core::result::Result<(), Stop> {
    if settings.member_permissions & VOTE == 0 {
        return Err(Refusal::NotAVoter.into());
    }

    if proposal.status != ACTIVE {
        return Err(Refusal::NotActive.into());
    }

    if transaction_index <= settings.stale_transaction_index {
        return Err(Refusal::Stale.into());
    }

    Ok(())
}

/// Squads refuses a second vote of the same kind by one member.
fn not_cast(voters: &[[u8; 32]], member: &[u8; 32]) -> core::result::Result<(), Stop> {
    match voters.contains(member) {
        true => Err(Refusal::AlreadyVoted.into()),
        false => Ok(()),
    }
}

/// The member votes, the proposal is approved, and the member has not cancelled it. Squads cancels
/// a stale proposal too. `proposal_cancel` keeps only the cancellations of current members, and it
/// does not grow the account, so the account must hold one more key.
fn cancellable(
    settings: &Multisig,
    members: &Settings<'_>,
    proposal: &Proposal<'_>,
    member: &[u8; 32],
    proposal_len: usize,
) -> core::result::Result<(), Stop> {
    if settings.member_permissions & VOTE == 0 {
        return Err(Refusal::NotAVoter.into());
    }

    if proposal.status != APPROVED {
        return Err(Refusal::NotApproved.into());
    }

    not_cast(proposal.cancelled, member)?;

    let kept = proposal.cancelled.iter().filter(|key| members.is_member(key)).count();

    match proposal.len_with(kept.saturating_add(1)) <= proposal_len {
        true => Ok(()),
        false => Err(Refusal::NoRoom.into()),
    }
}

/// The member executes, the proposal is approved, and the time lock has passed since the approval.
/// Squads executes a vault transaction even once its proposal is stale.
fn executable(settings: &Multisig, proposal: &Proposal<'_>) -> core::result::Result<(), Stop> {
    if settings.member_permissions & EXECUTE == 0 {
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

/// What each stored message calls, then the bounds of all of them. An `execute` past its expiry
/// refuses the vote.
fn output_forms(build: &mut Build<'_>, forms: &[StoredForm<'_>]) -> core::result::Result<(), Stop> {
    forms.iter().filter_map(|form| form.execute.as_ref()).try_for_each(VaultExecute::check_unexpired)?;
    forms.iter().for_each(|form| build.output(&form.intent_output()));
    build.output(&bounds_outputs(forms));

    Ok(())
}

/// The accounts that Squads needs to execute `message`.
fn execute_metas(
    build: &mut Build<'_>,
    message: &[u8],
    signers: &SquadsSigners,
) -> core::result::Result<Vec<Meta>, Stop> {
    let loaded = LoadedMessage::read_all(build, &[message])?;
    let message = loaded.first().ok_or(Refusal::BadAccount)?;

    Ok(message.execute_metas(signers)?)
}
