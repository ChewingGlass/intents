//! A program recipe: the builder runs again by CPI in executed mode, and returns its instructions
//! and outputs in `BuiltV1`, with each account as its position in the builder call. A list too large for return data comes back as the SHA-256 of the
//! instruction section in `HashedReadyV1`, and the caller supplies the instructions. The rent payer
//! is the builder's last account, so the placeholder is that position.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_guards::Meta;
use intents_spec::builder::pin::BuilderPin;
use intents_spec::builder::{
    Built as BuiltV1, BuiltAddress, HashedReady, IndexedInstruction, IndexedMetaV1, PassedAccountIndex,
};
use pinocchio::cpi::{get_return_data, invoke_with_slice};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::state::builder_deployment::check_deployment;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::refused;
use crate::verify::span::{self, SpanInstruction};

/// The call of the builder, in the form that a CPI takes.
struct BuilderCall<'a> {
    program: Address,
    data: Vec<u8>,
    accounts: Vec<&'a AccountView>,
}

#[derive(Clone, Copy)]
pub struct BuilderApproval<'a> {
    pub pin: Option<BuilderPin>,
    pub program_data: &'a [AccountView],
}

impl BuilderApproval<'_> {
    fn check(&self, builder: &Address, chain: &PassedAccounts<'_>) -> Result<()> {
        let Some(pin) = self.pin else { return Ok(()) };
        let view = chain.view(&spec_address(builder)).ok_or(RegistryError::BuilderDeployment)?;

        check_deployment(pin, view, self.program_data)
    }
}

/// What the builder returned in executed mode: its instructions, the interface's outputs in borsh,
/// and the builder's program.
pub struct Built {
    pub instructions: BuiltList,
    pub outputs: Vec<u8>,
    pub builder: intents_spec::Address,
}

pub enum BuiltList {
    Listed(Vec<SpanInstruction<'static>>),
    /// The SHA-256 of the instruction section, and the count of its instructions.
    Hashed {
        hash: [u8; 32],
        count: usize,
    },
}

impl Built {
    pub fn len(&self) -> usize {
        match &self.instructions {
            BuiltList::Listed(instructions) => instructions.len(),
            BuiltList::Hashed { count, .. } => *count,
        }
    }

    /// Whether `section`, in the layout of the instruction section, holds the built instructions.
    pub fn holds(&self, section: &[u8]) -> Result<bool> {
        Ok(match &self.instructions {
            BuiltList::Listed(instructions) => span::section(instructions, &span::roles(instructions))? == section,
            BuiltList::Hashed { hash, .. } => anchor_lang::sha256(section) == *hash,
        })
    }
}

/// A recipe whose builder the registry calls, and its present signer inputs, which the caller
/// reads once.
#[derive(Clone, Copy)]
pub struct CalledRecipe<'r> {
    pub recipe: &'r Recipe<'r>,
    pub signer_inputs: &'r [intents_spec::Address],
}

/// Calls the builder. `chain` holds the implementation's accounts, then the accounts of the builder's last
/// round. `stated_build` is the stated intent's build, which the builder names as `{builder.intent}`.
pub fn call<'a>(
    called: CalledRecipe<'_>,
    chain: &PassedAccounts<'a>,
    rent_payer: &'a AccountView,
    stated_build: &[u8],
    approval: BuilderApproval<'_>,
) -> Result<Built> {
    let table_len = called.recipe.implementation().accounts().map_err(|error| refused(error.into()))?.len();
    let extra_accounts: Vec<intents_spec::Address> =
        chain.views.get(table_len..).unwrap_or_default().iter().map(|view| spec_address(view.address())).collect();

    call_with(called, chain, &extra_accounts, rent_payer, stated_build, approval)
}

/// Calls the builder with the accounts of its last round in `extra_accounts`. Each output that the
/// implementation binds must be the address of its account.
pub(crate) fn call_with<'a>(
    called: CalledRecipe<'_>,
    chain: &PassedAccounts<'a>,
    extra_accounts: &[intents_spec::Address],
    rent_payer: &'a AccountView,
    stated_build: &[u8],
    approval: BuilderApproval<'_>,
) -> Result<Built> {
    let recipe = called.recipe;
    let call = builder_call(called, chain, extra_accounts, rent_payer, stated_build)?;
    approval.check(&call.program, chain)?;
    call.invoke()?;

    let return_data = get_return_data().ok_or(RegistryError::BadBuilderResult)?;
    require!(*return_data.program_id() == call.program, RegistryError::BadBuilderResult);

    let built = match BuiltV1::parse(return_data.as_slice()) {
        Ok(built) => listed(&built, &call.accounts, &guarded_payers(called)),
        Err(_) => hashed(return_data.as_slice()),
    }?;
    recipe.check_bound_outputs(&built.outputs).map_err(|_| RegistryError::WrongOutputs)?;

    Ok(Built { builder: spec_address(&call.program), ..built })
}

/// The fee payer, unless it signs the intent as a signer input or as the rent payer
/// ([`Recipe::signing_addresses`]).
fn guarded_payers(CalledRecipe { recipe, signer_inputs }: CalledRecipe<'_>) -> Vec<intents_spec::Address> {
    let fee = *recipe.payers().fee;
    let signs = recipe.signing_addresses(signer_inputs).any(|signer| *signer == fee);

    [fee].into_iter().filter(|_| !signs).collect()
}

/// Each index of the build is a position in the builder call's `accounts`, or an inline address. A
/// build names a guarded payer as a signer only through the rent payer's slot, the last account.
fn listed(built: &BuiltV1<'_>, accounts: &[&AccountView], guarded: &[intents_spec::Address]) -> Result<Built> {
    let rent_payer_slot = accounts.len().checked_sub(1);
    let address = |index: PassedAccountIndex| match built.locate(index, accounts) {
        Some(BuiltAddress::Account(view)) => Ok(spec_address(view.address())),
        Some(BuiltAddress::Inline(address)) => Ok(*address),
        None => Err(RegistryError::BadBuilderResult),
    };
    let signs_for_a_payer = |meta: &IndexedMetaV1, address: &intents_spec::Address| {
        meta.role().is_ok_and(|role| role.signer())
            && Some(meta.account.position()) != rent_payer_slot
            && guarded.contains(address)
    };
    let instruction = |indexed: core::result::Result<IndexedInstruction<'_>, intents_spec::SpecError>| {
        let indexed = indexed.map_err(|_| RegistryError::BadBuilderResult)?;
        let metas = indexed.accounts.iter().map(|meta| {
            let address = address(meta.account)?;
            require!(!signs_for_a_payer(meta, &address), RegistryError::UnexpectedSigner);

            Ok(Meta { address, role: meta.role().map_err(|_| RegistryError::BadBuilderResult)? })
        });

        Ok(SpanInstruction {
            program: address(indexed.program)?,
            accounts: metas.collect::<Result<_>>()?,
            data: Cow::Owned(indexed.data.to_vec()),
        })
    };
    let instructions = built.instructions.map(instruction).collect::<Result<_>>()?;

    Ok(Built {
        instructions: BuiltList::Listed(instructions),
        outputs: built.outputs.to_vec(),
        builder: Default::default(),
    })
}

/// The builder library writes no signer, so a result that names one is not the library's.
fn hashed(return_data: &[u8]) -> Result<Built> {
    let hashed = HashedReady::parse(return_data).map_err(|_| RegistryError::BadBuilderResult)?;
    require!(hashed.signers.is_empty(), RegistryError::BadBuilderResult);

    let list =
        BuiltList::Hashed { hash: hashed.fixed.instructions_hash, count: usize::from(hashed.fixed.num_instructions) };

    Ok(Built { instructions: list, outputs: hashed.outputs.to_vec(), builder: Default::default() })
}

fn builder_call<'a>(
    CalledRecipe { recipe, signer_inputs }: CalledRecipe<'_>,
    chain: &PassedAccounts<'a>,
    extra_accounts: &[intents_spec::Address],
    rent_payer: &'a AccountView,
    stated_build: &[u8],
) -> Result<BuilderCall<'a>> {
    let call = recipe.stated_builder_call(chain, extra_accounts, stated_build).map_err(refused)?;

    let data = call.data().try_fold(Vec::new(), |mut data, segment| {
        data.extend_from_slice(segment.map_err(refused)?.as_slice());

        Ok::<Vec<u8>, anchor_lang::Error>(data)
    })?;

    let called = call
        .accounts()
        .map(|account| {
            let account = account.map_err(refused)?;

            chain.view(account.address).ok_or(RegistryError::WrongRecipeAccount.into())
        })
        .collect::<Result<Vec<_>>>()?;

    let signs = |view: &AccountView| {
        recipe.signing_addresses(signer_inputs).any(|signer| signer.0 == view.address().to_bytes())
    };
    let signing = called.iter().fold(Vec::new(), |mut signing: Vec<&'a AccountView>, view| {
        let first = !signing.iter().any(|signer| signer.address() == view.address());
        if first && signs(view) {
            signing.push(*view);
        }

        signing
    });
    let signing_count = u8::try_from(signing.len()).map_err(|_| RegistryError::WrongBuilderRoles)?;
    require!(recipe.builder_bumps().first() == Some(&signing_count), RegistryError::WrongBuilderRoles);

    let accounts = called.into_iter().chain(signing).chain([rent_payer]).collect();

    Ok(BuilderCall { program: Address::new_from_array(call.program.0), data, accounts })
}

impl BuilderCall<'_> {
    /// Every account is readonly and unsigned, so the builder can change nothing.
    fn invoke(&self) -> Result<()> {
        let metas: Vec<InstructionAccount<'_>> =
            self.accounts.iter().map(|view| InstructionAccount::readonly(view.address())).collect();
        let instruction = InstructionView { program_id: &self.program, data: &self.data, accounts: &metas };

        invoke_with_slice(&instruction, &self.accounts)
    }
}
