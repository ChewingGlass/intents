//! The bunker's `execute` that made a `begin_inner_intent`. The registry renders the intent's part
//! of the text, and the bunker adds a suffix from the execute's arguments and checks the owner's
//! signature over both. History builds the suffix again as the bunker does, so it can show the
//! whole text and check the signature of a landed execute.

use std::num::NonZeroU64;

use sdp_intents_client::bunker::{
    bunker_message_suffix, compact_payload, wallet_lookup_owner, BunkerRent, Lane, LaneNonce, MessageAge,
    MessageWindow, OwnerSignatureBuf, RelayFee, BUNKER_PROGRAM, LONGEST_MAXIMUM_SECONDS,
};
use sdp_intents_engine::Chain as _;
use sdp_intents_planner::{AccountMap, CallAuthorization, LandedCall};
use sdp_intents_spec::Address;

use super::landed::ParentCall;

/// The vault and the wallet lookup of an execute, then the payment's recipient and mint.
const VAULT: usize = 1;
const WALLET_LOOKUP: usize = 3;
const PAYMENT_RECIPIENT: usize = 4;
const PAYMENT_MINT: usize = 5;
/// The rent payer among the check's accounts, after the fee payer.
const CHECK_RENT_PAYER: usize = 1;

/// What an execute states for its suffix, and the owner's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunkerExecute {
    vault: Address,
    /// It holds the owner, so history reads it with the call's documents.
    pub(super) wallet_lookup: Address,
    rent_payer: Address,
    relay_fee: Option<RelayFee>,
    issued_at: u64,
    nonce: LaneNonce,
    envelope: Vec<u8>,
    signature: OwnerSignatureBuf,
}

/// The owner's signature of a landed bunker text, and the suffix that the bunker added.
pub struct BunkerSigned {
    owner: Address,
    suffix: String,
    envelope: Vec<u8>,
    signature: OwnerSignatureBuf,
}

impl BunkerExecute {
    /// `None` for an instruction that is not a bunker's `execute`.
    pub fn parse(parent: &ParentCall) -> Option<Self> {
        if parent.program != BUNKER_PROGRAM {
            return None;
        }

        let payload = compact_payload(&parent.data, &parent.accounts).ok()??;
        let signed = payload.signed().ok()?;
        let account = |at: usize| parent.accounts.get(at).copied();
        let relay_fee = match payload.relay_fee {
            None => None,
            Some(amount) => Some(RelayFee {
                mint: account(PAYMENT_MINT)?,
                amount: NonZeroU64::new(amount)?,
                recipient: account(PAYMENT_RECIPIENT)?,
            }),
        };

        Some(Self {
            vault: account(VAULT)?,
            wallet_lookup: account(WALLET_LOOKUP)?,
            rent_payer: *payload.accounts.get(CHECK_RENT_PAYER)?,
            relay_fee,
            issued_at: signed.issued_at,
            nonce: LaneNonce { lane: Lane::try_from(signed.lane).ok()?, value: signed.nonce },
            envelope: signed.envelope.to_vec(),
            signature: signed.signature.to_buf(),
        })
    }

    /// The suffix that the bunker added to the text of `call`, and the owner that the vault's wallet
    /// lookup in `accounts` names. `None` until the wallet lookup is read, or when it is not the
    /// bunker's.
    pub fn signed(&self, call: &LandedCall<'_>, accounts: &AccountMap, cluster: &str) -> Option<BunkerSigned> {
        let lookup = accounts.account(&self.wallet_lookup).filter(|lookup| *lookup.owner == BUNKER_PROGRAM)?;
        let owner = wallet_lookup_owner(lookup.data)?;
        let longest = MessageAge::stored(LONGEST_MAXIMUM_SECONDS);
        let window = MessageWindow::new(self.issued_at, call.expires_at(), self.issued_at, longest).ok()?;

        // The bunker names the vault's rent only when the vault pays it, by the vault's hinted label.
        let vault_label = call.hinted_label(accounts, &self.vault);
        let rent = (self.rent_payer == self.vault).then(|| BunkerRent {
            max_lamports: call.check_rent_cap(),
            vault: &self.vault,
            vault_label: vault_label.as_deref(),
        });
        let suffix = bunker_message_suffix(cluster, &self.nonce, window, rent.as_ref(), self.relay_fee.as_ref());

        Some(BunkerSigned { owner, suffix, envelope: self.envelope.clone(), signature: self.signature.clone() })
    }
}

impl BunkerSigned {
    pub fn authorization(&self) -> CallAuthorization<'_> {
        CallAuthorization {
            owner: self.owner,
            signature: self.signature.as_signature(),
            suffix: self.suffix.as_bytes(),
            envelope: &self.envelope,
        }
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_client::bunker::WALLET_LOOKUP_DISCRIMINATOR;
    use sdp_intents_planner::Account;
    use sdp_intents_registry_client::instruction_discriminator;
    use solana_keypair::Keypair;
    use solana_signer::Signer as _;

    use super::*;
    use crate::services::history::render::SignedText;

    const PART: &str = "chewing.glass/system.token.transfer@1.0.1\n\ntransfer 0.001 SOL";
    const FEE: u64 = 5_000;

    fn borsh(bytes: &[u8]) -> Vec<u8> {
        [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat()
    }

    /// A check with no instructions, labels or witnesses, which expires at 400.
    fn check() -> Vec<u8> {
        let layout = [&0u64.to_le_bytes()[..], &[0, 0, 0], &400u64.to_le_bytes()].concat();
        let vectors = [borsh(b"intent"), borsh(&[]), borsh(&[]), borsh(&[])].concat();

        [&instruction_discriminator("begin_inner_intent")[..], &vectors, &layout, &[0], &borsh(&[]), &borsh(&[]), &[0]]
            .concat()
    }

    /// A SOL-paid execute of `vault` that the relayer pays, with `signature` after an empty envelope.
    fn execute(fee: u64, signature: &[u8]) -> ParentCall {
        let check_accounts = [Address([9; 32]), Address([9; 32])];
        let accounts = [Address([1; 32]), Address([2; 32]), Address([3; 32]), Address([4; 32])]
            .into_iter()
            .chain([Address([5; 32]), Address([0; 32])])
            .chain(check_accounts)
            .collect();
        let stated = [&borsh(&[1, 0, 0])[..], &300u64.to_le_bytes(), &[2], &[7; 32]].concat();
        let data = [
            &instruction_discriminator("execute")[..],
            &[1],
            &fee.to_le_bytes(),
            &stated,
            &borsh(&[]),
            &[0],
            &borsh(signature),
        ]
        .concat();

        ParentCall { program: BUNKER_PROGRAM, data, accounts }
    }

    fn lookup(owner: &Address) -> AccountMap {
        let data = [WALLET_LOOKUP_DISCRIMINATOR.as_slice(), &[1], &owner.0, &[255], &[0; 6]].concat();
        let mut accounts = AccountMap::default();
        accounts.insert_fetched(&[Address([4; 32])], vec![Some(Account { owner: BUNKER_PROGRAM, lamports: 1, data })]);

        accounts
    }

    /// History builds the suffix that the bunker added, so the owner's signature of the whole text
    /// verifies, and a changed fee fails it.
    #[test]
    fn the_suffix_of_a_landed_execute_carries_the_owners_signature() {
        let owner = Keypair::new();
        let owner_address = Address(owner.pubkey().to_bytes());
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let accounts = lookup(&owner_address);
        let unsigned = BunkerExecute::parse(&execute(FEE, &[0; 64])).unwrap();
        let suffix = unsigned.signed(&call, &accounts, "devnet").unwrap().suffix;
        assert!(suffix.contains("\nRelay: 0.000005 SOL to "), "{suffix}");
        let signature = owner.sign_message(format!("{PART}{suffix}").as_bytes());

        let landed = BunkerExecute::parse(&execute(FEE, signature.as_ref())).unwrap();
        let signed = landed.signed(&call, &accounts, "devnet").unwrap();
        let changed = BunkerExecute::parse(&execute(FEE + 1, signature.as_ref())).unwrap();
        let changed = changed.signed(&call, &accounts, "devnet").unwrap();

        assert_eq!(SignedText::of(PART, Some(&signed.authorization())).verified, Some(true));
        assert_eq!(SignedText::of(PART, Some(&changed.authorization())).verified, Some(false));
        assert!(BunkerExecute::signed(&landed, &call, &AccountMap::default(), "devnet").is_none());
    }
}
