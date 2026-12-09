use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_message_suffix, BunkerRent, Lane, LaneNonce};
use sdp_intents_inner_intent::{InnerIntent, PdaSigner, RentPolicy, SignedTextPolicy};
use sdp_intents_spec::Address as SpecAddress;

use crate::fee::RelayPayment;
use crate::own_book::BookBeforeSpan;
use crate::owner_signature::{self, signed_form, OwnerSignatureArgs};
use crate::policy;
use crate::state::{Bunker, VAULT_SEED};
use crate::ExecuteArgs;
use crate::{BunkerError, CLUSTER};

pub(crate) struct Execution<'a> {
    pub bunker: &'a mut Bunker,
    pub wallet_lookup: &'a UncheckedAccount,
    pub owner_key: Option<&'a UncheckedAccount>,
    pub vault_bump: u8,
}

impl Execution<'_> {
    /// The registry checks the intent and writes its part of the text to the scratch account. The
    /// bunker verifies the owner's signature over that part and the suffix before the lane moves and
    /// before any instruction runs. `signature` comes from the args or from the signature buffer.
    pub(crate) fn run(
        &mut self,
        args: &ExecuteArgs<'_>,
        signature: &OwnerSignatureArgs<'_>,
        remaining: &[AccountView],
        payment: Option<&RelayPayment<'_>>,
    ) -> Result<()> {
        let form = signed_form(args.envelope)?;
        let nonce = self.current_nonce(args)?;
        let check = crate::compact::expand(args.invocation, remaining)?;
        let outputs = crate::scope_check::check(self.bunker, remaining)?;
        let owner = self.bunker.owner;
        let bump = [self.vault_bump];
        let vault_seeds = [VAULT_SEED, owner.as_ref(), &bump];
        let vault = PdaSigner::new(&vault_seeds, &crate::ID).map_err(ProgramError::from)?;
        let vault_address = SpecAddress(vault.address().to_bytes());
        let book = BookBeforeSpan::read(vault.address(), remaining)?;
        let inner = InnerIntent::as_pda(remaining, &check, vault, SignedTextPolicy::PdaBook, RentPolicy::SignedByOwner)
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
        let suffix = bunker_message_suffix(CLUSTER, &nonce, window, rent.as_ref(), fee.as_ref());

        let begun = inner.begin(outputs)?;
        let part = begun.text().map_err(ProgramError::from)?;
        owner_signature::verify(self.bunker, self.owner_key, &form, signature, &[&part, suffix.as_bytes()])?;
        drop(part);

        let signature_hash = signature.hash();
        self.bunker.set_lane(nonce.lane, nonce.next(&signature_hash));
        begun.run()?;

        if book.changed()? {
            self.bunker.move_every_lane(&signature_hash);
        }

        Ok(())
    }

    /// The nonce of the text's lane, when it is the one that the text names. A text whose lane
    /// moved refuses here, before the registry renders it.
    fn current_nonce(&self, args: &ExecuteArgs<'_>) -> Result<LaneNonce> {
        let lane = Lane::try_from(args.lane).map_err(|_| BunkerError::BadLane)?;
        let nonce = self.bunker.nonces().lane_nonce(lane);
        require!(nonce.value == args.nonce, BunkerError::StaleNonce);

        Ok(nonce)
    }
}
