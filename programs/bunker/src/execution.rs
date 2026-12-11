use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_message_suffix, BunkerRent, Lane, LaneNonce};
use sdp_intents_inner_intent::{InnerIntent, Pda, PdaSigner, RentPolicy, SignedTextPolicy, Step, Steps};
use sdp_intents_spec::Address as SpecAddress;

use crate::fee::RelayPayment;
use crate::own_book::BookBeforeSpan;
use crate::owner_signature::{self, signed_form, OwnerSignatureArgs};
use crate::policy;
use crate::state::{ApprovedVault, Bunker, VaultSigner};
use crate::ExecuteArgs;
use crate::{BunkerError, CLUSTER};

pub(crate) struct Execution<'a> {
    pub bunker: &'a mut Bunker,
    pub owner_key: Option<&'a UncheckedAccount>,
}

impl Execution<'_> {
    /// The registry checks the intent and writes its part of the text to the scratch account. The
    /// bunker verifies the owner's signature over that part and the suffix before the lane moves and
    /// before any instruction runs. `signature` comes from the args or from the signature buffer.
    pub(crate) fn run(
        &mut self,
        vault: VaultSigner,
        args: &ExecuteArgs<'_>,
        signature: &OwnerSignatureArgs<'_>,
        remaining: &[AccountView],
        payment: Option<&RelayPayment<'_>>,
    ) -> Result<ApprovedVault> {
        let form = signed_form(args.envelope)?;
        let nonce = self.current_nonce(args)?;
        let invocation = crate::compact::expand(args.invocation, remaining)?;
        let outputs = crate::scope_check::check(self.bunker, &invocation.check, remaining)?;
        let pda = Pda::new(*vault.address(), &crate::ID);
        let vault_address = SpecAddress(vault.address().to_bytes());
        let book = BookBeforeSpan::read(vault.address(), remaining)?;
        let inner = InnerIntent::as_pda(
            remaining,
            &invocation.check,
            pda,
            SignedTextPolicy::PdaBook,
            RentPolicy::SignedByOwner,
        )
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
        let maximum = self.bunker.max_message_age.get()?;
        let window = policy::window(args.issued_at, inner.expires_at(), maximum)?;
        let fee = payment.map(RelayPayment::terms);
        let suffix = bunker_message_suffix(CLUSTER, vault.index(), &nonce, window, rent.as_ref(), fee.as_ref());

        let begun = inner.begin(outputs)?;
        let part = begun.text().map_err(ProgramError::from)?;
        let approved =
            owner_signature::verify(self.bunker, self.owner_key, &form, signature, &[&part, suffix.as_bytes()])?;
        drop(part);
        let vault = vault.approve(approved);

        let signature_hash = signature.hash();
        self.bunker.set_lane(nonce.lane, nonce.next(&signature_hash));
        let seeds = vault.signer_seeds();
        let signer = PdaSigner::new(&seeds, &crate::ID).map_err(ProgramError::from)?;
        self.run_steps(begun.steps(signer, invocation.own_calls)?, &vault)?;

        if book.changed()? {
            self.bunker.move_every_lane(&signature_hash);
        }

        Ok(vault)
    }

    /// Runs the intent's instructions. Each admin call goes back to the bunker, which invokes it as
    /// the vault. No reference into the bunker's account lives across a call, because a call can
    /// resize the account.
    fn run_steps(&mut self, mut steps: Steps<'_>, vault: &ApprovedVault) -> Result<()> {
        loop {
            match steps.advance()? {
                Step::Own(call) => crate::own_call::invoke(self.bunker, vault, call)?,
                Step::Ended(_) => return Ok(()),
            }
        }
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
