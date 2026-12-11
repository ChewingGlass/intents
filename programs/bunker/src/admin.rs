//! The admin instructions: `propose_owner`, `cancel_owner_proposal`, `configure`, `widen_scope`, `narrow_scope`, `add_vault` and
//! `set_config_authority`. Their only authority is the signer that [`admits`] accepts. A bunker
//! without a config authority accepts a vault of the bunker. A vault signs only through `execute`,
//! which runs an admin intent that the owner signed and calls the instruction as the vault
//! (`execution.rs`). The scope check applies to these intents as to any other. A bunker with a config
//! authority accepts only that key as a signer of the transaction, so an owner-signed admin intent
//! refuses, and a cold key or a Squads vault holds the bunker's configuration.

use anchor_lang::prelude::*;
use anchor_lang::Discriminator;
use sdp_intents_bunker_text::ConfigAuthority;
use sdp_intents_spec::{Address as SpecAddress, Implementation, RecipeKind};

use crate::state::{Bunker, VAULT_SEED};
use crate::BunkerError;

#[cfg(kani)]
mod proofs;

/// The bunker's own instructions that an intent may call. Every other call of the bunker, such as a
/// nested `execute`, stays refused.
const ADMIN_CALLS: [[u8; 8]; 7] = [
    discriminator(crate::instruction::ProposeOwner::DISCRIMINATOR),
    discriminator(crate::instruction::CancelOwnerProposal::DISCRIMINATOR),
    discriminator(crate::instruction::Configure::DISCRIMINATOR),
    discriminator(crate::instruction::WidenScope::DISCRIMINATOR),
    discriminator(crate::instruction::NarrowScope::DISCRIMINATOR),
    discriminator(crate::instruction::AddVault::DISCRIMINATOR),
    discriminator(crate::instruction::SetConfigAuthority::DISCRIMINATOR),
];

pub(crate) const ADMIN_PUBLISHER: SpecAddress =
    SpecAddress(Address::from_str_const("DTvgSWxG4DzPqLntbYM8xMbQY186zYf5D3kNyCmw4PgG").to_bytes());

pub(crate) fn own_calls(implementation: &Implementation<'_>) -> &'static [[u8; 8]] {
    if implementation.id().publisher == ADMIN_PUBLISHER && implementation.recipe() == Ok(RecipeKind::Static) {
        &ADMIN_CALLS
    } else {
        &[]
    }
}

/// An Anchor discriminator as a fixed array. Any other length gives zeros, which the assertion
/// below refuses at build time.
const fn discriminator(bytes: &[u8]) -> [u8; 8] {
    match *bytes {
        [a, b, c, d, e, f, g, h] => [a, b, c, d, e, f, g, h],
        _ => [0; 8],
    }
}

const _: () = {
    let [propose_owner, cancel_owner_proposal, configure, widen_scope, narrow_scope, add_vault, set_config_authority] =
        ADMIN_CALLS;
    assert!(!zero(propose_owner) && !zero(cancel_owner_proposal) && !zero(configure));
    assert!(!zero(widen_scope) && !zero(narrow_scope));
    assert!(!zero(add_vault) && !zero(set_config_authority));
};

const fn zero(bytes: [u8; 8]) -> bool {
    matches!(bytes, [0, 0, 0, 0, 0, 0, 0, 0])
}

/// Proof that a transaction signer may make an admin call: vault `vault_index` of the bunker while
/// it has no config authority, or else the config authority. [`admits`] makes the only one, from an
/// Anchor `Signer`. The writers of the owner and the config authority take one.
pub(crate) struct AdminApproved(());

/// Approves `signer` for an admin call of `bunker` (`AdminApproved`).
pub(crate) fn admits(bunker: &Bunker, signer: &Signer, vault_index: u8) -> Result<AdminApproved> {
    let approved = admitted(bunker.config_authority(), bunker.address(), signer.address(), vault_index);

    approved.ok_or(BunkerError::WrongAuthority.into())
}

fn admitted(config: ConfigAuthority, bunker: &Address, signer: &Address, vault_index: u8) -> Option<AdminApproved> {
    let allowed = match config {
        ConfigAuthority::Owner => {
            let seeds = [VAULT_SEED, bunker.as_ref(), core::slice::from_ref(&vault_index)];

            anchor_lang::find_program_address(&seeds, &crate::ID).0 == *signer
        }
        ConfigAuthority::Key(key) => key.0 == signer.to_bytes(),
    };

    allowed.then_some(AdminApproved(()))
}

/// Moves the epoch and every lane after an admin change or an owner change, so no text signed
/// before it runs. `call_data` names the change: an admin call's data, or the accepted commitment.
pub(crate) fn cancel_unexecuted_texts(bunker: &mut Bunker, call_data: &[u8]) {
    let nonces = bunker.nonces().after_admin_call(call_data);
    bunker.epoch = nonces.epoch;
    bunker.lanes = nonces.lanes;
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_bunker_text::{organization_name_hash, ADMIN_ORGANIZATION};
    use sdp_intents_inner_intent::REGISTRY;
    use sdp_intents_spec::registry::ORGANIZATION_SEED;
    use sdp_intents_spec::wire::{DocumentHeaderV1, DocumentKind, ImplementationDocV1};

    fn publisher(name: &str) -> SpecAddress {
        let seeds = [ORGANIZATION_SEED, &organization_name_hash(name)];

        SpecAddress(anchor_lang::find_program_address(&seeds, &REGISTRY).0.to_bytes())
    }

    fn permitted_calls(publisher: SpecAddress, recipe: RecipeKind) -> &'static [[u8; 8]] {
        let mut document = ImplementationDocV1 {
            header: DocumentHeaderV1::new(DocumentKind::Implementation, core::mem::size_of::<ImplementationDocV1>())
                .unwrap(),
            recipe_kind: recipe.into(),
            ..ImplementationDocV1::default()
        };
        document.id.publisher = publisher;
        let published = Implementation::parse_published(bytemuck::bytes_of(&document)).unwrap();

        own_calls(&published)
    }

    #[test]
    fn only_a_static_implementation_from_the_bunker_organization_supplies_own_calls() {
        assert_eq!(publisher(ADMIN_ORGANIZATION), ADMIN_PUBLISHER);
        assert_eq!(permitted_calls(ADMIN_PUBLISHER, RecipeKind::Static), ADMIN_CALLS);
        assert!(permitted_calls(ADMIN_PUBLISHER, RecipeKind::Program).is_empty());
        assert!(permitted_calls(ADMIN_PUBLISHER, RecipeKind::Flow).is_empty());
        assert!(permitted_calls(publisher("solana.org"), RecipeKind::Static).is_empty());
        assert!(permitted_calls(publisher("bunker.example"), RecipeKind::Static).is_empty());
    }
}
