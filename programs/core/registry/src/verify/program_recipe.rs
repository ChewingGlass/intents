//! A program recipe: the builder runs again by CPI in hashed mode. Its result gives the length of
//! the built span and the outputs, and its hash must equal the SHA-256 of the built span in the
//! layout of the instruction section.
//!
//! The rent payer is the builder's last account, and the builder hashes its address in place of the
//! placeholder. So the section holds each address as it is, and nothing maps back.
//!
//! The sysvar holds each account's role in the transaction, which can differ from its role in the
//! builder's instruction. So the data of `begin_intent` holds the builder's roles, one byte for each
//! account of the section. The section takes those roles, so the hash proves them, and each
//! account's role in the sysvar must be their union, as [`super::roles`] gives it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_spec::builder::pin::BuilderPin;
use intents_spec::builder::HashedReady;
use pinocchio::cpi::{get_return_data, invoke_with_slice};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::state::builder_deployment::check_deployment;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::refused;

/// The call of the builder, in the form that a CPI takes.
struct BuilderCall<'a> {
    program: Address,
    data: Vec<u8>,
    accounts: Vec<&'a AccountView>,
    /// The accounts that sign the intent. They end the accounts before the rent payer, and the
    /// first byte of `{builder.bumps}` counts them.
    signing: Vec<&'a AccountView>,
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

/// What the builder returned in hashed mode.
pub struct Hashed {
    pub num_instructions: usize,
    pub(crate) instructions_hash: [u8; 32],
    pub(crate) signers: Vec<intents_spec::Address>,
    /// The call's accounts that sign the intent, which the builder raises to the signer role.
    pub(crate) signing: Vec<intents_spec::Address>,
    /// The interface's outputs, in borsh.
    pub outputs: Vec<u8>,
}

impl Hashed {
    /// The section must hash to the builder's hash. `proofs.rs` checks it. It is inlined, so the
    /// callers pay no extra call.
    #[inline(always)]
    pub(super) fn check_section(&self, section: &[u8]) -> Result<()> {
        require!(anchor_lang::sha256(section) == self.instructions_hash, RegistryError::WrongInstructionsHash);

        Ok(())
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
) -> Result<Hashed> {
    let table_len = called.recipe.implementation().accounts().map_err(|error| refused(error.into()))?.len();
    let extra_accounts: Vec<intents_spec::Address> =
        chain.views.get(table_len..).unwrap_or_default().iter().map(|view| spec_address(view.address())).collect();

    call_with(called, chain, &extra_accounts, rent_payer, stated_build, approval)
}

/// Calls the builder with the accounts of its last round in `extra_accounts`. Each output that the
/// implementation binds must be the address of its account. A builder's signer is an account that
/// the builder creates, so it is never a payer, whose key signs for other reasons.
pub(crate) fn call_with<'a>(
    called: CalledRecipe<'_>,
    chain: &PassedAccounts<'a>,
    extra_accounts: &[intents_spec::Address],
    rent_payer: &'a AccountView,
    stated_build: &[u8],
    approval: BuilderApproval<'_>,
) -> Result<Hashed> {
    let recipe = called.recipe;
    let call = builder_call(called, chain, extra_accounts, rent_payer, stated_build)?;
    let signing: Vec<intents_spec::Address> = call.signing.iter().map(|view| spec_address(view.address())).collect();
    approval.check(&call.program, chain)?;
    call.invoke()?;

    let return_data = get_return_data().ok_or(RegistryError::BadBuilderResult)?;
    require!(*return_data.program_id() == call.program, RegistryError::BadBuilderResult);

    let hashed = HashedReady::parse(return_data.as_slice()).map_err(|_| RegistryError::BadBuilderResult)?;
    recipe.check_bound_outputs(hashed.outputs).map_err(|_| RegistryError::WrongOutputs)?;

    let payers = recipe.payers();
    let pays = |signer: &intents_spec::Address| signer == payers.fee || signer == payers.rent;
    require!(!hashed.signers.iter().any(pays), RegistryError::UnexpectedSigner);

    Ok(Hashed {
        num_instructions: usize::from(hashed.fixed.num_instructions),
        instructions_hash: hashed.fixed.instructions_hash,
        signers: hashed.signers.to_vec(),
        signing,
        outputs: hashed.outputs.to_vec(),
    })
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

    let accounts = called.into_iter().chain(signing.iter().copied()).chain([rent_payer]).collect();

    Ok(BuilderCall { program: Address::new_from_array(call.program.0), data, accounts, signing })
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
