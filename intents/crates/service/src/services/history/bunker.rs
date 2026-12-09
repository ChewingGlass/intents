//! The bunker's `execute` that made a `begin_inner_intent`. The registry renders the intent's part
//! of the text, and the bunker adds a suffix from the execute's arguments and checks the owner's
//! signature over both. History builds the suffix again as the bunker does, so it can show the
//! whole text and check the signature of a landed execute.

use std::num::NonZeroU64;

use sdp_intents_client::bunker::execute_accounts::{BUNKER, OWNER_KEY, PAYMENT_MINT, PAYMENT_RECIPIENT, VAULT};
use sdp_intents_client::bunker::{
    bunker_message_suffix, bunker_owner, compact_payload, owner_key_address, BunkerRent, Lane, LaneNonce, MessageAge,
    MessageWindow, MlDsa44, OwnerSignatureBuf, RelayFee, BUNKER_PROGRAM,
};
use sdp_intents_engine::Chain as _;
use sdp_intents_planner::{AccountMap, CallAuthorization, LandedCall};
use sdp_intents_spec::Address;

use super::landed::ParentCall;
use crate::owner_signature::OwnerKey;

/// The rent payer among the check's accounts, after the fee payer.
const CHECK_RENT_PAYER: usize = 1;

/// What an execute states for its suffix, and the owner's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunkerExecute {
    vault: Address,
    vault_index: u8,
    /// It holds the owner, so history reads it with the call's documents.
    pub(super) bunker: Address,
    /// The owner's key account, or the bunker program for an Ed25519 owner. History reads it with
    /// the call's documents.
    pub(super) owner_key: Address,
    rent_payer: Address,
    relay_fee: Option<RelayFee>,
    issued_at: u64,
    nonce: LaneNonce,
    envelope: Vec<u8>,
    /// `None` for an execute that read the signature from a buffer, which its transaction does not
    /// hold.
    signature: Option<OwnerSignatureBuf>,
}

/// The owner's signature of a landed bunker text, and the suffix that the bunker added.
pub struct BunkerSigned {
    owner: Address,
    pub(super) owner_key: OwnerKey,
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
            vault_index: payload.vault_index,
            bunker: account(BUNKER)?,
            owner_key: account(OWNER_KEY)?,
            rent_payer: *payload.accounts.get(CHECK_RENT_PAYER)?,
            relay_fee,
            issued_at: signed.issued_at,
            nonce: LaneNonce { lane: Lane::try_from(signed.lane).ok()?, value: signed.nonce },
            envelope: signed.envelope.to_vec(),
            signature: signed.signature.in_args().map(|signature| signature.to_buf()),
        })
    }

    /// The suffix that the bunker added to the text of `call`, and the owner that the bunker's account
    /// in `accounts` names. `None` until the bunker's account and the owner's key account are read,
    /// when either is not the bunker program's, or when the execute read its signature from a buffer.
    pub fn signed(&self, call: &LandedCall<'_>, accounts: &AccountMap, cluster: &str) -> Option<BunkerSigned> {
        let signature = self.signature.clone()?;
        let bunker = accounts.account(&self.bunker).filter(|bunker| *bunker.owner == BUNKER_PROGRAM)?;
        let owner = bunker_owner(bunker.data)?;
        let owner_key = self.owner(owner, accounts)?;
        let window = MessageWindow::new(self.issued_at, call.expires_at(), self.issued_at, MessageAge::LONGEST).ok()?;

        // The bunker names the vault's rent only when the vault pays it, by the vault's hinted label.
        let vault_label = call.hinted_label(accounts, &self.vault);
        let rent = (self.rent_payer == self.vault).then(|| BunkerRent {
            max_lamports: call.check_rent_cap(),
            vault: &self.vault,
            vault_label: vault_label.as_deref(),
        });
        let suffix = bunker_message_suffix(
            cluster,
            self.vault_index,
            &self.nonce,
            window,
            rent.as_ref(),
            self.relay_fee.as_ref(),
        );

        Some(BunkerSigned { owner, owner_key, suffix, envelope: self.envelope.clone(), signature })
    }

    /// The owner by the account that the execute named in the place of the key account. The bunker
    /// accepts the bunker program there only for an Ed25519 owner, and else only the owner's key
    /// account.
    fn owner(&self, owner: Address, accounts: &AccountMap) -> Option<OwnerKey> {
        if self.owner_key == BUNKER_PROGRAM {
            return Some(OwnerKey::Ed25519(owner));
        }

        if self.owner_key != owner_key_address::<MlDsa44>(&owner).ok()? {
            return None;
        }

        let key_account = accounts.account(&self.owner_key)?;

        OwnerKey::ml_dsa_44(owner, key_account.owner, key_account.data).ok()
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
    use fips204::traits::{KeyGen as _, SerDes as _, Signer as _};
    use sdp_intents_client::bunker::{BunkerHeaderV1, OwnerKeyHeaderV1, OwnerKind, OwnerScheme as _};
    use sdp_intents_planner::Account;
    use sdp_intents_registry_client::instruction_discriminator;
    use sha2::{Digest as _, Sha256};
    use solana_keypair::Keypair;
    use solana_signer::Signer as _;

    use super::*;
    use crate::services::history::render::{SignedText, Signer};

    const PART: &str = "chewing.glass/system.token.transfer@1.0.1\n\ntransfer 0.001 SOL";
    const FEE: u64 = 5_000;
    const BUNKER: Address = Address([1; 32]);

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

    /// A SOL-paid execute of `vault` that the relayer pays, with `owner_key` in the place of the
    /// owner's key account and the signature of `kind` in the args after an empty envelope.
    fn execute(fee: u64, owner_key: Address, kind: u8, signature: &[u8]) -> ParentCall {
        let check_accounts = [Address([9; 32]), Address([9; 32])];
        let accounts = [BUNKER, Address([2; 32]), Address([3; 32]), owner_key, BUNKER_PROGRAM]
            .into_iter()
            .chain([Address([5; 32]), Address([0; 32])])
            .chain(check_accounts)
            .collect();
        let stated = [&borsh(&[1, 0, 0])[..], &300u64.to_le_bytes(), &[2], &[7; 32]].concat();
        let data = [
            &instruction_discriminator("execute")[..],
            &[0, 1],
            &fee.to_le_bytes(),
            &stated,
            &borsh(&[]),
            &[0, kind],
            &borsh(signature),
        ]
        .concat();

        ParentCall { program: BUNKER_PROGRAM, data, accounts }
    }

    fn ed25519_execute(fee: u64, signature: &[u8]) -> ParentCall {
        execute(fee, BUNKER_PROGRAM, 0, signature)
    }

    /// An execute that read the owner's signature from a buffer parses with no signature, so
    /// history checks none.
    #[test]
    fn a_buffered_execute_carries_no_signature() {
        let mut parent = ed25519_execute(FEE, &[7; 64]);
        parent.data.truncate(parent.data.len().saturating_sub(2 + 4 + 64));
        parent.data.push(1);

        assert_eq!(BunkerExecute::parse(&parent).map(|execute| execute.signature), Some(None));
    }

    /// The bunker's account of `owner`, which history reads the owner from.
    fn bunker(owner: &Address) -> AccountMap {
        let data = BunkerHeaderV1::new(owner, OwnerKind::Ed25519, &Address([4; 32])).account_data(&[]).unwrap();
        let mut accounts = AccountMap::default();
        accounts.insert_fetched(&[BUNKER], vec![Some(Account { owner: BUNKER_PROGRAM, lamports: 1, data })]);

        accounts
    }

    /// Whether the owner's signature of a landed execute covers the part and the suffix.
    fn verified(landed: &ParentCall, call: &LandedCall<'_>, accounts: &AccountMap) -> Option<bool> {
        let signed = BunkerExecute::parse(landed)?.signed(call, accounts, "devnet")?;
        let authorization = signed.authorization();

        SignedText::by(PART, Some(&Signer { authorization: &authorization, key: &signed.owner_key })).verified
    }

    /// History builds the suffix that the bunker added, so the owner's signature of the whole text
    /// verifies, and a changed fee fails it.
    #[test]
    fn the_suffix_of_a_landed_execute_carries_the_owners_signature() {
        let owner = Keypair::new();
        let owner_address = Address(owner.pubkey().to_bytes());
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let accounts = bunker(&owner_address);
        let unsigned = BunkerExecute::parse(&ed25519_execute(FEE, &[0; 64])).unwrap();
        let suffix = unsigned.signed(&call, &accounts, "devnet").unwrap().suffix;
        assert!(suffix.contains("\nRelay: 0.000005 SOL to "), "{suffix}");
        assert!(suffix.contains("\nVault: 0\nNetwork: "), "{suffix}");
        let mut of_vault_one = ed25519_execute(FEE, &[0; 64]);
        of_vault_one.data[8] = 1;
        let other_suffix =
            BunkerExecute::parse(&of_vault_one).unwrap().signed(&call, &accounts, "devnet").unwrap().suffix;
        assert!(other_suffix.contains("\nVault: 1\nNetwork: "), "{other_suffix}");
        let signature = owner.sign_message(format!("{PART}{suffix}").as_bytes());

        let landed = ed25519_execute(FEE, signature.as_ref());
        assert_eq!(verified(&landed, &call, &accounts), Some(true));
        assert_eq!(verified(&ed25519_execute(FEE + 1, signature.as_ref()), &call, &accounts), Some(false));

        let signed = BunkerExecute::parse(&landed).unwrap().signed(&call, &accounts, "devnet").unwrap();
        assert_eq!(SignedText::of(PART, Some(&signed.authorization())).verified, Some(true));
        assert!(BunkerExecute::parse(&landed).unwrap().signed(&call, &AccountMap::default(), "devnet").is_none());
    }

    /// An ML-DSA-44 owner's landed execute verifies with the key in the owner's key account. History
    /// waits for that account, and refuses one that another program owns.
    #[test]
    fn a_landed_execute_of_an_ml_dsa_44_owner_verifies_with_its_stored_key() {
        let (public_key, signing_key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[42; 32]);
        let public_key = public_key.into_bytes();
        let owner = Address(Sha256::digest(public_key).into());
        let key_account = owner_key_address::<MlDsa44>(&owner).unwrap();
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let unsigned = BunkerExecute::parse(&execute(FEE, key_account, MlDsa44::KIND, &[0; 2_420])).unwrap();
        let mut accounts = bunker(&owner);
        assert!(unsigned.signed(&call, &accounts, "devnet").is_none());

        let data = [&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes()[..], &public_key, &[0; 20_544]].concat();
        let stored = |program| Some(Account { owner: program, lamports: 1, data: data.clone() });
        accounts.insert_fetched(&[key_account], vec![stored(BUNKER_PROGRAM)]);
        let suffix = unsigned.signed(&call, &accounts, "devnet").unwrap().suffix;
        let text = format!("{PART}{suffix}");
        let signature = signing_key.try_sign_with_seed(&[7; 32], text.as_bytes(), &[]).unwrap();

        let landed = execute(FEE, key_account, MlDsa44::KIND, &signature);
        assert_eq!(verified(&landed, &call, &accounts), Some(true));
        assert_eq!(verified(&execute(FEE + 1, key_account, MlDsa44::KIND, &signature), &call, &accounts), Some(false));
        assert_eq!(verified(&execute(FEE, BUNKER_PROGRAM, MlDsa44::KIND, &signature), &call, &accounts), Some(false));

        let mut foreign = bunker(&owner);
        foreign.insert_fetched(&[key_account], vec![stored(Address([8; 32]))]);
        assert_eq!(verified(&landed, &call, &foreign), None);
    }
}
