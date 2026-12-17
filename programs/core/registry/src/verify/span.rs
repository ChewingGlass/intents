//! The instructions that a begin call checks, read once into one shape. `begin_intent` reads them
//! from the instructions sysvar, where each role is the account's role in the whole transaction.
//! `begin_inner_intent` and an output intent read them from `IndexedInstructions`, where each role is the
//! role that the caller runs the instruction with. Each rule that differs between the three is a
//! `match` on [`SpanKind`].

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::{is_funder_slot, system_funding, FunderSlot, SystemCall};
use intents_engine::{MessageInstruction, Recipe};
use intents_guards::Meta;
use intents_spec::builder::{write_instruction, AccountMetaV1, IndexedInstruction, PassedAccountIndex};
use intents_spec::{AccountRole, Address as SpecAddress, RecipeKind};
use pinocchio::sysvars::instructions::IntrospectedInstruction;

use crate::error::RegistryError;
use crate::intent_args::BuilderRole;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::{position, program_recipe, refused, remote_recipe, static_recipe};

const SYSTEM_PROGRAM: SpecAddress = SpecAddress([0; 32]);

/// One instruction of a span, with the address and the role of each account.
pub struct SpanInstruction<'d> {
    pub program: SpecAddress,
    pub accounts: Vec<Meta>,
    pub data: Cow<'d, [u8]>,
}

impl SpanInstruction<'static> {
    /// The sysvar's data lives only as long as `instruction`, so the data is copied.
    pub fn from_sysvar(instruction: &IntrospectedInstruction<'_>) -> Result<Self> {
        let accounts = (0..instruction.num_account_metas())
            .map(|index| {
                let meta = instruction.get_instruction_account_at(index)?;

                Ok(Meta {
                    address: spec_address(&meta.key),
                    role: AccountRole::new(meta.is_writable(), meta.is_signer()),
                })
            })
            .collect::<Result<_>>()?;

        Ok(Self {
            program: spec_address(instruction.get_program_id()),
            accounts,
            data: Cow::Owned(instruction.get_instruction_data().to_vec()),
        })
    }
}

impl SpanInstruction<'_> {
    pub fn names(&self, address: &SpecAddress) -> bool {
        self.accounts.iter().any(|meta| meta.address == *address)
    }
}

/// `built` with each index looked up in `accounts`.
pub fn from_indexed<'d>(
    built: &[IndexedInstruction<'d>],
    accounts: &[AccountView],
) -> Result<Vec<SpanInstruction<'d>>> {
    let address = |index: PassedAccountIndex| {
        index.of(accounts).map(|view| spec_address(view.address())).ok_or(RegistryError::WrongInstruction)
    };

    built
        .iter()
        .map(|instruction| {
            let metas = instruction.accounts.iter().map(|meta| {
                let role = meta.role().map_err(|_| RegistryError::WrongInstruction)?;

                Ok(Meta { address: address(meta.account)?, role })
            });

            Ok(SpanInstruction {
                program: address(instruction.program)?,
                accounts: metas.collect::<Result<_>>()?,
                data: Cow::Borrowed(instruction.data),
            })
        })
        .collect()
}

/// Fails when a registry instruction that checks intents is in the span, because it would put one
/// intent's instructions inside another's segment.
pub fn refuse_intent_checks(span: &[SpanInstruction<'_>]) -> Result<()> {
    let inside = span.iter().any(|instruction| {
        position::checks_intents(&Address::new_from_array(instruction.program.0), &instruction.data)
    });
    require!(!inside, RegistryError::RegistryInstructionInSpan);

    Ok(())
}

/// Each account of the span with its role in the span.
pub fn roles(span: &[SpanInstruction<'_>]) -> Vec<Meta> {
    span.iter().flat_map(|instruction| instruction.accounts.iter().copied()).collect()
}

/// What differs between the three places that check a span. Each rule that differs is a method.
#[derive(Clone, Copy)]
pub enum SpanKind<'r> {
    /// `begin_intent`. `builder_roles` is what the caller claims. The builder's hash proves it for a
    /// program recipe, and nothing does for a remote one, so `CheckedRoles` checks it against the
    /// sysvar.
    TopLevel { builder_roles: &'r [BuilderRole], assertions: bool },
    /// `begin_inner_intent`. The caller runs each instruction with the roles of the span.
    Inner,
    /// An output intent of an intent output, whose instructions a multisig runs later.
    OutputIntent,
}

impl SpanKind<'_> {
    /// Whether each role of the span must equal the built one. A sysvar role is the union of the
    /// account's roles in the transaction, so the top level checks it in `CheckedRoles` instead.
    pub fn compares_roles(self) -> bool {
        match self {
            SpanKind::TopLevel { .. } => false,
            SpanKind::Inner | SpanKind::OutputIntent => true,
        }
    }

    /// A multisig holds no key of a builder's signer, so an output intent's builder can have none.
    fn allows_builder_signers(self) -> bool {
        match self {
            SpanKind::TopLevel { .. } | SpanKind::Inner => true,
            SpanKind::OutputIntent => false,
        }
    }

    fn refuses_reads(self) -> bool {
        match self {
            SpanKind::TopLevel { .. } | SpanKind::Inner => true,
            SpanKind::OutputIntent => false,
        }
    }

    /// The role of each account of the span that the builder's section takes: at the top level the
    /// roles that the caller claims, and elsewhere the roles of the span.
    fn section_roles(self, span: &[SpanInstruction<'_>]) -> Result<Vec<Meta>> {
        match self {
            SpanKind::TopLevel { builder_roles, .. } => with_roles(span, builder_roles),
            SpanKind::Inner | SpanKind::OutputIntent => Ok(roles(span)),
        }
    }
}

/// What a span is checked against besides its instructions.
pub struct SpanCheck<'v, 'a> {
    pub recipe: &'v Recipe<'v>,
    /// The present signer inputs of `recipe`, which the caller reads once.
    pub signer_inputs: &'v [SpecAddress],
    pub chain: &'v PassedAccounts<'a>,
    pub rent_payer: &'a AccountView,
    /// The stated intent's build, which the builder names as `{builder.intent}`, or empty.
    pub stated_build: &'v [u8],
    pub outputs: &'v [u8],
    pub builder_approval: program_recipe::BuilderApproval<'a>,
}

/// The role that the recipe or the builder states for each account of the span, and the
/// builder's signers. At the top level the stated roles are not yet checked against the sysvar.
pub struct CheckedSpan {
    pub stated: Vec<Meta>,
    pub builder_signers: Vec<SpecAddress>,
}

impl SpanCheck<'_, '_> {
    /// Fails unless the span is what the recipe builds. Only the top level checks a remote or a
    /// shielded recipe, because only there do the assertions, `invokesOnly` and the sysvar roles
    /// bound instructions that nothing rebuilds.
    pub fn check(&self, span: &[SpanInstruction<'_>], kind: SpanKind<'_>) -> Result<CheckedSpan> {
        require!(!(kind.refuses_reads() && self.recipe.interface().is_read()), RegistryError::WrongRecipeKind);

        match self.recipe.implementation().recipe().map_err(|error| refused(error.into()))? {
            RecipeKind::Static => self.check_static(span, kind),
            RecipeKind::Program => self.check_program(span, kind),
            RecipeKind::Remote | RecipeKind::Shielded => match kind {
                SpanKind::TopLevel { builder_roles, assertions } => self.check_remote(span, builder_roles, assertions),
                SpanKind::Inner | SpanKind::OutputIntent => Err(RegistryError::WrongRecipeKind.into()),
            },
            RecipeKind::RemoteTransaction | RecipeKind::Read | RecipeKind::RemoteOutputs => {
                Err(RegistryError::WrongRecipeKind.into())
            }
        }
    }

    fn called(&self) -> program_recipe::CalledRecipe<'_> {
        program_recipe::CalledRecipe { recipe: self.recipe, signer_inputs: self.signer_inputs }
    }

    fn check_static(&self, span: &[SpanInstruction<'_>], kind: SpanKind<'_>) -> Result<CheckedSpan> {
        let roles_claimed = match kind {
            SpanKind::TopLevel { builder_roles, .. } => !builder_roles.is_empty(),
            SpanKind::Inner | SpanKind::OutputIntent => false,
        };
        require!(!roles_claimed, RegistryError::WrongBuilderRoles);
        require!(static_recipe::outputs(self.recipe)? == self.outputs, RegistryError::WrongOutputs);

        let stated = static_recipe::compare(self.recipe, self.chain, span, kind)?;

        Ok(CheckedSpan { stated, builder_signers: Vec::new() })
    }

    fn check_program(&self, span: &[SpanInstruction<'_>], kind: SpanKind<'_>) -> Result<CheckedSpan> {
        let hashed =
            program_recipe::call(self.called(), self.chain, self.rent_payer, self.stated_build, self.builder_approval)?;
        require!(hashed.outputs == self.outputs, RegistryError::WrongOutputs);
        require!(span.len() == hashed.num_instructions, RegistryError::WrongSegmentLayout);

        let stated: Vec<Meta> =
            kind.section_roles(span)?.into_iter().map(|meta| signed_where_signing(meta, &hashed.signing)).collect();
        hashed.check_section(&section(span, &stated)?)?;
        require!(kind.allows_builder_signers() || hashed.signers.is_empty(), RegistryError::UnexpectedSigner);
        require!(hashed.signers.iter().all(|signer| signs(span, signer)), RegistryError::UnsignedBuilderSigner);

        Ok(CheckedSpan { stated, builder_signers: hashed.signers })
    }

    fn check_remote(
        &self,
        span: &[SpanInstruction<'_>],
        builder_roles: &[BuilderRole],
        assertions: bool,
    ) -> Result<CheckedSpan> {
        require!(assertions, RegistryError::RemoteNeedsAssertions);
        remote_recipe::check_outputs(self.recipe, self.outputs)?;
        remote_recipe::check_programs(self.recipe, span)?;

        Ok(CheckedSpan { stated: with_roles(span, builder_roles)?, builder_signers: Vec::new() })
    }
}

/// `meta` with the signer role when `signing` holds its address. The builder library raises its
/// section by the same rule ([`intents_engine::Recipe::signs_intent`]).
pub fn signed_where_signing(meta: Meta, signing: &[SpecAddress]) -> Meta {
    let signer = meta.role.signer() || signing.contains(&meta.address);

    Meta { address: meta.address, role: AccountRole::new(meta.role.writable(), signer) }
}

/// Each account of the span with the role at its place in `roles`, one for each account.
fn with_roles(span: &[SpanInstruction<'_>], roles: &[BuilderRole]) -> Result<Vec<Meta>> {
    let addresses = span.iter().flat_map(|instruction| &instruction.accounts).map(|meta| meta.address);
    require!(addresses.clone().count() == roles.len(), RegistryError::WrongBuilderRoles);

    addresses
        .zip(roles)
        .map(|(address, role)| {
            let role = role.role().map_err(|_| RegistryError::WrongBuilderRoles)?;

            Ok(Meta { address, role })
        })
        .collect()
}

/// The span in the layout of the builder's instruction section, with the roles of `stated`.
fn section(span: &[SpanInstruction<'_>], stated: &[Meta]) -> Result<Vec<u8>> {
    let mut stated = stated.iter();
    let mut bytes = Vec::new();

    for instruction in span {
        let metas = stated.by_ref().take(instruction.accounts.len());
        require!(metas.len() == instruction.accounts.len(), RegistryError::WrongInstruction);

        write_instruction(
            &mut |piece| bytes.extend_from_slice(piece),
            instruction.program,
            metas.map(|meta| -> Result<AccountMetaV1> {
                Ok(AccountMetaV1 { address: meta.address, role: meta.role.into() })
            }),
            &instruction.data,
            || RegistryError::WrongInstruction.into(),
        )?;
    }

    Ok(bytes)
}

fn signs(span: &[SpanInstruction<'_>], signer: &SpecAddress) -> bool {
    span.iter().flat_map(|instruction| &instruction.accounts).any(|meta| meta.role.signer() && meta.address == *signer)
}

/// The fee payer, the payers that may sit only in a funder slot, and the slots that the approved
/// implementation declares besides System's and the associated token account program's. A payer
/// that is a signer input is never guarded: the interface requires that signer, and the
/// postconditions guard it.
pub struct SpanPayers<'d> {
    pub fee: SpecAddress,
    guarded: Vec<SpecAddress>,
    slots: Vec<FunderSlot<'d>>,
}

impl<'d> SpanPayers<'d> {
    pub fn of(recipe: &Recipe<'d>, signer_inputs: &[SpecAddress]) -> Result<Self> {
        let payers = recipe.payers();
        let guarded = [*payers.fee, *payers.rent].into_iter().filter(|payer| !signer_inputs.contains(payer)).collect();
        let slots = recipe.funder_slots().collect::<core::result::Result<_, _>>().map_err(refused)?;

        Ok(Self { fee: *payers.fee, guarded, slots })
    }

    /// Fails unless each guarded payer sits only in a funder slot, and a System funder slot spends
    /// at most the rent of what it funds (F33). So no instruction of the span can take a payer's
    /// lamports for anything but rent.
    pub fn check_slots(&self, span: &[SpanInstruction<'_>]) -> Result<()> {
        for (position, instruction) in span.iter().enumerate() {
            for (index, meta) in instruction.accounts.iter().enumerate() {
                if !self.guarded.contains(&meta.address) {
                    continue;
                }

                let slot = is_funder_slot(&self.slots, &instruction.program, &instruction.data, index);
                require!(slot && funds_rent_only(span, position)?, RegistryError::PayerOutsideFunderSlot);
            }
        }

        Ok(())
    }
}

/// Whether the instruction at `position` spends at most the rent of what it funds. Another program
/// than System sets the lamports of what it creates itself. The call after it counts only inside
/// the span.
fn funds_rent_only(span: &[SpanInstruction<'_>], position: usize) -> Result<bool> {
    let system_call = |position: usize| span.get(position).filter(|instruction| instruction.program == SYSTEM_PROGRAM);
    let addresses = |instruction: &SpanInstruction<'_>| -> Vec<SpecAddress> {
        instruction.accounts.iter().map(|meta| meta.address).collect()
    };
    let Some(instruction) = system_call(position) else { return Ok(true) };

    let next = position.checked_add(1).and_then(system_call);
    let accounts = addresses(instruction);
    let next_accounts = next.map(addresses).unwrap_or_default();
    let call = SystemCall { data: &instruction.data, accounts: &accounts };
    let next_call = next.map(|next| SystemCall { data: &next.data, accounts: &next_accounts });

    let Some(funding) = system_funding(call, next_call) else { return Ok(false) };
    let space = usize::try_from(funding.space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;
    let rent = Rent::get()?.try_minimum_balance(space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;

    Ok(funding.lamports <= rent)
}

impl MessageInstruction for SpanInstruction<'_> {
    fn program(&self) -> SpecAddress {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(SpecAddress, AccountRole)> {
        self.accounts.get(index).map(|meta| (meta.address, meta.role))
    }

    fn data(&self) -> &[u8] {
        &self.data
    }
}

#[cfg(test)]
mod tests {
    use intents_engine::ASSOCIATED_TOKEN_PROGRAM;

    use super::*;

    const PAYER: SpecAddress = SpecAddress([1; 32]);
    const VAULT: SpecAddress = SpecAddress([2; 32]);

    fn instruction(program: SpecAddress, accounts: &[Meta], data: &'static [u8]) -> SpanInstruction<'static> {
        SpanInstruction { program, accounts: accounts.to_vec(), data: Cow::Borrowed(data) }
    }

    /// The vault signs in the span, where the caller claims that it is only readonly.
    fn signed_by_the_vault() -> [SpanInstruction<'static>; 1] {
        [instruction(SpecAddress([3; 32]), &[Meta { address: VAULT, role: AccountRole::ReadonlySigner }], &[])]
    }

    const TOP_LEVEL: SpanKind<'static> =
        SpanKind::TopLevel { builder_roles: &[BuilderRole::new(AccountRole::Readonly)], assertions: true };

    #[test]
    fn only_the_top_level_skips_the_role_compare() {
        assert!(!TOP_LEVEL.compares_roles());
        assert!(SpanKind::Inner.compares_roles());
        assert!(SpanKind::OutputIntent.compares_roles());
    }

    #[test]
    fn a_output_intent_refuses_a_builder_signer() {
        assert!(TOP_LEVEL.allows_builder_signers());
        assert!(SpanKind::Inner.allows_builder_signers());
        assert!(!SpanKind::OutputIntent.allows_builder_signers());
    }

    /// At the top level the section takes the caller's claim, which the builder's hash then proves,
    /// and never the sysvar's union. Elsewhere it takes the roles that the caller runs with.
    #[test]
    fn the_top_level_hashes_the_claimed_roles_and_never_the_sysvar_roles() {
        let span = signed_by_the_vault();
        let claimed = TOP_LEVEL.section_roles(&span).unwrap();
        assert_eq!(claimed, [Meta { address: VAULT, role: AccountRole::Readonly }]);

        for kind in [SpanKind::Inner, SpanKind::OutputIntent] {
            assert_eq!(kind.section_roles(&span).unwrap(), roles(&span));
        }

        let short = SpanKind::TopLevel { builder_roles: &[], assertions: true };
        assert!(short.section_roles(&span).is_err());
    }

    /// F33 holds over every account of the span: a guarded payer outside a funder slot fails, and
    /// one in the associated token account program's funder slot passes.
    #[test]
    fn a_payer_outside_a_funder_slot_fails() {
        let payers = SpanPayers { fee: PAYER, guarded: alloc::vec![PAYER], slots: Vec::new() };
        let writable = |address| Meta { address, role: AccountRole::WritableSigner };
        let spends = [instruction(SpecAddress([3; 32]), &[writable(VAULT), writable(PAYER)], &[])];
        let funds = [instruction(ASSOCIATED_TOKEN_PROGRAM, &[writable(PAYER)], &[1])];

        assert!(payers.check_slots(&spends).is_err());
        assert!(payers.check_slots(&funds).is_ok());
    }
}
