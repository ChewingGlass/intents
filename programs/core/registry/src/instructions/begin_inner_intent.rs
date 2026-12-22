use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use crate::error::RegistryError;
use crate::intent_args::{AccountCount, EncodedNestedIntents, LabelHints};
use crate::state::fresh::FreshAccount;
use crate::state::index::{ImplementationIndex, InterfaceIndex};
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::verify::{self, SegmentLayout, UncheckedOutputs};

/// The accounts of `begin_inner_intent`. `verify::inner` gives the remaining accounts.
#[derive(Accounts)]
pub struct BeginInnerIntent {
    #[account(mut)]
    pub fee_payer: Signer,
    /// The intent names it as the rent payer.
    pub rent_payer: AddressOnly,
    #[account(address = implementation_index.interface @ RegistryError::WrongAccount)]
    pub interface_index: InterfaceIndex,
    pub implementation_index: ImplementationIndex,
    pub interface_version: InterfaceVersion,
    pub implementation_version: ImplementationVersion,
    /// A new account, which the handler creates.
    #[account(mut, constraint = FreshAccount::looks_new(scratch.account()).is_some() @ RegistryError::ScratchNotNew)]
    pub scratch: Signer,
    pub system_program: Program<System>,
}

impl BeginInnerIntent {
    /// The interface index, the implementation index, the interface version, then the
    /// implementation version.
    pub fn versions(&self) -> [&AccountView; 4] {
        [
            self.interface_index.account(),
            self.implementation_index.account(),
            self.interface_version.account(),
            self.implementation_version.account(),
        ]
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BeginInnerIntentArgs<'a> {
    /// The intent in its compact binary form (`intents_spec::Intent`).
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh, in interface order.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayout,
    /// The implementation's table and a builder's last round, which start the remaining accounts.
    pub chain_len: AccountCount,
    /// `intents_spec::builder::IndexedInstructions`, which the calling program runs.
    pub instructions: &'a [u8],
    pub nested: EncodedNestedIntents<'a>,
    /// The program data accounts that end the accounts, which approve the builder's pin.
    pub builder_program_data: AccountCount,
    /// `None` costs one byte when a text prints no label, and a v1 transaction has few bytes to
    /// spare.
    pub labels: Option<LabelHints<'a>>,
    /// The calling program picks it from its own state, never from the request.
    pub unchecked_outputs: UncheckedOutputs,
}

pub fn begin_inner_intent(ctx: &mut Context<BeginInnerIntent>, args: BeginInnerIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::begin_inner_intent(&ctx.accounts, passed, args)
}

#[cfg(test)]
mod tests {
    use anchor_lang::TryAccounts;

    use super::*;

    #[test]
    fn squads_passes_the_fixed_accounts_of_begin_inner_intent() {
        let squads = squads_builder::verify_intent_v1::CHECK_FIXED_ACCOUNTS;

        assert_eq!(<BeginInnerIntent as TryAccounts>::HEADER_SIZE, squads);
    }
}
