//! A step's instructions: the registry rebuilds those of a static or a program recipe, and a remote
//! or a shielded step supplies its own.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_spec::{Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;
use crate::instructions::StepCore;
use crate::state::index::ReleaseCutoff;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::program_recipe::{self, RentPayer};
use crate::verify::registry::ResolvedRecipe;
use crate::verify::span::{self, Addressed, SpanInstruction};
use crate::verify::step::InstructionAccounts;
use crate::verify::{recipe_kind, refused, static_recipe};

/// An output is one address of 32 bytes.
const OUTPUT_LEN: usize = 32;

/// Where a step's instructions come from, by the kind of its recipe.
#[derive(Clone, Copy)]
pub enum StepBuild {
    /// The engine builds the implementation's instructions.
    Static,
    /// The builder runs again by CPI.
    Program,
    /// The step supplies them, and nothing rebuilds them.
    Supplied,
}

impl StepBuild {
    /// Fails for a recipe kind that `execute` does not run, so no check of a step accepts one.
    pub fn of(recipe: &Recipe<'_>) -> Result<Self> {
        Ok(match recipe_kind(recipe)? {
            RecipeKind::Static => Self::Static,
            RecipeKind::Program => Self::Program,
            RecipeKind::Remote | RecipeKind::Shielded => Self::Supplied,
            RecipeKind::RemoteTransaction | RecipeKind::Read | RecipeKind::RemoteOutputs => {
                return Err(RegistryError::WrongRecipeKind.into())
            }
        })
    }

    /// Whether the registry builds the instructions, itself or by the builder.
    pub fn rebuilt(self) -> bool {
        match self {
            Self::Static | Self::Program => true,
            Self::Supplied => false,
        }
    }
}

/// What a step's build reads besides the recipe. `supplied` holds the instructions of a remote or a
/// shielded step. `program_data` shows that a builder's deployment matches its pin and is old
/// enough for `cutoff`. A builder can name any of `accounts` by its address.
pub struct BuildSource<'s, 'a> {
    pub chain: &'s PassedAccounts<'a>,
    pub step: &'s StepCore<'s>,
    pub supplied: &'s [u8],
    pub program_data: &'a [AccountView],
    pub cutoff: &'s ReleaseCutoff,
    pub accounts: &'s dyn InstructionAccounts,
}

/// The built instructions, and the program that built them. The registry builds a static recipe.
/// Nothing builds supplied instructions.
pub struct Built<'d, A = AccountView> {
    pub instructions: Vec<SpanInstruction<'d, A>>,
    builder: Option<SpecAddress>,
}

impl<'s, 'a> BuildSource<'s, 'a> {
    pub fn build_static(&self, resolved: &ResolvedRecipe<'_>) -> Result<Built<'static>> {
        let recipe = resolved.recipe();
        require!(self.supplied.is_empty(), RegistryError::WrongRecipeKind);
        require!(static_recipe::outputs_match(recipe, self.step.outputs)?, RegistryError::WrongOutputs);

        let instructions = static_recipe::build(resolved, self.chain)?;

        Ok(Built { instructions, builder: Some(spec_address(&crate::ID)) })
    }

    pub fn call_builder(&self, resolved: &ResolvedRecipe<'_>, rent_payer: RentPayer<'a>) -> Result<Built<'static>> {
        require!(self.supplied.is_empty(), RegistryError::WrongRecipeKind);

        let built = program_recipe::call(self, resolved, rent_payer)?;
        require!(built.outputs == self.step.outputs, RegistryError::WrongOutputs);

        Ok(Built { instructions: built.instructions, builder: Some(built.builder) })
    }

    /// The instructions that the step supplies, whose accounts are positions in `own`. The step
    /// states every output, and each output that the implementation binds is the implementation's.
    pub fn supplied(&self, recipe: &Recipe<'_>, own: &[AccountView]) -> Result<Built<'s>> {
        let instructions = span::from_indexed(self.supplied, own)?;
        require!(!instructions.is_empty(), RegistryError::WrongInstruction);

        let count = recipe.interface().outputs().map_err(refused)?.len();
        let (outputs, rest) = self.step.outputs.as_chunks::<OUTPUT_LEN>();
        require!(outputs.len() == count && rest.is_empty(), RegistryError::WrongOutputs);

        recipe.check_bound_outputs(self.step.outputs).map_err(refused)?;

        Ok(Built { instructions, builder: None })
    }
}

impl<A: Addressed> Built<'_, A> {
    /// Only an approved static recipe or the registry's own builder emits a registry instruction,
    /// and only an administration call. So no build runs `execute` again or any other intent check.
    pub fn refuse_registry_instructions(&self) -> Result<()> {
        let registry = spec_address(&crate::ID);
        let trusted = self.builder == Some(registry);
        let refused = |instruction: &SpanInstruction<'_, A>| {
            *instruction.program.spec_address() == registry && !(trusted && is_administration(&instruction.data))
        };
        require!(!self.instructions.iter().any(refused), RegistryError::RegistryInstructionInSpan);

        Ok(())
    }
}

/// Whether `data` calls an administration instruction or changes a labels list. Those can be an
/// intent's instructions, such as an approval that the registry builder builds. The list leaves out
/// `initialize_config`, the buffer instructions, `set_scope_defaults`, `create_own_scope` and
/// `set_builder_pin` on purpose, so no intent runs them. A guard call also passes
/// `crate::verify::guard_calls::check`.
fn is_administration(data: &[u8]) -> bool {
    use crate::instruction as registry;

    const ADMINISTRATION: [&[u8]; 22] = [
        registry::AddLabels::DISCRIMINATOR,
        registry::RemoveLabels::DISCRIMINATOR,
        registry::Approve::DISCRIMINATOR,
        registry::Unlist::DISCRIMINATOR,
        registry::UnapproveVersion::DISCRIMINATOR,
        registry::UpdateIndex::DISCRIMINATOR,
        registry::UpdateApprovals::DISCRIMINATOR,
        registry::Remove::DISCRIMINATOR,
        registry::SetOrganizationAuthority::DISCRIMINATOR,
        registry::Publish::DISCRIMINATOR,
        registry::CreateOrganization::DISCRIMINATOR,
        registry::SetConfig::DISCRIMINATOR,
        registry::SetDefinitionPaused::DISCRIMINATOR,
        registry::SetDefinitionPauseAuthority::DISCRIMINATOR,
        registry::SetDefinitionPauseAdmin::DISCRIMINATOR,
        registry::ScopeCreate::DISCRIMINATOR,
        registry::UpdateScope::DISCRIMINATOR,
        registry::ScopeCancelChange::DISCRIMINATOR,
        registry::ScopeEnsureGuard::DISCRIMINATOR,
        registry::GuardSchedule::DISCRIMINATOR,
        registry::GuardCancel::DISCRIMINATOR,
        registry::GuardCancelByVersion::DISCRIMINATOR,
    ];

    ADMINISTRATION.iter().any(|discriminator| data.starts_with(discriminator))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry_call(data: &'static [u8]) -> SpanInstruction<'static, SpecAddress> {
        SpanInstruction {
            program: spec_address(&crate::ID),
            accounts: Vec::new(),
            data: alloc::borrow::Cow::Borrowed(data),
        }
    }

    fn refuses(data: &'static [u8], builder: Option<SpecAddress>) -> bool {
        let built = Built { instructions: alloc::vec![registry_call(data)], builder };

        built.refuse_registry_instructions().is_err()
    }

    /// Only a static recipe or the registry's own builder emits a registry instruction, and only an
    /// administration call. So no build runs `execute` again.
    #[test]
    fn only_a_trusted_build_emits_an_administration_call() {
        use crate::instruction as registry;

        let registry_build = Some(spec_address(&crate::ID));
        let other_builder = Some(SpecAddress([7; 32]));

        assert!(!refuses(registry::Approve::DISCRIMINATOR, registry_build));
        assert!(!refuses(registry::AddLabels::DISCRIMINATOR, registry_build));
        assert!(refuses(registry::Approve::DISCRIMINATOR, other_builder));
        assert!(refuses(registry::Approve::DISCRIMINATOR, None));

        for data in [
            registry::Execute::DISCRIMINATOR,
            registry::BuildAdminV1::DISCRIMINATOR,
            registry::CheckRenderV1::DISCRIMINATOR,
            registry::CheckDirectV1::DISCRIMINATOR,
        ] {
            assert!(refuses(data, registry_build));
        }
    }

    /// Every handler of the program is in one of the two lists, so a new instruction fails here
    /// until it has a place.
    #[test]
    fn each_instruction_is_an_administration_call_or_left_out() {
        const ADMINISTRATION: [&str; 22] = [
            "add_labels",
            "remove_labels",
            "approve",
            "unlist",
            "unapprove_version",
            "update_index",
            "update_approvals",
            "remove",
            "set_organization_authority",
            "publish",
            "create_organization",
            "set_config",
            "set_definition_paused",
            "set_definition_pause_authority",
            "set_definition_pause_admin",
            "scope_create",
            "update_scope",
            "scope_cancel_change",
            "scope_ensure_guard",
            "guard_schedule",
            "guard_cancel",
            "guard_cancel_by_version",
        ];
        const LEFT_OUT: [&str; 10] = [
            "initialize_config",
            "write_buffer",
            "close_buffer",
            "set_scope_defaults",
            "create_own_scope",
            "set_builder_pin",
            "execute",
            "check_render_v1",
            "check_direct_v1",
            "build_admin_v1",
        ];

        let handler = |line: &'static str| line.trim().strip_prefix("pub fn ")?.split('(').next();
        let mut handlers: Vec<&str> = include_str!("../lib.rs").lines().filter_map(handler).collect();
        let mut listed: Vec<&str> = ADMINISTRATION.iter().chain(&LEFT_OUT).copied().collect();
        handlers.sort_unstable();
        listed.sort_unstable();
        assert_eq!(handlers, listed);

        for name in handlers {
            let discriminator = anchor_lang::sha256(alloc::format!("global:{name}").as_bytes());

            assert_eq!(is_administration(&discriminator[..8]), ADMINISTRATION.contains(&name), "{name}");
        }
    }
}
