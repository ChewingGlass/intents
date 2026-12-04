use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{
    bunker_message_suffix, bunker_rent_text, relay_fee_text, BunkerRent, Lane, LaneNonce, RelayFee,
};
use sdp_intents_inner_intent::{InnerIntent, PdaSigner, RentPolicy, SignedTextPolicy};

use crate::policy;
use crate::state::{BunkerV1, VAULT_SEED};
use crate::CompactExecuteArgs;
use crate::{BunkerError, CLUSTER};

pub(crate) struct Execution<'a> {
    pub bunker: &'a mut Account<BunkerV1>,
    pub wallet_lookup: &'a UncheckedAccount,
    pub vault: Address,
    pub vault_bump: u8,
}

impl Execution<'_> {
    pub(crate) fn run_compact(
        &mut self,
        args: &CompactExecuteArgs<'_>,
        remaining: &[AccountView],
        fee: Option<&RelayFee>,
    ) -> Result<()> {
        let nonce = self.current_nonce(args)?;
        let check = crate::compact::expand(args.invocation, remaining)?;
        let owner = self.bunker.owner;
        let bump = [self.vault_bump];
        let vault_seeds = [VAULT_SEED, owner.as_ref(), &bump];
        let vault = PdaSigner::new(&vault_seeds, &crate::ID).map_err(ProgramError::from)?;
        let inner = InnerIntent::as_pda(remaining, &check, vault, SignedTextPolicy::PdaBook, RentPolicy::SignedByOwner)
            .map_err(ProgramError::from)?;
        let rent = inner
            .rent_allowance()
            .map(|rent| {
                bunker_rent_text(&BunkerRent {
                    payer: sdp_intents_spec::Address(rent.payer.to_bytes()),
                    max_lamports: rent.max_lamports,
                })
            })
            .unwrap_or_default();
        let maximum = policy::maximum(self.wallet_lookup.account(), &owner)?;
        let window = policy::window(args.issued_at, inner.expires_at(), maximum)?;
        let suffix = alloc::format!(
            "{}{}{}",
            rent,
            fee.map(relay_fee_text).unwrap_or_default(),
            bunker_message_suffix(CLUSTER, &sdp_intents_spec::Address(self.vault.to_bytes()), &nonce, window)
        );
        let checked = inner.authorized(&owner, &args.signature, suffix.as_bytes())?;
        self.bunker.set_lane(nonce.lane, nonce.next(&args.signature));

        checked.run()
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
