//! `verify_intent_v1`: the check that a vault transaction stores before each segment of an intent's
//! instructions (`DESIGN.md`, 4.7.1). Squads runs it as the vault, as a sibling of the segment. It
//! reads the stored message from the executing transaction's account, and calls the registry's
//! `begin_inner_intent` with the segment's instructions as data, so the registry stays the only
//! verifier.
//!
//! Only Squads signs for the transaction's ephemeral signers, and only while it executes that
//! transaction. So the binding signer proves that the account that the check reads is the
//! transaction that runs, and a check stored in another transaction of the vault cannot point here.
//!
//! Anyone can send lamports to an ephemeral signer before the transaction runs. A program that
//! creates an account there then fails, and the registry refuses a binding signer that holds
//! lamports as the scratch account. So the first check moves those lamports to the vault. Squads signs for
//! each ephemeral signer while it executes the transaction, and only the vault gains.
//!
//! `begin_inner_intent` writes the guards to the binding signer as the intent scratch account,
//! which the vault funds and which Squads signs for only while it runs this transaction, and the
//! registry's `end_intent` after the segment evaluates them. The check requires that
//! instruction, so a stored intent's guarantees hold whenever Squads executes it.
//!
//! The check verifies the intent that a vote binds (`squads_builder_layout::BoundIntent`). A flow's
//! step derives from the version account that the flow intent's implementation id derives, which
//! must hold a flow.
//!
//! The accounts are the transaction, the binding signer, the registry, the stored message's lookup
//! tables, a stated flow's implementation version, then the accounts of `begin_inner_intent`: the
//! vault as both payers, the two indexes, the two versions, the binding signer as the scratch
//! account, the System program, the chain, the guarded accounts, and every other account that the
//! segment or its text names.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::invoke_with_slice;
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_builder::account::is_uninitialized;
use sdp_intents_engine::version_address;
use sdp_intents_render::stated_step_intent;
use sdp_intents_spec::builder::{IndexedHeaderV1, IndexedMetaV1, StepIntent};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::wire::PodU16;
use sdp_intents_spec::{AccountRole, Address as SpecAddress, Implementation, Intent, RecipeKind, VERSION_HEADER_LEN};
use squads_builder_layout::{BoundIntent, ExpandedCheck, StoredCheck};

use crate::error::VerifyError;
use crate::message::{LoadedInstruction, StoredMessage};
use crate::segments::{coverage, Coverage};
use crate::squads::{EphemeralSigners, VaultTransaction, REGISTRY, SQUADS};

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);
const SYSTEM_SPEC: SpecAddress = SpecAddress([0; 32]);
const TRANSFER: u32 = 2;
/// The vault as the fee payer and the rent payer, the two indexes, the two versions, the scratch
/// account, and the System program.
const CHECK_FIXED_ACCOUNTS: usize = sdp_intents_spec::verify_args::INNER_FIXED_ACCOUNTS;
/// The scratch account, the binding signer.
const SCRATCH: usize = 6;
/// The Anchor discriminator of the registry's `begin_inner_intent`.
const BEGIN_INNER_INTENT: [u8; 8] = [211, 254, 226, 7, 227, 103, 172, 233];
/// The registry's `UncheckedOutputs::Allowed`: a stored intent's witness may match an intent output
/// that nothing checks, as a proposal's text shows it.
const UNCHECKED_OUTPUTS_ALLOWED: u8 = 0;

#[derive(Accounts)]
pub struct VerifyIntentV1 {
    pub transaction: UncheckedAccount,
    pub binding: Signer,
    #[account(address = REGISTRY @ VerifyError::WrongAccount)]
    pub registry: UncheckedAccount,
}

/// The stored check (`squads_builder_layout::StoredCheck`), which references the instruction's
/// accounts.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct VerifyIntentV1Args<'a> {
    pub check: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<VerifyIntentV1>, args: VerifyIntentV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let own = [ctx.accounts.transaction.account(), ctx.accounts.binding.account(), ctx.accounts.registry.account()];
    let addresses: Vec<SpecAddress> =
        own.into_iter().chain(&remaining).map(|view| SpecAddress(view.address().to_bytes())).collect();
    let expanded = ExpandedCheck::read_argument(args.check, &addresses).map_err(|_| VerifyError::BadData)?;
    let args = expanded.check().map_err(|_| VerifyError::BadData)?;
    let (tables, rest) = remaining.split_at_checked(usize::from(args.tables)).ok_or(VerifyError::WrongAccount)?;
    let transaction = ctx.accounts.transaction.account();
    require!(transaction.owned_by(&SQUADS), VerifyError::WrongTransaction);

    let data = transaction.try_borrow()?;
    let stored = VaultTransaction::read(&data).map_err(|_| VerifyError::WrongTransaction)?;
    let address = SpecAddress(transaction.address().to_bytes());
    require!(stored.is_at(&address), VerifyError::WrongTransaction);

    let binding = stored.binding_signer(&address).map_err(|_| VerifyError::NotBound)?;
    require!(ctx.accounts.binding.address().as_array() == &binding.0, VerifyError::NotBound);

    let vault = stored.vault().map_err(|_| VerifyError::NotTheVault)?;
    let ephemeral_signers = stored.ephemeral_signers(&address).map_err(|_| VerifyError::WrongTransaction)?;
    let message = StoredMessage::read(stored.message)
        .and_then(|message| message.load(tables))
        .map_err(|_| VerifyError::WrongTransaction)?;
    let instructions = message.instructions().map_err(|_| VerifyError::WrongTransaction)?;
    let Ok(Coverage::Checked(segments)) = coverage(&instructions, Some(&binding)) else {
        return Err(VerifyError::Uncovered.into());
    };

    let step = segments.iter().position(|segment| segment.check == usize::from(args.at));
    let (step, segment) = step.and_then(|step| Some((step, segments.get(step)?))).ok_or(VerifyError::Uncovered)?;
    let first = segments.first().and_then(|first| instructions.get(first.check)).ok_or(VerifyError::Uncovered)?;
    let first_accounts: Vec<SpecAddress> = first.accounts.iter().map(|key| key.address).collect();
    let first = ExpandedCheck::read(first.data, &first_accounts).map_err(|_| VerifyError::BadData)?;
    let first = first.check().map_err(|_| VerifyError::BadData)?;
    let bound = BoundIntent::of(&first, &args, step, segments.len()).map_err(|_| VerifyError::BadData)?;
    let checked = CheckedIntent::of(bound, rest)?;

    let payers = checked.accounts.get(..2).ok_or(VerifyError::WrongAccount)?;
    require!(payers.iter().all(|payer| payer.address().as_array() == &vault.0), VerifyError::NotTheVault);

    if step == 0 {
        sweep(&ephemeral_signers, &vault, &remaining)?;
    }

    let scratch = checked.accounts.get(SCRATCH).ok_or(VerifyError::WrongAccount)?;
    require!(args.asserted, VerifyError::Uncovered);
    require!(scratch.address().as_array() == &binding.0, VerifyError::WrongAccount);
    let end = instructions.get(segment.assert).ok_or(VerifyError::Uncovered)?;
    require!(ends(end, &vault, scratch), VerifyError::WrongAccount);

    let built = instructions.get(segment.span.clone()).ok_or(VerifyError::Uncovered)?;
    let passed = checked.accounts.get(CHECK_FIXED_ACCOUNTS..).ok_or(VerifyError::WrongAccount)?;
    let indexed = Segment { built, roles: args.roles, vault: &vault }.indexed(passed)?;

    call_check(checked.accounts, &check_data(&args, &checked.intent, &indexed)?)
}

/// Moves the lamports of each ephemeral signer that someone funded to the vault. An ephemeral signer
/// that the message names without a signature, or a message without the System program, keeps them.
#[allow(clippy::disallowed_methods, reason = "the sweep moves the lamports themselves, not a test of existence")]
fn sweep(ephemeral_signers: &EphemeralSigners, vault: &SpecAddress, accounts: &[AccountView]) -> Result<()> {
    let find = |address: &SpecAddress| accounts.iter().find(|view| view.address().as_array() == &address.0);
    let (Some(vault), Some(system)) = (find(vault).filter(|view| view.is_writable()), find(&SYSTEM_SPEC)) else {
        return Ok(());
    };

    for account in ephemeral_signers.addresses().iter().filter_map(find) {
        let funded = account.lamports() > 0 && is_uninitialized(account);

        if funded && account.is_signer() && account.is_writable() {
            transfer(account, vault, system, account.lamports())?;
        }
    }

    Ok(())
}

fn transfer(from: &AccountView, to: &AccountView, system: &AccountView, lamports: u64) -> Result<()> {
    let data = [&TRANSFER.to_le_bytes()[..], &lamports.to_le_bytes()].concat();
    let metas = [InstructionAccount::writable_signer(from.address()), InstructionAccount::writable(to.address())];
    let instruction = InstructionView { program_id: &SYSTEM_PROGRAM, accounts: &metas, data: &data };

    invoke_with_slice(&instruction, &[from, to, system])
}

/// The intent that the registry checks, and the accounts of `begin_inner_intent`.
struct CheckedIntent<'a> {
    intent: Vec<u8>,
    accounts: &'a [AccountView],
}

impl<'a> CheckedIntent<'a> {
    /// A flow's step names the flow's implementation version before the accounts of
    /// `begin_inner_intent`, and derives its intent from the flow's.
    fn of(bound: BoundIntent<'_>, accounts: &'a [AccountView]) -> Result<Self> {
        let (flow_intent, position, step) = match bound {
            BoundIntent::Whole(intent) => return Ok(Self { intent: intent.to_vec(), accounts }),
            BoundIntent::Step { flow_intent, position, step } => (flow_intent, position, step),
        };

        let (flow, accounts) = accounts.split_first().ok_or(VerifyError::WrongAccount)?;
        let flow = FlowVersion::of(flow, flow_intent)?;
        let flow = flow.data()?;
        let document = flow.get(VERSION_HEADER_LEN..).ok_or(VerifyError::WrongAccount)?;
        let is_flow = Implementation::parse_published(document)
            .and_then(|implementation| implementation.recipe())
            .is_ok_and(|kind| kind == RecipeKind::Flow);
        require!(is_flow, VerifyError::NotAFlow);

        let tagged = StepIntent::read_tagged(step).map_err(|_| VerifyError::BadData)?;
        let intent = stated_step_intent(document, flow_intent, position, tagged).map_err(|_| VerifyError::BadData)?;

        Ok(Self { intent: intent.into_owned(), accounts })
    }
}

/// The registry's version account of the implementation that a flow intent names. Its one
/// constructor derives the address from that id, so no other account of the registry reads as it.
struct FlowVersion<'v>(&'v AccountView);

impl<'v> FlowVersion<'v> {
    fn of(view: &'v AccountView, flow_intent: &[u8]) -> Result<Self> {
        let intent = Intent::parse(flow_intent).map_err(|_| VerifyError::BadData)?;
        let address = version_address(DocumentKind::Implementation, intent.implementation());
        let derived = address.is_some_and(|address| view.address().as_array() == &address.0);
        require!(derived && view.owned_by(&REGISTRY), VerifyError::WrongAccount);

        Ok(Self(view))
    }

    fn data(&self) -> Result<pinocchio::account::Ref<'v, [u8]>> {
        self.0.try_borrow()
    }
}

/// The instructions of one segment, with the builder's role of each account.
struct Segment<'s, 'd> {
    built: &'s [LoadedInstruction<'d>],
    roles: &'s [u8],
    vault: &'s SpecAddress,
}

impl Segment<'_, '_> {
    /// The instructions in `begin_inner_intent`'s indexed layout, each account an index into `passed` and
    /// each role the builder's, once each role in the message holds the builder's.
    fn indexed(&self, passed: &[AccountView]) -> Result<Vec<u8>> {
        let stated = self.stated_roles()?;
        let index = |address: &SpecAddress| {
            let position = passed.iter().position(|view| view.address().as_array() == &address.0);

            position.and_then(|position| u8::try_from(position).ok()).ok_or(VerifyError::WrongAccount)
        };
        let count = u8::try_from(self.built.len()).map_err(|_| VerifyError::BadData)?;
        let mut roles = stated.iter();
        let mut bytes = alloc::vec![count];

        for instruction in self.built {
            let header = IndexedHeaderV1 {
                program: index(&instruction.program)?,
                num_accounts: u8::try_from(instruction.accounts.len()).map_err(|_| VerifyError::BadData)?,
                data_len: PodU16::new(u16::try_from(instruction.data.len()).map_err(|_| VerifyError::BadData)?),
            };
            bytes.extend_from_slice(bytemuck::bytes_of(&header));

            for key in &instruction.accounts {
                let role = roles.next().ok_or(VerifyError::BadData)?;
                let meta = IndexedMetaV1 { account: index(&key.address)?, role: u8::from(*role) };
                bytes.extend_from_slice(bytemuck::bytes_of(&meta));
            }

            bytes.extend_from_slice(instruction.data);
        }

        Ok(bytes)
    }

    /// The builder's roles, once each holds in the message. Squads gives each account its role in
    /// the whole message, so a write that another instruction raises holds here too, and
    /// [`call_check`] passes it so the registry guards it. A raised signature fails, except the
    /// vault's: the vault pays for the segment, as a fee payer does.
    fn stated_roles(&self) -> Result<Vec<AccountRole>> {
        let keys = self.built.iter().flat_map(|instruction| &instruction.accounts);
        let roles = self.roles.iter().map(|role| AccountRole::try_from(*role).map_err(|_| VerifyError::BadData));
        let stated = roles.collect::<core::result::Result<Vec<_>, _>>()?;
        require!(stated.len() == keys.clone().count(), VerifyError::BadData);

        let signs = |address: &SpecAddress| {
            address == self.vault
                || keys.clone().zip(&stated).any(|(key, role)| key.address == *address && role.signer())
        };
        let holds = keys
            .clone()
            .zip(&stated)
            .all(|(key, role)| key.role.signer() == signs(&key.address) && (key.role.writable() || !role.writable()));
        require!(holds, VerifyError::WrongRole);

        Ok(stated)
    }
}

/// Whether the stored `end_intent` returns the scratch account's rent to the vault and evaluates the
/// guards that `begin_inner_intent` writes there.
fn ends(end: &LoadedInstruction<'_>, vault: &SpecAddress, scratch: &AccountView) -> bool {
    let [payer, named, ..] = end.accounts.as_slice() else { return false };

    payer.address == *vault && named.address.0 == scratch.address().to_bytes()
}

/// `begin_inner_intent`'s data: the stored check's fields, its layout, the indexed instructions,
/// and the output policy. A stored intent has no witnesses and no labels.
fn check_data(args: &StoredCheck<'_>, intent: &[u8], instructions: &[u8]) -> Result<Vec<u8>> {
    let vec = |bytes: &[u8]| -> Result<Vec<u8>> {
        let len = u32::try_from(bytes.len()).map_err(|_| VerifyError::BadData)?;

        Ok([&len.to_le_bytes()[..], bytes].concat())
    };
    let rent_cap = args.rent_cap.to_le_bytes();
    let counts = [args.guarded, args.built, u8::from(args.asserted)];

    Ok([
        &BEGIN_INNER_INTENT[..],
        &vec(intent)?,
        &vec(args.outputs)?,
        &vec(args.bumps)?,
        &vec(args.builder_bumps)?,
        &rent_cap,
        &counts,
        &args.expires_at.to_le_bytes(),
        &[args.chain_len],
        &vec(instructions)?,
        &vec(&[])?,
        &[0],
        &[UNCHECKED_OUTPUTS_ALLOWED],
    ]
    .concat())
}

/// The vault keeps the signature that Squads gave it. Each account keeps the write that the stored
/// message gives it, because Squads runs the segment with that role, so the registry guards a write
/// that the message raises.
fn call_check(accounts: &[AccountView], data: &[u8]) -> Result<()> {
    let metas: Vec<InstructionAccount<'_>> = accounts
        .iter()
        .map(|view| InstructionAccount::new(view.address(), view.is_writable(), view.is_signer()))
        .collect();
    let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data };

    invoke_with_slice(&instruction, accounts)
}
