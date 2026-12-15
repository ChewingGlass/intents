//! A vote on a stored transaction: an approval, a rejection, a cancellation or an execution. A vault
//! transaction's vote outputs the transaction as an intent output (`intents_engine::intent_output`),
//! which the registry checks the witness against, and what checks it when it runs. A transaction with
//! stored checks binds its segments' instructions and the intent that each check verifies, so a witness
//! matches only the intents that the execution checks. A config transaction's vote outputs the change in
//! words. A rejection and a cancellation output nothing: each names the proposal by its multisig and
//! index, and authorizes nothing that the transaction holds, so it reads neither kind of transaction.
//! A stored transaction that loads keys from lookup tables takes a `MoreAccounts` round for them.

use anchor_lang::prelude::*;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_spec::Address as SpecAddress;
use pinocchio::account::Ref;
use squads_builder_layout::{BoundIntents, StoredCheck, NO_EXPIRY};

use crate::checks_output;
use crate::config::{ConfigTransaction, MembersChange};
use crate::message::{LoadedMessage, StoredMessage};
use crate::refusal::{finish, Refusal, Stop};
use crate::segments::{coverage, Coverage, ReadChecks};
use crate::squads::{
    multisig_len, Multisig, Proposal, Settings, VaultTransaction, ACTIVE, APPROVED, CONFIG_TRANSACTION_EXECUTE,
    EXECUTE, PROPOSAL_APPROVE, PROPOSAL_CANCEL, PROPOSAL_REJECT, SQUADS, VAULT_TRANSACTION_EXECUTE, VOTE,
};

/// The accounts of an approval, a rejection, a cancellation and an execution.
#[derive(Accounts)]
pub struct BuildVoteV1 {
    pub multisig: UncheckedAccount,
    pub member: UncheckedAccount,
    pub transaction: UncheckedAccount,
    pub proposal: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildVoteV1Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildVoteV1>, vote: Vote, args: BuildVoteV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildVoteV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(vote.build(&mut build, &ctx.accounts, args.transaction_index), build)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vote {
    ApproveTransaction,
    ExecuteTransaction,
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
        let data = SquadsData::borrow(accounts)?;
        let settings = Multisig::read(&data.multisig, accounts.member.address())?;
        let proposal = Proposal::read(&data.proposal)?;
        let ours = |key: &[u8; 32]| key == accounts.multisig.address().as_array();
        require_ours(ours(proposal.multisig) && proposal.transaction_index == transaction_index)?;

        let member = accounts.member.address().as_array();

        match self {
            Self::ApproveTransaction | Self::ApproveConfig => {
                approvable(&settings, &proposal, transaction_index)?;
                not_cast(proposal.approved, member)?;
            }
            Self::Reject => {
                approvable(&settings, &proposal, transaction_index)?;
                not_cast(proposal.rejected, member)?;
            }
            Self::Cancel => {
                cancellable(&settings, &Settings::read(&data.multisig)?, &proposal, member, data.proposal.len())?
            }
            Self::ExecuteTransaction => executable(&settings, &proposal)?,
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
                let stored = VaultTransaction::read(&data.transaction)?;
                require_ours(ours(stored.multisig) && stored.index == transaction_index)?;
                let transaction = SpecAddress(accounts.transaction.address().to_bytes());
                let binding = stored.binding_signer(&transaction).ok();
                let vault = stored.vault()?;
                let Some(message) = loaded(build, StoredMessage::read(stored.message)?)? else { return Ok(()) };
                let instructions = message.instructions()?;

                match coverage(&instructions, binding.as_ref())? {
                    Coverage::Bare => {
                        build.output(&message.bare_output()?);
                        build.output(&checks_output::NO_VOTE_BOUNDS);
                    }
                    Coverage::Checked(segments) => {
                        let read = ReadChecks::read(&instructions, &segments)?;
                        let checks = read.checks()?;
                        let stored = unexpired(&checks)?;
                        let bound = BoundIntents::of(&checks).map_err(|_| Refusal::BadCheck)?;
                        build.output(&message.checked_output(&read.stated(&checks)?, &vault, &bound.checked_by())?);
                        build.output(&stored.vote_outputs());
                    }
                }

                self.emit(build, accounts, &message.execute_metas())
            }
            Self::ApproveConfig | Self::ExecuteConfig => {
                let stored = ConfigTransaction::read(&data.transaction)?;
                require_ours(ours(stored.multisig) && stored.index == transaction_index)?;
                build.output_bytes(stored.change.as_bytes())?;

                let funding = match self {
                    Self::ExecuteConfig => {
                        config_funding(&settings, data.multisig.len(), stored.members_change, accounts.member.address())
                    }
                    Self::ApproveTransaction
                    | Self::ExecuteTransaction
                    | Self::ApproveConfig
                    | Self::Reject
                    | Self::Cancel => None,
                };

                self.emit(build, accounts, funding.as_ref().map_or(&[], |funding| funding.as_slice()))
            }
        }
    }

    /// The vote's Squads instruction, with `optional` after its fixed accounts. A vault transaction's
    /// execution names the stored message's keys, and a config transaction's execution its funding.
    fn emit(self, build: &mut Build<'_>, accounts: &BuildVoteV1, optional: &[Meta]) -> core::result::Result<(), Stop> {
        let multisig = accounts.multisig.address();
        let member = accounts.member.address();
        let proposal = accounts.proposal.address();
        let transaction = accounts.transaction.address();
        let (metas, data): (alloc::vec::Vec<Meta>, &[u8]) = match self {
            Self::ApproveTransaction | Self::ApproveConfig => (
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

                let stored = optional.iter().map(|meta| signed_by_member(*meta, member));

                (fixed.into_iter().chain(stored).collect(), &VAULT_TRANSACTION_EXECUTE)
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

/// `meta` with the signer role when it names the member, which signs the execution. A transaction
/// gives each key one role, and a Vector passthrough signs each meta of its authority. So the
/// member signs where the stored message names it too, and the built role is the role that runs.
fn signed_by_member(meta: Meta, member: &Address) -> Meta {
    match meta.address() == member {
        true => Meta::new(member, true, meta.role().writable()),
        false => meta,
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

/// What the stored checks share, with the earliest expiry, which must be in the future. The
/// registry refuses a segment after its check's expiry, so the transaction cannot run after the
/// earliest one.
fn unexpired(checks: &[StoredCheck<'_>]) -> core::result::Result<checks_output::StoredChecks, Stop> {
    let first = checks_output::StoredChecks { expires_at: NO_EXPIRY, rent_cap: 0 };
    let shared = checks.iter().fold(first, |shared, check| checks_output::StoredChecks {
        expires_at: shared.expires_at.min(check.expires_at),
        rent_cap: shared.rent_cap.max(check.rent_cap),
    });
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| Refusal::Expired)?;

    match shared.expires_at > now {
        true => Ok(shared),
        false => Err(Refusal::Expired.into()),
    }
}

/// The stored message with the keys that its tables load, or `None` once the build asked for the
/// tables.
pub(crate) fn loaded<'d>(
    build: &mut Build<'_>,
    message: StoredMessage<'d>,
) -> core::result::Result<Option<LoadedMessage<'d>>, Stop> {
    let tables = message.lookup_tables();

    if tables.is_empty() {
        return Ok(Some(message.load(&[])?));
    }

    match build.require_accounts(&tables)? {
        Some(views) => Ok(Some(message.load(views)?)),
        None => Ok(None),
    }
}

/// The data of the multisig, the proposal, and the stored transaction, borrowed for one build.
struct SquadsData<'a> {
    multisig: Ref<'a, [u8]>,
    proposal: Ref<'a, [u8]>,
    transaction: Ref<'a, [u8]>,
}

impl<'a> SquadsData<'a> {
    fn borrow(accounts: &'a BuildVoteV1) -> core::result::Result<Self, Stop> {
        let [multisig, transaction, proposal] =
            [&accounts.multisig, &accounts.transaction, &accounts.proposal].map(|account| account.account());

        if [multisig, transaction, proposal].iter().any(|account| !account.owned_by(&SQUADS)) {
            return Err(Refusal::NotSquads.into());
        }

        Ok(Self {
            multisig: multisig.try_borrow()?,
            proposal: proposal.try_borrow()?,
            transaction: transaction.try_borrow()?,
        })
    }
}
