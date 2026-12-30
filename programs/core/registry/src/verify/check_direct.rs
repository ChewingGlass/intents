//! `check_direct_v1`: a verifier passes the calls of a direct op, which the caller runs itself with
//! its own authority, and the registry checks that they are what the implementation builds and
//! renders their text. A direct op never runs through `execute`, because its calls re-enter the
//! program that calls the check, such as Squads execute or a Vector account op. The check writes no
//! account, sets no return data and checks no signature. No guard hook runs, so a guarded scope
//! refuses a call that writes an account of the principal, and it refuses a relay fee, which always
//! writes the authority.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::{SYSTEM_PROGRAM, TRANSFER};
use intents_engine::Recipe;
use intents_guards::{controlled_by, Meta};
use intents_render::{BundleText, OwnAccounts, RelayLine};
use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
use intents_spec::{AccountRole, Address as SpecAddress, Runs};

use crate::error::RegistryError;
use crate::instructions::{CheckDirectArgs, StepCore};
use crate::state::index::ReleaseCutoff;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::build::{BuildSource, StepBuild};
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::ChainedMask;
use crate::verify::guards::guarded;
use crate::verify::nested::{self, NestedRules};
use crate::verify::program_recipe::RentPayer;
use crate::verify::registry::{RecipeInputs, ResolvedRecipe};
use crate::verify::scope::{Binding, LabelBook, OwnScope};
use crate::verify::span::{self, Addressed, RunningCalls, SpanInstruction};
use crate::verify::step::{check_signer_inputs, step_accounts, InstructionAccounts, LoadedStep};
use crate::verify::text::{self, StepPart};
use crate::verify::{account_kinds, scope, PayerAddresses};

pub fn check_direct(passed: &[AccountView], args: &CheckDirectArgs<'_>) -> Result<()> {
    let direct = &args.direct;
    let authority = spec_address(&args.authority);
    let calls = DirectCalls::parse(passed, args.calls, direct.relay_fee, &authority)?;

    let principal = spec_address(&args.principal);
    let own_scope = OwnScope::at_its_address(&principal, |address| find(passed, address))?;
    let own_scope_address = own_scope.as_ref().map(OwnScope::address).ok_or(RegistryError::ScopeMissing)?;
    let binding = scope::binding(own_scope, |address| find(passed, address))?;
    let governing = binding.governing()?;
    let guarded = match binding {
        Binding::Unscoped | Binding::Unenforced(_) | Binding::Enforced(_) => false,
        Binding::Guarded(..) => true,
    };
    require!(!guarded || calls.relay.is_none(), RegistryError::GuardedDirect);

    let window = text::window(direct.issued_at, direct.expires_at, governing.maximum_age()?)?;
    let op = DirectOp {
        passed,
        step: &direct.step,
        scope: governing.scope(),
        cutoff: governing.cutoff(),
        own: OwnAccounts::new(principal, own_scope_address),
        authority,
        rent_payer: calls.rent_payer(&authority),
        guarded,
        book: direct.book.as_ref(),
    };
    let mut text = Vec::with_capacity(MAX_CHECKED_TEXT_LEN);
    let mut written = BundleText::start(1);
    op.check(&calls.span, &mut written, &mut text)?;

    let relay = calls.relay.as_ref().map(|relay| RelayLine { lamports: relay.lamports, recipient: &relay.recipient });

    text::hand_back(written, text, relay, window)
}

fn find(passed: &[AccountView], address: &SpecAddress) -> Option<AccountView> {
    passed.find(address)
}

/// The calls that the caller runs, and the relay transfer that ends them when the op pays a fee.
struct DirectCalls<'a, A = AccountView> {
    span: Vec<SpanInstruction<'a, A>>,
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
        require!(
            span.iter().all(|call| *call.program.spec_address() != registry),
            RegistryError::RegistryInstructionInSpan
        );

        let Some(lamports) = relay_fee else { return Ok(Self { span, relay: None }) };
        let transfer = span.pop().ok_or(RegistryError::RelayFeeInvalid)?;
        let recipient = relay_recipient(&transfer, lamports, authority)?;

        Ok(Self { span, relay: Some(RelayTransfer { lamports, recipient }) })
    }
}

impl<A: Addressed> DirectCalls<'_, A> {
    /// The one signer of the calls other than the authority, or else the authority. The calling
    /// program signs only as the authority, so that signer signs the transaction itself, as the
    /// external payer of a Vector Migrate does.
    fn rent_payer(&self, authority: &SpecAddress) -> SpecAddress {
        let mut others = span::roles(&self.span)
            .filter(|meta| meta.role.signer() && meta.address != *authority)
            .map(|meta| meta.address);

        match others.next() {
            Some(signer) if others.all(|other| other == signer) => signer,
            Some(_) | None => *authority,
        }
    }
}

/// The recipient of a System transfer of `lamports` from `authority`, which signs and is not
/// `authority`.
fn relay_recipient(transfer: &SpanInstruction<'_>, lamports: u64, authority: &SpecAddress) -> Result<SpecAddress> {
    let data = [&TRANSFER[..], &lamports.to_le_bytes()].concat();
    let [from, to] = transfer.accounts.as_slice() else { return Err(RegistryError::RelayFeeInvalid.into()) };
    let (from, to) = (from.meta(), to.meta());
    let shaped = *transfer.program.spec_address() == SYSTEM_PROGRAM && *transfer.data == *data;
    let from_authority = from == Meta { address: *authority, role: AccountRole::WritableSigner };
    require!(
        shaped && from_authority && to.role == AccountRole::WritableSigner && to.address != *authority,
        RegistryError::RelayFeeInvalid
    );

    Ok(to.address)
}

/// One direct op: its step, the governing scope, and the keys that sign its calls.
struct DirectOp<'o> {
    passed: &'o [AccountView],
    step: &'o StepCore<'o>,
    scope: &'o ScopeAccount,
    cutoff: ReleaseCutoff,
    own: OwnAccounts,
    authority: SpecAddress,
    /// The authority, or the one other key that signs the calls.
    rent_payer: SpecAddress,
    /// Whether the governing scope names a guard.
    guarded: bool,
    book: Option<&'o Address>,
}

impl DirectOp<'_> {
    /// The step's text, once its build equals `supplied`. The authority is the fee payer.
    #[inline(never)]
    fn check(&self, supplied: &[SpanInstruction<'_>], written: &mut BundleText, text: &mut Vec<u8>) -> Result<()> {
        let passed = step_accounts(self.passed, self.step.accounts)?;
        let loaded = LoadedStep::load(&passed, self.step)?;
        let payers = PayerAddresses { fee: self.authority, rent: self.rent_payer };
        let mut slot = None;
        let inputs = RecipeInputs::of(self.step, payers.borrow(), ChainedMask::NONE);
        let approved = loaded.recipe(&mut slot, inputs, Runs::Direct, &self.cutoff)?;
        let chain = PassedAccounts::borrow(loaded.chain)?;
        let resolved = approved.resolve(&chain)?;

        let wallets = [*self.own.principal(), self.authority];
        check_signer_inputs(resolved.signers(), &wallets, |address| find(self.passed, address))?;
        let book = LabelBook { owner: self.own.principal(), book: self.book, accounts: self.passed };
        scope::check(self.scope, resolved.recipe(), ChainedMask::NONE, &book)?;

        let program_data = loaded.accounts.program_data;
        let source = BuildSource {
            chain: &chain,
            step: self.step,
            supplied: &[],
            program_data,
            cutoff: &self.cutoff,
            accounts: &self.passed,
        };
        let built = self.build(&source, &resolved)?;
        self.check_built(&resolved, &built, supplied)?;
        drop(chain);

        let nested = &loaded.accounts.nested;
        let nested = nested::check(
            resolved.recipe(),
            self.step.outputs,
            nested,
            NestedRules::Rendered(self.scope, book),
            &self.cutoff,
        )?;

        let part = StepPart {
            recipe: resolved.recipe(),
            nested: &nested,
            outputs: self.step.outputs,
            chained: &[],
            book: self.book,
            own: self.own,
            text_accounts: self.passed,
        };

        part.write(written, text, None)
    }

    /// A static recipe, or a builder call with every account readonly. A remote or a shielded
    /// recipe fails, because nothing rebuilds what it supplies. A direct op has no postconditions, so
    /// an unpinned builder could change what it does after publish.
    fn build(
        &self,
        source: &BuildSource<'_, '_>,
        resolved: &ResolvedRecipe<'_>,
    ) -> Result<Vec<SpanInstruction<'static>>> {
        let built = match StepBuild::of(resolved.recipe())? {
            StepBuild::Static => source.build_static(resolved)?,
            StepBuild::Program => {
                require!(resolved.pin().is_some(), RegistryError::UnpinnedDirectBuilder);

                let view = find(self.passed, &self.rent_payer).ok_or(RegistryError::WrongRecipeAccount)?;
                source.call_builder(resolved, RentPayer { view: &view, result_account: None })?
            }
            StepBuild::Supplied => return Err(RegistryError::WrongRecipeKind.into()),
        };

        Ok(built.instructions)
    }

    fn check_built(
        &self,
        resolved: &ResolvedRecipe<'_>,
        built: &[SpanInstruction<'_>],
        supplied: &[SpanInstruction<'_>],
    ) -> Result<()> {
        let running = RunningCalls::compared(built, supplied, &self.authority).ok_or(RegistryError::DirectDiffers)?;

        let signer_inputs = resolved.signer_inputs().iter().copied();
        let allowed: Vec<SpecAddress> = signer_inputs.chain([self.authority, self.rent_payer]).collect();
        span::check(resolved, &running, &allowed)?;

        match self.guarded {
            true => self.refuse_controlled_writes(resolved.recipe(), &running),
            false => Ok(()),
        }
    }

    /// A guarded scope refuses a write to an account that the principal or the authority controls:
    /// either key itself, or an account whose authority is either key. The write is one that the
    /// call runs, which can be a write that the build does not make.
    fn refuse_controlled_writes(&self, recipe: &Recipe<'_>, running: &RunningCalls<'_, '_>) -> Result<()> {
        let owners = [*self.own.principal(), self.authority];
        require!(!writes_an_owner(running.roles(), &owners), RegistryError::GuardedDirect);

        let kinds = account_kinds(recipe)?;
        let held = |meta: &Meta| -> Result<bool> {
            let view = find(self.passed, &meta.address).ok_or(RegistryError::WrongInstruction)?;
            #[allow(clippy::disallowed_methods, reason = "the instruction can write an account of any program")]
            let data = view.try_borrow()?;
            let account = guarded(&view, &data);

            Ok(controlled_by(&account, &kinds, &owners).map_err(|_| RegistryError::AssertionsRefused)?)
        };

        let mut writes = running.roles().filter(|meta| meta.role.writable());
        let writes_held =
            writes.try_fold(false, |writes_held, meta| Ok::<_, anchor_lang::Error>(held(&meta)? || writes_held))?;
        require!(!writes_held, RegistryError::GuardedDirect);

        Ok(())
    }
}

/// Whether a role of `roles` writes one of `owners`.
fn writes_an_owner(mut roles: impl Iterator<Item = Meta>, owners: &[SpecAddress]) -> bool {
    roles.any(|meta| meta.role.writable() && owners.contains(&meta.address))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTHORITY: SpecAddress = SpecAddress([1; 32]);
    const OTHER: SpecAddress = SpecAddress([2; 32]);

    fn meta(address: SpecAddress, role: AccountRole) -> Meta {
        Meta { address, role }
    }

    /// A Vector Migrate's payer signs beside the authority, so it pays the rent. With no other
    /// signer, or with two, the authority does.
    #[test]
    fn the_one_other_signer_of_the_calls_pays_the_rent() {
        let call = |accounts: &[Meta]| SpanInstruction {
            program: SpecAddress([3; 32]),
            accounts: accounts.iter().map(|meta| span::SpanAccount { key: meta.address, role: meta.role }).collect(),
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
}
