//! A proposal of the intent that the signer states, at the multisig's next index.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::account::Ref;
use sdp_intents_builder::programs::SYSTEM;
use sdp_intents_builder::stated::{build_stated, CheckedSegment, Resolved, Stating, Versions, ViewChain};
use sdp_intents_builder::{Build, BuildError, Meta};
use sdp_intents_spec::wire::DocumentKind;
use squads_builder_layout::{LookupTable, NO_EXPIRY};

use crate::checks_output;
use crate::compile::{compile, guard_raised_writes, StoredAccounts, StoredFlow, StoredProposal};
use crate::message::active_table_addresses;
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    Multisig, BINDING_SIGNER, INITIATE, PROPOSAL_CREATE, SEED_EPHEMERAL_SIGNER, SEED_PREFIX, SQUADS,
    VAULT_TRANSACTION_CREATE,
};

/// The accounts of a vote, the stated intent's interface and implementation in the registry's
/// version accounts, then the vault, which pays for the stated intent. The intent's own accounts come
/// in `MoreAccounts` rounds.
#[derive(Accounts)]
pub struct BuildProposeV1 {
    pub multisig: UncheckedAccount,
    pub member: UncheckedAccount,
    pub transaction: UncheckedAccount,
    pub proposal: UncheckedAccount,
    pub interface: UncheckedAccount,
    pub implementation: UncheckedAccount,
    pub vault: UncheckedAccount,
}

/// `intent` is the stated intent's document, which names the interface and the implementation in
/// the version accounts. `expires_at` is the Unix time after which the stored checks refuse to run.
/// The stored message loads keys from `lookup_tables`. `rent_cap` is the most that the vault spends
/// on new accounts in each segment, zero when it is absent. `stated_build` is the planner's build of
/// a program recipe.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildProposeV1Args<'a> {
    pub transaction_index: u64,
    pub intent: &'a [u8],
    pub expires_at: Option<u64>,
    pub lookup_tables: Option<Vec<[u8; 32]>>,
    pub rent_cap: Option<u64>,
    pub stated_build: &'a [u8],
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildProposeV1>, args: BuildProposeV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildProposeV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let proposal = Proposed { accounts: &ctx.accounts, remaining: &remaining, args: &args };

    finish(proposal.build(&mut build), build)
}

/// The segments of the stated intent, whether it is a flow, whose intent the first check holds, and
/// the new accounts that its signer inputs name, once each.
struct StatedSegments {
    segments: Vec<CheckedSegment>,
    flow: bool,
    new_accounts: Vec<sdp_intents_spec::Address>,
}

/// A lookup table's account, with its data borrowed while the proposal compiles.
struct TableAccount<'p> {
    view: &'p AccountView,
    data: Ref<'p, [u8]>,
}

/// A proposal at the multisig's next index. The rent payer funds the transaction and the proposal.
struct Proposed<'p> {
    accounts: &'p BuildProposeV1,
    remaining: &'p [AccountView],
    args: &'p BuildProposeV1Args<'p>,
}

impl Proposed<'_> {
    fn build(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let multisig = accounts.multisig.account();

        if !multisig.owned_by(&SQUADS) {
            return Err(Refusal::NotSquads.into());
        }

        let settings = Multisig::read(&multisig.try_borrow()?, accounts.member.address())?;

        if settings.member_permissions & INITIATE == 0 {
            return Err(Refusal::NotAnInitiator.into());
        }

        if settings.transaction_index.checked_add(1) != Some(self.args.transaction_index) {
            return Err(Refusal::NotNextIndex.into());
        }

        let vault_seeds: [&[u8]; 4] = [b"multisig", multisig.address().as_ref(), b"vault", &[0]];
        let vault = build.program_address(&vault_seeds, &SQUADS)?;

        if vault != *accounts.vault.address() {
            return Err(Refusal::NotTheVault.into());
        }

        let vault = sdp_intents_spec::Address(vault.to_bytes());
        let expires_at = self.expires_at()?;

        let Some(mut stated) = self.stated_segments(build, &vault)? else { return Ok(()) };
        guard_raised_writes(&mut stated.segments, &vault);
        let table_accounts = self.table_accounts()?;
        let tables = table_accounts
            .iter()
            .map(|table| {
                let addresses = active_table_addresses(table.view, &table.data)?;

                Ok(LookupTable { address: sdp_intents_spec::Address(table.view.address().to_bytes()), addresses })
            })
            .collect::<core::result::Result<Vec<_>, Refusal>>()?;
        let transaction = accounts.transaction.address();
        let binding = ephemeral_signer(build, transaction, BINDING_SIGNER)?;
        let ephemeral_signers = u8::try_from(stated.new_accounts.len())
            .ok()
            .and_then(|count| count.checked_add(1))
            .ok_or(Refusal::TooLarge)?;
        ephemeral_new_accounts(build, transaction, &stated.new_accounts)?;
        let flow = StoredFlow {
            intent: self.args.intent,
            implementation: sdp_intents_spec::Address(accounts.implementation.address().to_bytes()),
        };
        let proposal = StoredProposal {
            accounts: StoredAccounts {
                transaction: sdp_intents_spec::Address(transaction.to_bytes()),
                binding: sdp_intents_spec::Address(binding.to_bytes()),
                vault,
                new_accounts: stated.new_accounts,
            },
            flow: stated.flow.then_some(flow),
            expires_at,
            rent_cap: self.args.rent_cap.unwrap_or_default(),
            tables: &tables,
        };
        let message = compile(&stated.segments, &proposal)?;
        let stored = checks_output::StoredChecks {
            expires_at,
            rent_cap: proposal.rent_cap,
            asserted: stated.segments.iter().all(|segment| segment.asserted),
        };
        build.output_bytes(stored.text().as_bytes())?;

        self.emit(build, &message, ephemeral_signers)
    }

    fn table_addresses(&self) -> Vec<Address> {
        let tables = self.args.lookup_tables.as_deref().unwrap_or_default();

        tables.iter().map(|table| Address::new_from_array(*table)).collect()
    }

    /// Each lookup table's account, which an earlier round passed.
    fn table_accounts(&self) -> core::result::Result<Vec<TableAccount<'_>>, Stop> {
        let view = |address: &Address| self.remaining.iter().find(|view| view.address() == address);

        self.table_addresses()
            .iter()
            .map(|address| {
                let table = view(address).ok_or(Refusal::BadTable)?;

                Ok(TableAccount { view: table, data: table.try_borrow()? })
            })
            .collect()
    }

    /// The proposer's expiry, which must be in the future, or `NO_EXPIRY`.
    fn expires_at(&self) -> core::result::Result<u64, Stop> {
        let Some(expires_at) = self.args.expires_at else { return Ok(NO_EXPIRY) };
        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| Refusal::Expired)?;

        match expires_at > now {
            true => Ok(expires_at),
            false => Err(Refusal::Expired.into()),
        }
    }

    /// The stated intent's segments, or `None` once the build asked for the accounts of another
    /// round. The accounts of earlier rounds precede the last account, which is scratch or the rent
    /// payer.
    fn stated_segments(
        &self,
        build: &mut Build<'_>,
        vault: &sdp_intents_spec::Address,
    ) -> core::result::Result<Option<StatedSegments>, Stop> {
        let accounts = self.accounts;
        let earlier = self.remaining.split_last().map_or(&[][..], |(_, earlier)| earlier);
        let earlier_addresses: Vec<Address> = earlier.iter().map(|view| *view.address()).collect();
        build.require_accounts(&earlier_addresses)?;

        let named = [
            &accounts.multisig,
            &accounts.member,
            &accounts.transaction,
            &accounts.proposal,
            &accounts.interface,
            &accounts.implementation,
            &accounts.vault,
        ];
        let views: Vec<AccountView> =
            named.iter().map(|account| *account.account()).chain(earlier.iter().copied()).collect();
        let chain = ViewChain::borrow(&views).map_err(|stop| stop.widen())?;
        let version = |account: &UncheckedAccount, kind| chain.version(account.address(), kind).map_err(Refusal::from);
        let documents = [
            version(&accounts.interface, DocumentKind::Interface)?,
            version(&accounts.implementation, DocumentKind::Implementation)?,
        ];
        let address = |account: &UncheckedAccount| sdp_intents_spec::Address(account.address().to_bytes());
        let versions =
            Versions { documents, addresses: [address(&accounts.interface), address(&accounts.implementation)] };
        let flow = sdp_intents_spec::Implementation::parse_published(documents[1])
            .and_then(|implementation| implementation.recipe())
            .is_ok_and(|kind| kind == sdp_intents_spec::RecipeKind::Flow);

        let tables = self.table_addresses();
        let missing_tables =
            tables.iter().filter(|table| chain.view(&sdp_intents_spec::Address(table.to_bytes())).is_none());

        let stating =
            Stating { chain: &chain, payer: vault, builder: &sdp_intents_spec::Address(crate::ID.to_bytes()) };

        match build_stated(stating, versions, self.args.intent, self.args.stated_build).map_err(|stop| stop.widen())? {
            Resolved::Built(segments) => {
                let new_accounts = new_accounts(&segments);
                let unread = new_accounts.iter().filter(|address| chain.view(address).is_none());
                let unread = unread.map(|address| Address::new_from_array(address.0));
                let missing: Vec<Address> = missing_tables.copied().chain(unread).collect();

                if !missing.is_empty() {
                    build.require_accounts(&missing)?;

                    return Ok(None);
                }

                Ok(Some(StatedSegments { segments, flow, new_accounts }))
            }
            Resolved::MoreAccounts(addresses) => {
                let addresses = addresses.iter().map(|address| Address::new_from_array(address.0));
                let addresses: Vec<Address> = addresses.chain(missing_tables.copied()).collect();
                build.require_accounts(&addresses)?;

                Ok(None)
            }
        }
    }

    /// Vault 0, the binding signer of the stored checks, and an ephemeral signer for each new account.
    fn emit(&self, build: &mut Build<'_>, message: &[u8], ephemeral_signers: u8) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let message_len = u32::try_from(message.len()).map_err(|_| Refusal::TooLarge)?;
        let create_data =
            [&VAULT_TRANSACTION_CREATE[..], &[0, ephemeral_signers], &message_len.to_le_bytes(), message, &[0]]
                .concat();
        let proposal_data = [&PROPOSAL_CREATE[..], &self.args.transaction_index.to_le_bytes(), &[0]].concat();
        let rent_payer = Meta::rent_payer();
        let create = [
            Meta::writable(accounts.multisig.address()),
            Meta::writable(accounts.transaction.address()),
            Meta::signer(accounts.member.address()),
            rent_payer,
            Meta::readonly(&SYSTEM),
        ];
        let proposal = [
            Meta::readonly(accounts.multisig.address()),
            Meta::writable(accounts.proposal.address()),
            Meta::signer(accounts.member.address()),
            rent_payer,
            Meta::readonly(&SYSTEM),
        ];

        build.instruction(&SQUADS, &create, &create_data)?;
        Ok(build.instruction(&SQUADS, &proposal, &proposal_data)?)
    }
}

/// The new accounts of the segments, in order, once each.
fn new_accounts(segments: &[CheckedSegment]) -> Vec<sdp_intents_spec::Address> {
    let named = segments.iter().flat_map(|segment| &segment.new_accounts);

    named.fold(Vec::new(), |mut unique, address| {
        if !unique.contains(address) {
            unique.push(*address);
        }

        unique
    })
}

/// Squads signs for an ephemeral signer by seeds while it executes the transaction, so the new
/// account at position `i` must be the transaction's ephemeral signer `i + 1`. Signer 0 binds the
/// stored checks.
fn ephemeral_new_accounts(
    build: &mut Build<'_>,
    transaction: &Address,
    new_accounts: &[sdp_intents_spec::Address],
) -> core::result::Result<(), Stop> {
    for (index, new_account) in (BINDING_SIGNER.saturating_add(1)..).zip(new_accounts) {
        if ephemeral_signer(build, transaction, index)?.to_bytes() != new_account.0 {
            return Err(Refusal::NotEphemeralSigner.into());
        }
    }

    Ok(())
}

/// The transaction's ephemeral signer at `index`, derived with the next bump.
fn ephemeral_signer(
    build: &mut Build<'_>,
    transaction: &Address,
    index: u8,
) -> core::result::Result<Address, BuildError> {
    let seeds: [&[u8]; 4] = [SEED_PREFIX, transaction.as_ref(), SEED_EPHEMERAL_SIGNER, &[index]];

    build.program_address(&seeds, &SQUADS)
}
