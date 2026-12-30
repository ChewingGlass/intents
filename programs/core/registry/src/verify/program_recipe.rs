//! A program recipe: the builder runs again by CPI in executed mode, and returns its instructions
//! and outputs in `BuiltV1`, with each account as its position in the builder call. In `execute`,
//! an implementation that flags a result account gets its `BuiltV1` there, and a `ResultPointerV1`
//! in return data. Elsewhere every account is readonly, and the result must fit return data. The
//! rent payer is the builder's last account, so the placeholder is that position.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_engine::Recipe;
use intents_spec::builder::pin::BuilderPin;
use intents_spec::builder::{
    Built as BuiltV1, BuiltAddress, IndexedInstruction, IndexedMetaV1, PassedAccountIndex, ResultKind, ResultPointerV1,
    RESULT_ACCOUNT_LEN,
};
use intents_spec::AccountV1;
use pinocchio::cpi::{get_return_data, invoke_with_slice};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::state::builder_deployment::{check_deployment, deployed_slot};
use crate::state::index::ReleaseCutoff;
use crate::state::spec_address;
use crate::verify::build::BuildSource;
use crate::verify::chain::PassedAccounts;
use crate::verify::registry::ResolvedRecipe;
use crate::verify::span::{SpanAccount, SpanInstruction};
use crate::verify::step::InstructionAccounts;
use crate::verify::{collect_sized, collect_with_capacity, refused, static_recipe};

/// The call of the builder, in the form that a CPI takes.
struct BuilderCall<'a> {
    program: Address,
    data: Vec<u8>,
    accounts: Vec<&'a AccountView>,
    result_account: Option<&'a AccountView>,
}

/// The rent payer, which is the builder's last account, and the result account that it topped up.
#[derive(Clone, Copy)]
pub struct RentPayer<'a> {
    pub view: &'a AccountView,
    pub result_account: Option<ResultAccount<'a>>,
}

/// The account that the implementation flags as its result account, at `position` in its table.
#[derive(Clone, Copy)]
pub struct ResultAccount<'a> {
    pub view: &'a AccountView,
    pub position: usize,
    pub topped_up: u64,
}

impl<'a> ResultAccount<'a> {
    /// Tops the account up from `rent_payer` to the rent-exempt minimum of `RESULT_ACCOUNT_LEN`. It
    /// runs before the chain borrows the rent payer. `resolve` then checks the address, and a wrong
    /// account fails the instruction with its transfer.
    pub fn top_up(recipe: &Recipe<'_>, table: &'a [AccountView], rent_payer: &AccountView) -> Result<Option<Self>> {
        let accounts = recipe.implementation().accounts().map_err(refused)?;
        let Some(position) = accounts.iter().position(AccountV1::result) else {
            return Ok(None);
        };

        let view = table.get(position).ok_or(RegistryError::WrongRecipeAccount)?;
        let minimum = Rent::get()?.try_minimum_balance(RESULT_ACCOUNT_LEN)?;
        // allow-account-check: the implementation names the account, which can be empty
        let topped_up = minimum.saturating_sub(view.lamports());

        if topped_up > 0 {
            pinocchio_system::instructions::Transfer { from: rent_payer, to: view, lamports: topped_up }.invoke()?;
        }

        Ok(Some(Self { view, position, topped_up }))
    }
}

/// Fails unless the builder's deployment matches `pin` and is old enough for `cutoff`. An unpinned
/// builder with no cutoff passes, and needs no program data. The registry's own code runs this check,
/// so no cutoff applies to the registry as a builder.
fn check_builder(
    pin: Option<BuilderPin>,
    cutoff: &ReleaseCutoff,
    builder: &Address,
    chain: &PassedAccounts<'_>,
    program_data: &[AccountView],
) -> Result<()> {
    let cutoff = match *builder == crate::ID {
        true => &ReleaseCutoff::NONE,
        false => cutoff,
    };
    if pin.is_none() && !cutoff.checks_deploys() {
        return Ok(());
    }

    let view = chain.view(&spec_address(builder)).ok_or(RegistryError::BuilderDeployment)?;
    let program = Loaded::load(*view).map_err(|_| RegistryError::BuilderDeployment)?;
    let deployed = match pin {
        Some(pin) => check_deployment(pin, &program, program_data).map(|()| pin.deployment_slot)?,
        None => deployed_slot(&program, program_data)?,
    };
    require!(cutoff.admits_deploy(deployed), RegistryError::BuilderTooNew);

    Ok(())
}

/// What the builder returned in executed mode: its instructions, the interface's outputs in borsh,
/// and the builder's program.
pub struct BuilderResult {
    pub instructions: Vec<SpanInstruction<'static>>,
    pub outputs: Vec<u8>,
    pub builder: intents_spec::Address,
}

/// Calls the builder once its deployment is old enough for the source's cutoff. The source's chain
/// holds the implementation's accounts, then the accounts of the builder's last round. The builder
/// names the step's nested call as `{builder.nestedCall}`. Each output that the implementation binds
/// must be the address of its account.
pub fn call<'a>(
    source: &BuildSource<'_, 'a>,
    resolved: &ResolvedRecipe<'_>,
    rent_payer: RentPayer<'a>,
) -> Result<BuilderResult> {
    let BuildSource { chain, step, program_data, cutoff, accounts, .. } = source;
    let recipe = resolved.recipe();
    let table_len = recipe.implementation().accounts().map_err(refused)?.len();
    let extra_accounts: Vec<intents_spec::Address> =
        chain.views.get(table_len..).unwrap_or_default().iter().map(|view| spec_address(view.address())).collect();
    let call = builder_call(resolved, chain, &extra_accounts, rent_payer, step.nested_calls)?;
    check_builder(resolved.pin(), cutoff, &call.program, chain, program_data)?;
    call.invoke()?;

    let return_data = get_return_data().ok_or(RegistryError::BadBuilderResult)?;
    require!(*return_data.program_id() == call.program, RegistryError::BadBuilderResult);

    let guarded = guarded_payer(resolved);
    let built = match call.result_account {
        Some(account) => call.read_result_account(account, return_data.as_slice(), guarded.as_slice(), *accounts),
        None => call.read(return_data.as_slice(), guarded.as_slice(), *accounts),
    }?;
    recipe.check_bound_outputs(&built.outputs).map_err(|_| RegistryError::WrongOutputs)?;

    Ok(built)
}

/// The fee payer, unless it signs the intent as a signer input or as the rent payer
/// ([`Recipe::signing_addresses`]).
fn guarded_payer(resolved: &ResolvedRecipe<'_>) -> Option<intents_spec::Address> {
    let recipe = resolved.recipe();
    let fee = *recipe.payers().fee;
    let signs = recipe.signing_addresses(resolved.signer_inputs()).any(|signer| *signer == fee);

    (!signs).then_some(fee)
}

/// Each index of the build is a position in the builder call's `accounts`, or an inline address of
/// one of `instruction_accounts`. A build names a guarded payer as a signer only through the rent payer's slot, the
/// last account.
fn listed(
    built: &BuiltV1<'_>,
    call: &BuilderCall<'_>,
    guarded: &[intents_spec::Address],
    instruction_accounts: &dyn InstructionAccounts,
) -> Result<BuilderResult> {
    let accounts = &call.accounts;
    let builder = spec_address(&call.program);
    let rent_payer_slot = accounts.len().checked_sub(1);
    let view = |index: PassedAccountIndex| match built.locate(index, accounts) {
        Some(BuiltAddress::Account(view)) => Ok(**view),
        Some(BuiltAddress::Inline(address)) => {
            instruction_accounts.find(address).ok_or(RegistryError::WrongInstruction)
        }
        None => Err(RegistryError::BadBuilderResult),
    };
    let signs_for_a_payer = |meta: &IndexedMetaV1, address: &intents_spec::Address| {
        meta.role().is_ok_and(|role| role.signer())
            && Some(meta.account.position()) != rent_payer_slot
            && guarded.contains(address)
    };
    let instruction = |indexed: core::result::Result<IndexedInstruction<'_>, intents_spec::SpecError>| -> Result<_> {
        let indexed = indexed.map_err(|_| RegistryError::BadBuilderResult)?;
        let metas = indexed.accounts.iter().map(|meta| -> Result<SpanAccount> {
            let view = view(meta.account)?;
            require!(!signs_for_a_payer(meta, &spec_address(view.address())), RegistryError::UnexpectedSigner);

            Ok(SpanAccount { key: view, role: meta.role().map_err(|_| RegistryError::BadBuilderResult)? })
        });

        Ok(SpanInstruction {
            program: view(indexed.program)?,
            accounts: collect_sized(metas)?,
            data: Cow::Owned(indexed.data.to_vec()),
        })
    };
    let instructions = collect_with_capacity(built.instructions.len(), built.instructions.map(instruction))?;

    Ok(BuilderResult { instructions, outputs: built.outputs.to_vec(), builder })
}

/// `nested_calls` as a borsh `Vec<u8>`, or empty for a step with none.
fn as_borsh(nested_calls: &[u8]) -> Result<Vec<u8>> {
    if nested_calls.is_empty() {
        return Ok(Vec::new());
    }

    let len = u32::try_from(nested_calls.len()).map_err(|_| RegistryError::WrongNestedIntent)?;

    Ok([&len.to_le_bytes()[..], nested_calls].concat())
}

fn builder_call<'a>(
    resolved: &ResolvedRecipe<'_>,
    chain: &PassedAccounts<'a>,
    extra_accounts: &[intents_spec::Address],
    rent_payer: RentPayer<'a>,
    nested_calls: &[u8],
) -> Result<BuilderCall<'a>> {
    let recipe = resolved.recipe();
    let nested_calls = as_borsh(nested_calls)?;
    let call = recipe.nesting_builder_call(chain, extra_accounts, &nested_calls).map_err(refused)?;

    let data = static_recipe::data(&call)?;

    let called = call.accounts().map(|account| -> Result<&'a AccountView> {
        let account = account.map_err(refused)?;

        Ok(chain.view(account.address).ok_or(RegistryError::WrongRecipeAccount)?)
    });
    let called = collect_with_capacity(call.accounts_len(), called)?;

    let signs = |view: &AccountView| {
        recipe.signing_addresses(resolved.signer_inputs()).any(|signer| signer.0 == view.address().to_bytes())
    };
    let stated_signing = recipe.builder_stated().first().copied().map_or(0, usize::from);
    let signing = called.iter().fold(Vec::with_capacity(stated_signing), |mut signing: Vec<&'a AccountView>, view| {
        let first = !signing.iter().any(|signer| signer.address() == view.address());
        if first && signs(view) {
            signing.push(*view);
        }

        signing
    });
    let signing_count = u8::try_from(signing.len()).map_err(|_| RegistryError::WrongRecipeAccount)?;
    require!(recipe.builder_stated().first() == Some(&signing_count), RegistryError::WrongRecipeAccount);

    let accounts = called.into_iter().chain(signing).chain([rent_payer.view]).collect();
    let program = Address::new_from_array(call.program.0);
    let result_account = rent_payer.result_account.map(|account| account.view);

    Ok(BuilderCall { program, data, accounts, result_account })
}

impl<'a> BuilderCall<'a> {
    /// Every account but the result account is readonly, and none signs. So the builder can change
    /// only its result account.
    fn invoke(&self) -> Result<()> {
        let result_address = self.result_account.map(|account| account.address());
        let role = |view: &'a AccountView| match Some(view.address()) == result_address {
            true => InstructionAccount::writable(view.address()),
            false => InstructionAccount::readonly(view.address()),
        };

        let metas: Vec<InstructionAccount<'_>> = self.accounts.iter().copied().map(role).collect();
        let instruction = InstructionView { program_id: &self.program, data: &self.data, accounts: &metas };

        invoke_with_slice(&instruction, &self.accounts)
    }

    /// The `BuiltV1` in `account`, at the place that `pointer` names. The builder must own the
    /// account at its full length, and the pointer must name the account.
    fn read_result_account(
        &self,
        account: &AccountView,
        pointer: &[u8],
        guarded: &[intents_spec::Address],
        instruction_accounts: &dyn InstructionAccounts,
    ) -> Result<BuilderResult> {
        let pointer: &ResultPointerV1 =
            bytemuck::try_from_bytes(pointer).map_err(|_| RegistryError::WrongResultAccount)?;

        let named = self.accounts.get(usize::from(pointer.account_index)).map(|view| view.address());
        // allow-account-check: the implementation names the program that owns the account
        let owned = account.owned_by(&self.program) && account.data_len() == RESULT_ACCOUNT_LEN;
        let built_here = named == Some(account.address()) && pointer.kind.get() == Ok(ResultKind::Built);
        require!(owned && built_here, RegistryError::WrongResultAccount);

        let start = usize::try_from(pointer.offset.get()).map_err(|_| RegistryError::WrongResultAccount)?;
        let len = usize::try_from(pointer.len.get()).map_err(|_| RegistryError::WrongResultAccount)?;
        let end = start.checked_add(len).ok_or(RegistryError::WrongResultAccount)?;
        #[allow(clippy::disallowed_methods, reason = "the check above proves the owner, which a recipe names")]
        let data = account.try_borrow()?;
        let bytes = data.get(start..end).ok_or(RegistryError::WrongResultAccount)?;

        self.read(bytes, guarded, instruction_accounts)
    }

    fn read(
        &self,
        bytes: &[u8],
        guarded: &[intents_spec::Address],
        instruction_accounts: &dyn InstructionAccounts,
    ) -> Result<BuilderResult> {
        let built = BuiltV1::parse(bytes).map_err(|_| RegistryError::BadBuilderResult)?;

        listed(&built, self, guarded, instruction_accounts)
    }
}
