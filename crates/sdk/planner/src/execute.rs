//! The registry's `execute`: one call that builds and runs every step of the plan. Each step names
//! its accounts by position in one account list, so the call passes each address once with the
//! union of its roles (`intents_spec::invocation::execute_args`).
//!
//! A segment's simulation runs `execute` with a placeholder rent cap, because only the simulation
//! shows the rent. The planner then builds the step again with the rent cap that it measured.

use std::num::NonZeroU64;

use intents_engine::{blank_private_inputs, find_program_address, Chain, Payers, Recipe, Rent};
use intents_guards::{guarded_accounts, span_signers, Guard, GuardedAccount, Meta};
use intents_spec::builder::RESULT_ACCOUNT_LEN;
use intents_spec::invocation::execute_args::{
    AccountCount, AccountSlot, ChainedInputV1, ExecuteArgsView, GuardView, StepView,
};
use intents_spec::registry::guard_hook::executor_seeds;
use intents_spec::registry::scope::{Enforcement, Scope, GUARD_COUNTER_SEED};
use intents_spec::{AccountRole, AccountV1, Address, Index, RecipeKind};

use crate::nested::{self, NestedCall};
use crate::plan::Built;
use crate::registry::{fixed_accounts, REGISTRY_PROGRAM};
use crate::version_age::VersionAge;
use crate::{Account, AccountMeta, IndexedInstructionsWriter, Instruction, PlanError};

/// The rent cap of the simulation, before it measures the rent. Any rent passes it.
pub(crate) const PLACEHOLDER_RENT_CAP: u64 = u64::MAX;

/// One step of `execute`, with its own accounts before the bundle gives them positions.
#[derive(Clone, Debug)]
pub(crate) struct ExecuteStep {
    intent: Vec<u8>,
    chained: Vec<ChainedInputV1>,
    outputs: Vec<u8>,
    builder_stated: Vec<u8>,
    rent_cap: u64,
    chain_len: AccountCount,
    supplied: Vec<u8>,
    nested_calls: Vec<u8>,
    builder_program_data: AccountCount,
    /// The order of `StepArgs::accounts`. Each account has the union of the roles that the built
    /// instructions give it.
    accounts: Vec<AccountMeta>,
    principals: Vec<Address>,
    /// `execute` moves lamports from the rent payer to the result account, so the rent payer signs.
    tops_up: bool,
}

/// A builder's result account, which `execute` tops up from the rent payer before the build.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResultTopUp {
    pub(crate) address: Address,
    pub(crate) lamports: u64,
}

impl ResultTopUp {
    /// The implementation's result account, and the lamports that bring it to the rent-exempt
    /// minimum of `RESULT_ACCOUNT_LEN`. The step's rent cap counts them.
    pub(crate) fn of<C: Chain>(recipe: &Recipe<'_>, chain: &C, rent: &Rent) -> Result<Option<Self>, PlanError> {
        let accounts = recipe.implementation().accounts()?;
        let Some(position) = accounts.iter().position(AccountV1::result) else { return Ok(None) };
        let index = u8::try_from(position).map_err(|_| PlanError::too_many_accounts(position))?;
        let address = *recipe.address(Index::new(index)).ok_or(PlanError::Unresolved)?;
        let held = chain.account(&address).map_or(0, |account| account.lamports);
        let len = u64::try_from(RESULT_ACCOUNT_LEN).map_err(|_| PlanError::too_many_accounts(RESULT_ACCOUNT_LEN))?;
        let minimum = rent.exempt_minimum(len).ok_or(PlanError::Unresolved)?;

        Ok(Some(Self { address, lamports: minimum.saturating_sub(held) }))
    }
}

/// What a segment knows of its step.
pub(crate) struct StepInputs<'s, 'a> {
    pub(crate) recipe: &'s Recipe<'a>,
    pub(crate) intent: &'s [u8],
    pub(crate) chained: &'s [ChainedInputV1],
    pub(crate) built: &'s Built,
    pub(crate) extra_accounts: &'s [Address],
    pub(crate) rent_cap: u64,
    pub(crate) nested: &'s [NestedCall],
    pub(crate) program_data: &'s [Address],
    /// The signer inputs that are neither a payer nor a new account.
    pub(crate) principals: Vec<Address>,
    pub(crate) result: Option<ResultTopUp>,
}

impl StepInputs<'_, '_> {
    /// The intent goes onchain with its private inputs blanked. A remote or a shielded recipe
    /// supplies its instructions.
    pub(crate) fn step(self) -> Result<ExecuteStep, PlanError> {
        let chain = self.chain()?;
        let chain_len = AccountCount::of_len(chain.len()).ok_or_else(|| PlanError::too_many_accounts(chain.len()))?;
        let writer = IndexedInstructionsWriter::new(chain, self.built.instructions.iter())?;

        let nested_documents = self.nested.iter().map(NestedCall::documents).collect::<Result<Vec<_>, _>>()?;
        let builder_program_data = AccountCount::of_len(self.program_data.len())
            .ok_or_else(|| PlanError::too_many_accounts(self.program_data.len()))?;
        let own = writer.addresses.iter().map(|address| AccountMeta { address: *address, role: self.role(address) });
        let last = nested_documents.into_iter().flatten().chain(self.program_data.iter().copied());
        let accounts = fixed_accounts(self.recipe)?.into_iter().map(readonly).chain(own).chain(last.map(readonly));

        let supplies = match self.recipe.implementation().recipe()? {
            RecipeKind::Remote | RecipeKind::Shielded => true,
            RecipeKind::Static
            | RecipeKind::Program
            | RecipeKind::RemoteTransaction
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => false,
        };
        let mut intent = self.intent.to_vec();
        blank_private_inputs(&mut intent, self.recipe.interface(), self.recipe.implementation())?;

        Ok(ExecuteStep {
            intent,
            chained: self.chained.to_vec(),
            outputs: self.built.outputs.clone(),
            builder_stated: self.built.builder_stated.clone(),
            rent_cap: self.rent_cap,
            chain_len,
            supplied: if supplies { writer.bytes } else { Vec::new() },
            nested_calls: nested::bytes(self.nested)?,
            builder_program_data,
            accounts: accounts.collect(),
            principals: self.principals,
            tops_up: self.result.is_some_and(|result| result.lamports > 0),
        })
    }

    /// The implementation's account table, then the accounts of a builder's last round.
    fn chain(&self) -> Result<Vec<Address>, PlanError> {
        let table_len = self.recipe.implementation().accounts()?.len();
        let table = (0u8..).take(table_len).map(|account| self.recipe.address(Index::new(account)).copied());

        table
            .chain(self.extra_accounts.iter().copied().map(Some))
            .map(|address| address.ok_or(PlanError::Unresolved))
            .collect()
    }

    /// The union of the roles that the built instructions give `address`. The builder writes its
    /// result account.
    fn role(&self, address: &Address) -> AccountRole {
        let named = self.built.instructions.iter().flat_map(|instruction| &instruction.accounts);
        let built = named
            .filter(|meta| meta.address == *address)
            .fold(AccountRole::Readonly, |role, meta| role.union(meta.role));

        match self.result.is_some_and(|result| result.address == *address) {
            true => built.union(AccountRole::Writable),
            false => built,
        }
    }
}

/// A step's accounts before its run, which the guards of `execute` snapshot.
pub(crate) struct GuardInputs<'g, 'a> {
    pub(crate) recipe: &'g Recipe<'a>,
    pub(crate) built: &'g Built,
    pub(crate) observed: &'g [Address],
    pub(crate) before: &'g [Account],
}

impl GuardInputs<'_, '_> {
    /// Builds the guards of the step as `execute` does, so a step that the registry cannot guard
    /// fails with the reason before the simulation.
    pub(crate) fn check(&self) -> Result<(), PlanError> {
        let fee_payer = self.recipe.payers().fee;
        let named: Vec<Meta> = self
            .built
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .map(|meta| Meta { address: meta.address, role: meta.role })
            .collect();
        let guarded = guarded_accounts(named.iter().copied());
        let accounts = guarded
            .iter()
            .map(|Meta { address, .. }| {
                let position = self.observed.iter().position(|observed| observed == address);
                let before = position.and_then(|position| self.before.get(position)).ok_or(PlanError::Unresolved)?;

                Ok(GuardedAccount { address, owner: &before.owner, lamports: before.lamports, data: &before.data })
            })
            .collect::<Result<Vec<_>, PlanError>>()?;
        let signer_inputs: Vec<_> = self.recipe.present_signers()?.collect::<Result<_, _>>()?;
        let guard = Guard {
            recipe: self.recipe,
            outputs: &self.built.outputs,
            accounts: &accounts,
            rent_cap: PLACEHOLDER_RENT_CAP,
            signers: &span_signers(named, fee_payer),
            signer_inputs: &signer_inputs,
        };

        guard.snapshot().map(drop).map_err(PlanError::Guard)
    }
}

/// What every step of the plan shares.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BundleTerms {
    pub(crate) expires_at: u64,
    pub(crate) issued_at: u64,
    /// The account whose scope governs the bundle. Without one, the first principal of a step.
    pub(crate) principal: Option<Address>,
    pub(crate) relay_fee: Option<NonZeroU64>,
    /// The minimum version age of the declared principal's scope, at the slot of the plan's clock.
    pub(crate) age: VersionAge,
    /// The label book that `execute` names. Every message of the plan renders with it, so the
    /// planned text prints the labels that the registry's text checks print.
    pub(crate) book: Option<Address>,
    /// The principal that `execute` names ([`named_principal`]), which the planner finds from every
    /// intent before the first segment plans. Its book is the one that the texts print.
    pub(crate) named: Option<Address>,
    /// The account that the person signs as. A text prints the own labels of the principal only
    /// when it is this account.
    pub(crate) reviewer: Option<Address>,
}

/// The principal that `execute` names: the declared one, or else the first principal of its steps.
/// The planner and `execute` find it with this one function, so each text prints the own labels of
/// the principal that the `execute` names.
pub(crate) fn named_principal(
    declared: Option<Address>,
    mut step_principals: impl Iterator<Item = Option<Address>>,
) -> Option<Address> {
    declared.or_else(|| step_principals.find_map(core::convert::identity))
}

impl BundleTerms {
    /// `execute` of `steps`. The remaining accounts are the declared principal's own scope at
    /// `OWN_SCOPE_POSITION`, each step's accounts, each other principal's own scope, then the
    /// declared principal's followed scope and its guards' accounts.
    pub(crate) fn execute<C: Chain>(
        &self,
        payers: Payers<'_>,
        steps: &[&ExecuteStep],
        chain: &C,
    ) -> Result<Instruction, PlanError> {
        let mut remaining = RemainingAccounts::default();
        let principal = named_principal(self.principal, steps.iter().map(|step| step.first_principal()));
        principal.map(|principal| remaining.position(readonly(own_scope(&principal)?))).transpose()?;

        let positions = steps
            .iter()
            .map(|step| step.accounts.iter().map(|meta| remaining.position(*meta)).collect::<Result<Vec<_>, _>>())
            .collect::<Result<Vec<_>, _>>()?;

        let principals = steps.iter().flat_map(|step| step.principals.iter()).chain(principal.as_ref());
        principals.map(own_scope).try_for_each(|scope| remaining.position(readonly(scope?)).map(drop))?;
        let principal_role = AccountRole::new(self.relay_fee.is_some(), true);
        let principal_slot =
            principal.map(|address| remaining.position(AccountMeta { address, role: principal_role })).transpose()?;
        let counters = match principal {
            Some(principal) => remaining.guards(&principal, chain)?,
            None => Vec::new(),
        };
        self.book.map(|book| remaining.position(readonly(book))).transpose()?;

        let args = ExecuteArgsView {
            steps: steps.iter().zip(&positions).map(|(step, positions)| step.view(positions)).collect(),
            expires_at: self.expires_at,
            issued_at: self.issued_at,
            principal: principal_slot.map(AccountSlot::new),
            relay_fee: self.relay_fee.map(NonZeroU64::get),
            guards: counters
                .into_iter()
                .map(|counter| GuardView { counter: AccountSlot::new(counter), tail: &[] })
                .collect(),
            book: self.book,
        };
        let rent_role = match steps.iter().any(|step| step.tops_up) {
            true => AccountRole::WritableSigner,
            false => remaining.role_of(payers.rent),
        };
        let fixed = [
            AccountMeta { address: *payers.fee, role: AccountRole::WritableSigner },
            AccountMeta { address: *payers.rent, role: rent_role },
            readonly(crate::programs::SYSTEM_PROGRAM),
        ];

        Ok(Instruction {
            program: REGISTRY_PROGRAM,
            accounts: fixed.into_iter().chain(remaining.0).collect(),
            data: args.instruction_data()?,
        })
    }
}

impl ExecuteStep {
    pub(crate) fn first_principal(&self) -> Option<Address> {
        self.principals.first().copied()
    }

    fn view<'s>(&'s self, positions: &'s [u8]) -> StepView<'s> {
        StepView {
            intent: &self.intent,
            outputs: &self.outputs,
            builder_stated: &self.builder_stated,
            rent_cap: self.rent_cap,
            accounts: positions,
            chain_len: self.chain_len,
            supplied: &self.supplied,
            nested_calls: &self.nested_calls,
            builder_program_data: self.builder_program_data,
            chained: (!self.chained.is_empty()).then_some(self.chained.as_slice()),
        }
    }
}

/// The remaining accounts of `execute`, each address once with the union of its roles.
#[derive(Default)]
struct RemainingAccounts(Vec<AccountMeta>);

impl RemainingAccounts {
    fn position(&mut self, meta: AccountMeta) -> Result<u8, PlanError> {
        let found = match self.0.iter().position(|known| known.address == meta.address) {
            Some(found) => found,
            None => {
                self.0.push(readonly(meta.address));
                self.0.len().saturating_sub(1)
            }
        };

        if let Some(known) = self.0.get_mut(found) {
            known.role = known.role.union(meta.role);
        }

        u8::try_from(found).map_err(|_| PlanError::too_many_accounts(found))
    }

    fn role_of(&self, address: &Address) -> AccountRole {
        self.0.iter().find(|meta| meta.address == *address).map_or(AccountRole::Readonly, |meta| meta.role)
    }

    /// The scope that governs `principal` and the accounts of each of its guards, when its own
    /// scope is enforced. Returns the position of each guard's counter.
    fn guards<C: Chain>(&mut self, principal: &Address, chain: &C) -> Result<Vec<u8>, PlanError> {
        let own_address = own_scope(principal)?;
        let Some(own) = registry_scope(chain, &own_address) else { return Ok(Vec::new()) };
        let enforced = own.header.enforcement()? == Enforcement::Enforced;
        let followed = own.header.follows();
        let governing_address = followed.unwrap_or(own_address);
        let governing = match followed {
            Some(followed) => {
                self.position(readonly(followed))?;
                registry_scope(chain, &followed).ok_or(PlanError::Unresolved)?
            }
            None => own,
        };

        if !enforced {
            return Ok(Vec::new());
        }

        governing
            .header
            .guards()?
            .iter()
            .map(|guard| self.guard(guard.program, guard.config, &governing_address, principal))
            .collect()
    }

    /// The executor PDA, the program and the config of one guard, then its counter, which the hook
    /// writes.
    fn guard(
        &mut self,
        program: Address,
        config: Address,
        scope: &Address,
        principal: &Address,
    ) -> Result<u8, PlanError> {
        let executor = find_program_address(&executor_seeds(&program), &REGISTRY_PROGRAM);
        let counter = find_program_address(&[GUARD_COUNTER_SEED, &scope.0, &principal.0], &program);
        let (executor, counter) = executor.zip(counter).ok_or(PlanError::NoRegistryAddress)?;

        [executor, program, config].into_iter().try_for_each(|address| self.position(readonly(address)).map(drop))?;

        self.position(AccountMeta { address: counter, role: AccountRole::Writable })
    }
}

/// `execute` with no step, which pays only the relay fee from `principal` to the fee payer, as a
/// relayed Vector cancel does. `chain` holds the accounts that [`scope_reads`] names for `principal`.
pub fn fee_only_execute<C: Chain>(
    fee_payer: &Address,
    principal: &Address,
    relay_fee: NonZeroU64,
    window: FeeOnlyWindow,
    chain: &C,
) -> Result<Instruction, PlanError> {
    let terms = BundleTerms {
        expires_at: window.expires_at,
        issued_at: window.issued_at,
        principal: Some(*principal),
        relay_fee: Some(relay_fee),
        age: VersionAge::NONE,
        book: None,
        named: Some(*principal),
        reviewer: None,
    };

    terms.execute(Payers { fee: fee_payer, rent: principal }, &[], chain)
}

/// The window that a fee-only `execute` carries. No text shows it.
#[derive(Clone, Copy, Debug)]
pub struct FeeOnlyWindow {
    pub issued_at: u64,
    pub expires_at: u64,
}

/// The accounts that a segment reads before it builds `execute`: each candidate's own scope, and
/// the scope that it follows once its own scope is known.
pub fn scope_reads<C: Chain>(chain: &C, candidates: &[Address]) -> Result<Vec<Address>, PlanError> {
    let scopes = candidates.iter().map(own_scope).collect::<Result<Vec<_>, _>>()?;
    let followed = scopes.iter().filter_map(|scope| registry_scope(chain, scope)?.header.follows());

    Ok(scopes.iter().copied().chain(followed).collect())
}

/// The scope at `address`, when the registry owns a scope there.
fn registry_scope<'c, C: Chain>(chain: &'c C, address: &Address) -> Option<Scope<'c>> {
    let account = chain.account(address).filter(|account| *account.owner == REGISTRY_PROGRAM)?;

    Scope::parse(account.data).ok()
}

fn own_scope(principal: &Address) -> Result<Address, PlanError> {
    intents_registry_client::own_scope_address(principal).map_err(|_| PlanError::NoRegistryAddress)
}

fn readonly(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}
