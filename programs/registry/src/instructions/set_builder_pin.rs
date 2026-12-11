use anchor_lang::prelude::*;
use sdp_intents_spec::builder_pin::{BuilderPin, BuilderPinV1};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{AddressSource, Implementation, RecipeKind};

use crate::error::RegistryError;
use crate::instructions::VersionArgs;
use crate::state::builder_deployment::check_deployment;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;
use crate::state::version::ImplementationVersion;
use crate::state::{spec_address, stored_version};

#[derive(Accounts)]
pub struct SetBuilderPin {
    #[account(mut)]
    pub payer: Signer,
    #[account(
        constraint = organization.authorizes(&interface_index.header()?.approve_authority, authority.address())
            @ RegistryError::WrongAuthority
    )]
    pub authority: Signer,
    #[account(address = interface_index.header()?.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(constraint = interface_index.kind()? == DocumentKind::Interface @ RegistryError::WrongIndexKind)]
    pub interface_index: IndexAccount,
    #[account(
        mut,
        constraint = implementation_index.kind()? == DocumentKind::Implementation @ RegistryError::WrongIndexKind,
        constraint = implementation_index.header()?.interface == *interface_index.address()
            @ RegistryError::WrongAccount
    )]
    pub implementation_index: IndexAccount,
    pub implementation_version: ImplementationVersion,
    pub builder: UncheckedAccount,
    pub program_data: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SetBuilderPinArgs {
    pub version: VersionArgs,
    pub deployment_slot: u64,
}

impl SetBuilderPin {
    pub fn check_pin(&self, args: &SetBuilderPinArgs) -> Result<()> {
        let version = args.version.semver();
        let index = self.implementation_index.data()?;
        let index = Index::parse(&index)?;
        index.live_entry(&version)?;

        let document = self.implementation_version.document()?;
        let implementation = Implementation::parse_published(&document).map_err(|_| RegistryError::BadDocument)?;
        let id = implementation.id();
        require!(
            id.publisher == spec_address(&index.header.organization)
                && id.name_hash == index.header.name_hash
                && stored_version(&id.version) == version,
            RegistryError::WrongAccount
        );
        require!(implementation.recipe().ok() == Some(RecipeKind::Program), RegistryError::WrongRecipeKind);
        check_statically_named_program(implementation, self.builder.address())?;

        check_deployment(self.pin(args), self.builder.account(), core::slice::from_ref(self.program_data.account()))
    }

    fn pin(&self, args: &SetBuilderPinArgs) -> BuilderPin {
        BuilderPin { program: spec_address(self.builder.address()), deployment_slot: args.deployment_slot }
    }
}

fn check_statically_named_program(implementation: Implementation<'_>, program: &Address) -> Result<()> {
    let call = implementation.instructions().ok().and_then(|calls| calls.first()).ok_or(RegistryError::BadDocument)?;
    let source = implementation
        .accounts()
        .ok()
        .and_then(|accounts| accounts.get(usize::from(call.program)))
        .and_then(|account| account.address().ok())
        .ok_or(RegistryError::BadDocument)?;

    if let AddressSource::Static { address } = source {
        let expected = implementation.addresses().ok().and_then(|addresses| addresses.get(usize::from(address)));
        require!(expected == Some(&spec_address(program)), RegistryError::BuilderDeployment);
    }

    Ok(())
}

pub fn set_builder_pin(ctx: &mut Context<SetBuilderPin>, args: SetBuilderPinArgs) -> Result<()> {
    let accounts = &ctx.accounts;
    let mut index_view = *accounts.implementation_index.account();
    let record = BuilderPinV1::new(bytemuck::cast(args.version.semver()), accounts.pin(&args));

    index::set_builder_pin(&mut index_view, accounts.payer.account(), record)
}
