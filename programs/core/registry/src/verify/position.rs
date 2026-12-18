//! Where an intent check runs, and which registry instructions check intents.

use anchor_lang::prelude::*;
use solana_instruction::syscalls::get_stack_height;

use crate::error::RegistryError;

const TRANSACTION_LEVEL_STACK_HEIGHT: usize = 1;

/// Fails when `begin_inner_intent` runs as a top-level instruction. Only a program that runs the
/// instructions by CPI calls it, and that program calls `end_intent` after them.
pub fn check_inner() -> Result<()> {
    require!(get_stack_height() > TRANSACTION_LEVEL_STACK_HEIGHT, RegistryError::InnerIntentAtTopLevel);

    Ok(())
}

/// A registry instruction other than an administration instruction or a change to a labels list.
/// Those can be an intent's instructions, such as an approval that the registry builder builds.
/// `execute` and `begin_inner_intent` both classify their built instructions here.
pub fn checks_intents(program: &Address, data: &[u8]) -> bool {
    use crate::instruction as registry;

    const ADMINISTRATION: [&[u8]; 25] = [
        registry::AddLabels::DISCRIMINATOR,
        registry::RemoveLabels::DISCRIMINATOR,
        registry::Approve::DISCRIMINATOR,
        registry::Unapprove::DISCRIMINATOR,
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
        registry::ScopeWiden::DISCRIMINATOR,
        registry::ScopeNarrow::DISCRIMINATOR,
        registry::ScopeSetMaximumAge::DISCRIMINATOR,
        registry::ScopeAddGuard::DISCRIMINATOR,
        registry::ScopeRemoveGuard::DISCRIMINATOR,
        registry::ScopeSetFollows::DISCRIMINATOR,
        registry::ScopeSetLock::DISCRIMINATOR,
        registry::ScopeSetAuthority::DISCRIMINATOR,
        registry::ScopeSetLoosenDelay::DISCRIMINATOR,
        registry::ScopeCancelChange::DISCRIMINATOR,
    ];

    *program == crate::ID && !ADMINISTRATION.iter().any(|discriminator| data.starts_with(discriminator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruction as registry;

    #[test]
    fn an_intent_endpoint_checks_intents_and_an_administration_call_does_not() {
        let intent_calls: [&[u8]; 6] = [
            registry::BeginInnerIntent::DISCRIMINATOR,
            registry::CheckRenderV1::DISCRIMINATOR,
            registry::CheckDirectV1::DISCRIMINATOR,
            registry::EndIntent::DISCRIMINATOR,
            registry::Execute::DISCRIMINATOR,
            registry::BuildAdminV1::DISCRIMINATOR,
        ];

        for data in intent_calls {
            assert!(checks_intents(&crate::ID, data));
            assert!(!checks_intents(&Address::new_from_array([1; 32]), data));
        }

        assert!(!checks_intents(&crate::ID, registry::Approve::DISCRIMINATOR));
        assert!(!checks_intents(&crate::ID, registry::AddLabels::DISCRIMINATOR));
    }
}
