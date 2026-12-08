use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_message_suffix, BunkerRent, Lane, LaneNonce};
use sdp_intents_inner_intent::{InnerIntent, OwnerSigned, PdaSigner, RentPolicy, SignedTextPolicy};
use sdp_intents_spec::Address as SpecAddress;

use crate::fee::RelayPayment;
use crate::own_book::BookBeforeSpan;
use crate::policy;
use crate::state::{Bunker, VAULT_SEED};
use crate::CompactExecuteArgs;
use crate::{BunkerError, CLUSTER};

pub(crate) struct Execution<'a> {
    pub bunker: &'a mut Bunker,
    pub wallet_lookup: &'a UncheckedAccount,
    pub vault_bump: u8,
}

impl Execution<'_> {
    pub(crate) fn run_compact(
        &mut self,
        args: &CompactExecuteArgs<'_>,
        remaining: &[AccountView],
        payment: Option<&RelayPayment<'_>>,
    ) -> Result<()> {
        let form = crate::owner_signature::signed_form(args.envelope)?;
        let nonce = self.current_nonce(args)?;
        let relay = payment.and_then(RelayPayment::token_accounts);
        let check = crate::compact::expand(args.invocation, remaining, relay.as_ref())?;
        let outputs = crate::scope_check::check(self.bunker, remaining)?;
        let owner = self.bunker.owner;
        let bump = [self.vault_bump];
        let vault_seeds = [VAULT_SEED, owner.as_ref(), &bump];
        let vault = PdaSigner::new(&vault_seeds, &crate::ID).map_err(ProgramError::from)?;
        let vault_address = SpecAddress(vault.address().to_bytes());
        let book = BookBeforeSpan::read(vault.address(), remaining)?;
        let inner =
            InnerIntent::as_pda(remaining, &check.data, vault, SignedTextPolicy::PdaBook, RentPolicy::SignedByOwner)
                .map_err(ProgramError::from)?;
        let allowance = inner.rent_allowance();
        let vault_label = match allowance {
            Some(_) => inner.signer_label().map_err(ProgramError::from)?,
            None => None,
        };
        let rent = allowance.map(|rent| BunkerRent {
            max_lamports: rent.max_lamports,
            vault: &vault_address,
            vault_label: vault_label.as_deref(),
        });
        let maximum = policy::maximum(self.wallet_lookup.account(), &owner)?;
        let window = policy::window(args.issued_at, inner.expires_at(), maximum)?;
        let fee = payment.map(RelayPayment::terms);
        let suffix = bunker_message_suffix(CLUSTER, &nonce, window, rent.as_ref(), fee.as_ref(), &check.commitment);
        let signed = OwnerSigned { signature: &args.signature, envelope: form.wire() };
        let checked = inner.authorized(&owner, signed, suffix.as_bytes(), outputs)?;
        self.bunker.set_lane(nonce.lane, nonce.next(&args.signature));
        checked.run()?;

        if book.changed()? {
            self.bunker.move_every_lane(&args.signature);
        }

        Ok(())
    }

    /// The nonce of the text's lane, when it is the one that the text names. A text whose lane
    /// moved refuses here, before the registry renders it.
    fn current_nonce(&self, args: &CompactExecuteArgs<'_>) -> Result<LaneNonce> {
        let lane = Lane::try_from(args.lane).map_err(|_| BunkerError::BadLane)?;
        let nonce = self.bunker.nonces().lane_nonce(lane);
        require!(nonce.value == args.nonce, BunkerError::StaleNonce);

        Ok(nonce)
    }
}
