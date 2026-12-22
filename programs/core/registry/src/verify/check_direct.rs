//! `check_direct_v1`: a verifier passes the calls of a direct op, which the caller runs itself with
//! its own authority, and the registry checks that they are what the implementation builds and
//! renders their text. A direct op never runs through `execute`, because its calls re-enter the
//! program that calls the check, such as Squads execute or a Vector account op. A direct op names no
//! nested call. The check writes no account, sets no return data and checks no signature. No guard
//! hook runs, so a guarded scope refuses a call that writes an account of the principal, and it
//! refuses a relay fee, which always writes the authority.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::SYSTEM_PROGRAM;
use intents_engine::Recipe;
use intents_guards::{controlled_by, Meta};
use intents_render::RelayLine;
use intents_spec::{AccountRole, Address as SpecAddress, RecipeKind, Runs};

use crate::error::RegistryError;
use crate::instructions::{CheckDirectArgs, StepArgs};
use crate::intent_args::LabelHints;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::ChainedMask;
use crate::verify::execute::BuildSource;
use crate::verify::guards::guarded;
use crate::verify::nested::refuse_nested;
use crate::verify::program_recipe::{BuilderApproval, RentPayer};
use crate::verify::registry::ApprovedRecipe;
use crate::verify::span::{self, SpanInstruction, SpanRules};
use crate::verify::step::{check_signer_inputs, step_accounts, LoadedStep};
use crate::verify::text::{self, RenderedStep, StepPart};
use crate::verify::{present_signers, recipe_kind, refused, resolve, scope, signer_addresses, PayerAddresses};

/// The System program's `Transfer` instruction index, which starts its data.
const TRANSFER: [u8; 4] = [2, 0, 0, 0];

pub fn check_direct(passed: &[AccountView], args: &CheckDirectArgs<'_>) -> Result<()> {
    let direct = &args.direct;
    let authority = spec_address(&args.authority);
    let calls = DirectCalls::parse(passed, args.calls, direct.relay_fee, &authority)?;

    let principal = spec_address(&args.principal);
    let governing =
        scope::governing(&principal, |address| find(passed, address))?.ok_or(RegistryError::ScopeMissing)?;
    let guarded = !governing.guards.is_empty();
    require!(!guarded || calls.relay.is_none(), RegistryError::GuardedDirect);

    let window = text::window(direct.issued_at, direct.expires_at, governing.maximum_age()?)?;
    let scope = governing.load()?;
    let op = DirectOp {
        passed,
        step: &direct.step,
        scope: &scope,
        principal,
        authority,
        rent_payer: calls.rent_payer(&authority),
        guarded,
        labels: direct.labels.as_ref(),
    };
    let rendered = op.check(&calls.span)?;

    let relay = calls.relay.as_ref().map(|relay| RelayLine { lamports: relay.lamports, recipient: &relay.recipient });

    text::compare(&principal, &[rendered], relay, window, args.text)
}

fn find(passed: &[AccountView], address: &SpecAddress) -> Option<AccountView> {
    passed.iter().find(|view| view.address().as_ref() == address.0).copied()
}

/// The calls that the caller runs, and the relay transfer that ends them when the op pays a fee.
struct DirectCalls<'a> {
    span: Vec<SpanInstruction<'a>>,
    relay: Option<RelayTransfer>,
}

struct RelayTransfer {
    lamports: u64,
    recipient: SpecAddress,
}

impl<'a> DirectCalls<'a> {
    fn parse(passed: &[AccountView], calls: &'a [u8], relay_fee: Option<u64>, authority: &SpecAddress) -> Result<Self> {
        let mut span = span::from_indexed(calls, passed)?;
        require!(!span.is_empty(), RegistryError::WrongInstruction);

        let registry = spec_address(&crate::ID);
        require!(span.iter().all(|call| call.program != registry), RegistryError::RegistryInstructionInSpan);

        let Some(lamports) = relay_fee else { return Ok(Self { span, relay: None }) };
        let transfer = span.pop().ok_or(RegistryError::RelayFeeInvalid)?;
        let recipient = relay_recipient(&transfer, lamports, authority)?;

        Ok(Self { span, relay: Some(RelayTransfer { lamports, recipient }) })
    }

    /// The one signer of the calls other than the authority, or else the authority. The calling
    /// program signs only as the authority, so that signer signs the transaction itself, as the
    /// external payer of a Vector Migrate does. As a payer, it sits only in a funder slot.
    fn rent_payer(&self, authority: &SpecAddress) -> SpecAddress {
        let others =
            span::roles(&self.span).into_iter().filter(|meta| meta.role.signer() && meta.address != *authority);
        let signers = others.fold(Vec::new(), |mut signers, meta| {
            if !signers.contains(&meta.address) {
                signers.push(meta.address);
            }

            signers
        });

        match signers.as_slice() {
            [signer] => *signer,
            _ => *authority,
        }
    }
}

/// The recipient of a System transfer of `lamports` from `authority`, which signs and is not
/// `authority`.
fn relay_recipient(transfer: &SpanInstruction<'_>, lamports: u64, authority: &SpecAddress) -> Result<SpecAddress> {
    let data = [&TRANSFER[..], &lamports.to_le_bytes()].concat();
    let [from, to] = transfer.accounts.as_slice() else { return Err(RegistryError::RelayFeeInvalid.into()) };
    let shaped = transfer.program == SYSTEM_PROGRAM && *transfer.data == *data;
    let from_authority = *from == Meta { address: *authority, role: AccountRole::WritableSigner };
    require!(
        shaped && from_authority && to.role == AccountRole::WritableSigner && to.address != *authority,
        RegistryError::RelayFeeInvalid
    );

    Ok(to.address)
}

/// One direct op: its step, the governing scope, and the keys that sign its calls.
struct DirectOp<'o> {
    passed: &'o [AccountView],
    step: &'o StepArgs<'o>,
    scope: &'o ScopeAccount,
    principal: SpecAddress,
    authority: SpecAddress,
    /// The authority, or the one other key that signs the calls.
    rent_payer: SpecAddress,
    /// Whether the governing scope names a guard.
    guarded: bool,
    labels: Option<&'o LabelHints<'o>>,
}

impl DirectOp<'_> {
    /// The step's text, once its build equals `supplied`. The authority is the fee payer.
    #[inline(never)]
    fn check(&self, supplied: &[SpanInstruction<'_>]) -> Result<RenderedStep> {
        require!(self.step.chained.is_none(), RegistryError::ChainNotAllowed);

        let passed = step_accounts(self.passed, self.step.accounts)?;
        let loaded = LoadedStep::load(&passed, self.step)?;
        let payers = PayerAddresses { fee: self.authority, rent: self.rent_payer };
        let approved = loaded.recipe(self.step, payers.borrow(), Runs::Direct, ChainedMask::NONE)?;
        let ApprovedRecipe { mut recipe, pin } = approved;
        let chain = PassedAccounts::borrow(loaded.chain)?;
        resolve(&mut recipe, &chain)?;

        let signers = present_signers(&recipe)?;
        check_signer_inputs(&signers, &[self.principal, self.authority], |address| find(self.passed, address))?;
        scope::check(Some(self.scope), &recipe, ChainedMask::NONE)?;
        refuse_nested(&recipe, self.step.outputs)?;

        let signer_inputs = signer_addresses(&signers);
        let source = BuildSource {
            chain: &chain,
            step: self.step,
            signer_inputs: &signer_inputs,
            approval: BuilderApproval { pin, program_data: loaded.accounts.program_data },
        };
        let built = self.build(&source, &recipe)?;
        self.check_built(&recipe, &signer_inputs, &built, supplied)?;
        drop(chain);

        let part = StepPart {
            recipe: &recipe,
            nested: &loaded.accounts.nested,
            scope: self.scope,
            outputs: self.step.outputs,
            chained: &[],
            labels: self.labels,
            principal: &self.principal,
            text_accounts: self.passed,
        };

        part.render(&self.authority, 0)
    }

    /// A static recipe, or a builder call with every account readonly. A remote or a shielded
    /// recipe fails, because nothing rebuilds what it supplies. A direct op has no postconditions, so
    /// an unpinned builder could change what it does after publish.
    fn build(&self, source: &BuildSource<'_, '_>, recipe: &Recipe<'_>) -> Result<Vec<SpanInstruction<'static>>> {
        let built = match recipe_kind(recipe)? {
            RecipeKind::Static => source.build_static(recipe)?,
            RecipeKind::Program => {
                require!(source.approval.pin.is_some(), RegistryError::UnpinnedDirectBuilder);

                let view = find(self.passed, &self.rent_payer).ok_or(RegistryError::WrongRecipeAccount)?;
                source.call_builder(recipe, RentPayer { view: &view, result_account: None })?
            }
            RecipeKind::Remote
            | RecipeKind::Shielded
            | RecipeKind::RemoteTransaction
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => return Err(RegistryError::WrongRecipeKind.into()),
        };

        Ok(built.instructions)
    }

    fn check_built(
        &self,
        recipe: &Recipe<'_>,
        signer_inputs: &[SpecAddress],
        built: &[SpanInstruction<'_>],
        supplied: &[SpanInstruction<'_>],
    ) -> Result<()> {
        compare(built, supplied, &self.authority)?;

        let allowed: Vec<SpecAddress> =
            signer_inputs.iter().copied().chain([self.authority, self.rent_payer]).collect();
        let named = SpanRules { recipe, signer_inputs }.check(built, &allowed)?;

        match self.guarded {
            true => self.refuse_controlled_writes(recipe, &named),
            false => Ok(()),
        }
    }

    /// A guarded scope refuses a write to an account that the principal or the authority controls:
    /// either key itself, or an account whose authority is either key.
    fn refuse_controlled_writes(&self, recipe: &Recipe<'_>, named: &[Meta]) -> Result<()> {
        let kinds = recipe.account_kinds().collect::<core::result::Result<Vec<_>, _>>().map_err(refused)?;
        let owners = [self.principal, self.authority];
        let controlled = |meta: &Meta| -> Result<bool> {
            let view = find(self.passed, &meta.address).ok_or(RegistryError::WrongInstruction)?;
            #[allow(clippy::disallowed_methods, reason = "the instruction can write an account of any program")]
            let data = view.try_borrow()?;
            let account = guarded(&view, &data);
            let held = controlled_by(&account, &kinds, &owners).map_err(|_| RegistryError::AssertionsRefused)?;

            Ok(owners.contains(&meta.address) || held)
        };

        let writes = named.iter().filter(|meta| meta.role.writable());
        let writes_controlled = writes.map(controlled).collect::<Result<Vec<_>>>()?.contains(&true);
        require!(!writes_controlled, RegistryError::GuardedDirect);

        Ok(())
    }
}

/// Each supplied call is the built call at its place: the same program, data and accounts, and each
/// role as `direct_role_matches` allows.
fn compare(built: &[SpanInstruction<'_>], supplied: &[SpanInstruction<'_>], authority: &SpecAddress) -> Result<()> {
    let same_call = |(built, supplied): (&SpanInstruction<'_>, &SpanInstruction<'_>)| {
        built.program == supplied.program
            && built.data == supplied.data
            && built.accounts.len() == supplied.accounts.len()
            && built
                .accounts
                .iter()
                .zip(&supplied.accounts)
                .all(|(built, supplied)| direct_role_matches(*built, *supplied, authority))
    };
    require!(built.len() == supplied.len() && built.iter().zip(supplied).all(same_call), RegistryError::DirectDiffers);

    Ok(())
}

/// The supplied account is the built one with the built role, or with more flags at the authority.
/// Vector `Passthrough` takes each flag from the whole transaction, where `Advance` or a relay
/// transfer writes the authority. `proofs.rs` proves that no role drops.
pub(super) fn direct_role_matches(built: Meta, supplied: Meta, authority: &SpecAddress) -> bool {
    let raised = supplied.address == *authority && supplied.role.union(built.role) == supplied.role;

    built.address == supplied.address && (supplied.role == built.role || raised)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTHORITY: SpecAddress = SpecAddress([1; 32]);
    const OTHER: SpecAddress = SpecAddress([2; 32]);

    fn meta(address: SpecAddress, role: AccountRole) -> Meta {
        Meta { address, role }
    }

    #[test]
    fn check_direct_refuses_a_writable_raise_at_another_address() {
        let built = meta(OTHER, AccountRole::Readonly);

        assert!(!direct_role_matches(built, meta(OTHER, AccountRole::Writable), &AUTHORITY));
        assert!(!direct_role_matches(built, meta(OTHER, AccountRole::WritableSigner), &AUTHORITY));
    }

    /// A Vector Migrate's payer signs beside the authority, so it pays the rent. With no other
    /// signer, or with two, the authority does.
    #[test]
    fn the_one_other_signer_of_the_calls_pays_the_rent() {
        let call = |accounts: &[Meta]| SpanInstruction {
            program: SpecAddress([3; 32]),
            accounts: accounts.to_vec(),
            data: alloc::borrow::Cow::Borrowed(&[]),
        };
        let rent_payer =
            |accounts: &[Meta]| DirectCalls { span: alloc::vec![call(accounts)], relay: None }.rent_payer(&AUTHORITY);
        let payer = SpecAddress([4; 32]);
        let signing = |address| meta(address, AccountRole::WritableSigner);

        assert_eq!(rent_payer(&[signing(payer), signing(AUTHORITY)]), payer);
        assert_eq!(rent_payer(&[signing(AUTHORITY), meta(OTHER, AccountRole::Writable)]), AUTHORITY);
        assert_eq!(rent_payer(&[signing(payer), signing(OTHER), signing(AUTHORITY)]), AUTHORITY);
    }

    /// The signer and writable flags may rise only at the authority, and no role may drop.
    #[test]
    fn only_the_authority_gains_a_flag() {
        let readonly = |address| meta(address, AccountRole::Readonly);
        let writable = |address| meta(address, AccountRole::Writable);
        let signing = |address| meta(address, AccountRole::WritableSigner);

        assert!(direct_role_matches(writable(AUTHORITY), signing(AUTHORITY), &AUTHORITY));
        assert!(direct_role_matches(readonly(AUTHORITY), writable(AUTHORITY), &AUTHORITY));
        assert!(direct_role_matches(meta(AUTHORITY, AccountRole::ReadonlySigner), signing(AUTHORITY), &AUTHORITY));
        assert!(!direct_role_matches(writable(OTHER), signing(OTHER), &AUTHORITY));
        assert!(!direct_role_matches(signing(AUTHORITY), writable(AUTHORITY), &AUTHORITY));
        assert!(!direct_role_matches(writable(OTHER), writable(AUTHORITY), &AUTHORITY));
    }
}
