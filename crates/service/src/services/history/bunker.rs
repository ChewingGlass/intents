//! The bunker's `execute` that made a `begin_inner_intent`. The registry renders the intent's part
//! of the text, and the bunker adds a suffix from the execute's arguments and checks the owner's
//! signature over both. History builds the suffix again as the bunker does, so it can show the
//! whole text and check the signature of a landed execute against the owner that the bunker had
//! when the execute ran (`owners.rs`).

use std::num::NonZeroU64;

use sdp_intents_client::bunker::execute_accounts::{BUNKER, PAUSE, PAYMENT_MINT, PAYMENT_RECIPIENT, VAULT};
use sdp_intents_client::bunker::BUNKER_PAUSE;
use sdp_intents_client::bunker::{
    bunker_message_suffix, compact_payload, BunkerRent, Lane, LaneNonce, MessageAge, MessageWindow, OwnerSignatureBuf,
    RelayFee, BUNKER_PROGRAM,
};
use sdp_intents_planner::{AccountMap, CallAuthorization, LandedCall};
use sdp_intents_spec::Address;

use super::landed::ProgramCall;
use super::owners::BunkerOwner;
use crate::owner_signature::OwnerKey;

/// The rent payer among the check's accounts, after the fee payer.
const CHECK_RENT_PAYER: usize = 1;

/// An execute that landed before the bunker program's pause names no pause account, so each later
/// account sits one place earlier. History inserts the pause account, so one layout reads both.
fn with_pause(accounts: &[Address]) -> Vec<Address> {
    let mut accounts = accounts.to_vec();
    if accounts.get(PAUSE) != Some(&BUNKER_PAUSE) && accounts.len() >= PAUSE {
        accounts.insert(PAUSE, BUNKER_PAUSE);
    }

    accounts
}

/// What an execute states for its suffix, and the owner's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunkerExecute {
    vault: Address,
    vault_index: u8,
    pub(super) bunker: Address,
    rent_payer: Address,
    relay_fee: Option<RelayFee>,
    issued_at: u64,
    nonce: LaneNonce,
    envelope: Vec<u8>,
    /// `None` for an execute that read the signature from a buffer, which its transaction does not
    /// hold.
    signature: Option<OwnerSignatureBuf>,
}

/// A landed execute, and the owner that the bunker had when it ran. `owner` is `None` when history
/// does not know that owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunkerText {
    pub execute: BunkerExecute,
    pub owner: Option<BunkerOwner>,
}

impl BunkerText {
    pub fn signed(&self, call: &LandedCall<'_>, accounts: &AccountMap, cluster: &str) -> Option<BunkerSigned> {
        self.execute.signed(call, self.owner.as_ref()?, accounts, cluster)
    }
}

/// The owner's signature of a landed bunker text, and the suffix that the bunker added.
pub struct BunkerSigned {
    owner: Address,
    pub(super) owner_key: OwnerKey,
    pub(super) suffix: String,
    envelope: Vec<u8>,
    signature: OwnerSignatureBuf,
}

impl BunkerExecute {
    /// `None` for an instruction that is not a bunker's `execute`.
    pub fn parse(parent: &ProgramCall) -> Option<Self> {
        if parent.program != BUNKER_PROGRAM {
            return None;
        }

        let accounts = with_pause(&parent.accounts);
        let payload = compact_payload(&parent.data, &accounts).ok()??;
        let signed = payload.signed().ok()?;
        let account = |at: usize| accounts.get(at).copied();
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
            rent_payer: *payload.accounts.get(CHECK_RENT_PAYER)?,
            relay_fee,
            issued_at: signed.issued_at,
            nonce: LaneNonce { lane: Lane::try_from(signed.lane).ok()?, value: signed.nonce },
            envelope: signed.envelope.to_vec(),
            signature: signed.signature.in_args().map(|signature| signature.to_buf()),
        })
    }

    /// The suffix that the bunker added to the text of `call`, and the key of `owner`, the owner that
    /// the bunker had when the execute ran. `None` until `accounts` holds the key account of an
    /// ML-DSA-44 owner, when that account is not a complete key of the bunker program, or when the
    /// execute read its signature from a buffer.
    pub fn signed(
        &self,
        call: &LandedCall<'_>,
        owner: &BunkerOwner,
        accounts: &AccountMap,
        cluster: &str,
    ) -> Option<BunkerSigned> {
        let signature = self.signature.clone()?;
        let key_account = match owner.key_account() {
            Some(address) => Some(accounts.get(&address)?),
            None => None,
        };
        let owner_key = OwnerKey::read(owner.kind, owner.owner, key_account).ok()?;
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

        Some(BunkerSigned { owner: owner.owner, owner_key, suffix, envelope: self.envelope.clone(), signature })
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
pub(super) mod tests {
    use fips204::traits::{KeyGen as _, SerDes as _, Signer as _};
    use sdp_intents_client::bunker::{owner_key_address, MlDsa44, OwnerKeyHeaderV1, OwnerKind, OwnerScheme as _};
    use sdp_intents_planner::Account;
    use sdp_intents_registry_client::instruction_discriminator;
    use sha2::{Digest as _, Sha256};
    use solana_keypair::Keypair;
    use solana_signer::Signer as _;

    use super::*;
    use crate::services::history::render::{SignedText, Signer};

    pub(in crate::services::history) const PART: &str =
        "chewing.glass/system.token.transfer@1.0.1\n\ntransfer 0.001 SOL";
    const FEE: u64 = 5_000;
    pub(in crate::services::history) const BUNKER: Address = Address([1; 32]);

    fn borsh(bytes: &[u8]) -> Vec<u8> {
        [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat()
    }

    /// A check with no instructions, labels or witnesses, which expires at 400.
    pub(in crate::services::history) fn check() -> Vec<u8> {
        let layout = [&0u64.to_le_bytes()[..], &[0, 0, 0], &400u64.to_le_bytes()].concat();
        let vectors = [borsh(b"intent"), borsh(&[]), borsh(&[]), borsh(&[])].concat();

        [&instruction_discriminator("begin_inner_intent")[..], &vectors, &layout, &[0], &borsh(&[]), &borsh(&[]), &[0]]
            .concat()
    }

    /// A SOL-paid execute of `vault` that the relayer pays, with `owner_key` in the place of the
    /// owner's key account and the signature of `kind` in the args after an empty envelope.
    pub(in crate::services::history) fn execute(
        fee: u64,
        owner_key: Address,
        kind: u8,
        signature: &[u8],
    ) -> ProgramCall {
        let check_accounts = [Address([9; 32]), Address([9; 32])];
        let accounts = [BUNKER, Address([2; 32]), Address([3; 32]), owner_key, BUNKER_PROGRAM, BUNKER_PAUSE]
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

        ProgramCall { program: BUNKER_PROGRAM, data, accounts }
    }

    pub(in crate::services::history) fn ed25519_execute(fee: u64, signature: &[u8]) -> ProgramCall {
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

    pub(in crate::services::history) fn ed25519(owner: &Keypair) -> BunkerOwner {
        BunkerOwner { owner: Address(owner.pubkey().to_bytes()), kind: OwnerKind::Ed25519 }
    }

    /// An ML-DSA-44 owner from a fixed seed, its signing key, and its complete key account.
    pub(in crate::services::history) struct MlDsa44Owner {
        pub(in crate::services::history) owner: BunkerOwner,
        pub(in crate::services::history) signing_key: fips204::ml_dsa_44::PrivateKey,
        pub(in crate::services::history) key_account: Address,
        pub(in crate::services::history) key_data: Vec<u8>,
    }

    pub(in crate::services::history) fn ml_dsa_44_owner() -> MlDsa44Owner {
        let (public_key, signing_key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[42; 32]);
        let public_key = public_key.into_bytes();
        let owner = BunkerOwner { owner: Address(Sha256::digest(public_key).into()), kind: OwnerKind::MlDsa44 };
        let key_account = owner_key_address::<MlDsa44>(&owner.owner).unwrap();
        let key_data = [&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes()[..], &public_key, &[0; 20_544]].concat();

        MlDsa44Owner { owner, signing_key, key_account, key_data }
    }

    impl MlDsa44Owner {
        pub(in crate::services::history) fn sign(&self, text: &str) -> Vec<u8> {
            self.signing_key.try_sign_with_seed(&[7; 32], text.as_bytes(), &[]).unwrap().to_vec()
        }

        pub(in crate::services::history) fn accounts(&self, program: Address) -> AccountMap {
            let mut accounts = AccountMap::default();
            let stored = Account { owner: program, lamports: 1, data: self.key_data.clone() };
            accounts.insert_fetched(&[self.key_account], vec![Some(stored)]);

            accounts
        }
    }

    /// Whether the signature of a landed execute is the signature of `owner` over the part and the
    /// suffix.
    pub(in crate::services::history) fn verified(
        landed: &ProgramCall,
        owner: &BunkerOwner,
        call: &LandedCall<'_>,
        accounts: &AccountMap,
    ) -> Option<bool> {
        let signed = BunkerExecute::parse(landed)?.signed(call, owner, accounts, "devnet")?;
        let authorization = signed.authorization();

        SignedText::by(PART, Some(&Signer { authorization: &authorization, key: &signed.owner_key })).verified
    }

    /// The suffix that the bunker adds to the text of `landed`.
    pub(in crate::services::history) fn suffix(
        landed: &ProgramCall,
        owner: &BunkerOwner,
        accounts: &AccountMap,
    ) -> String {
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();

        BunkerExecute::parse(landed).unwrap().signed(&call, owner, accounts, "devnet").unwrap().suffix
    }

    /// History builds the suffix that the bunker added, so the owner's signature of the whole text
    /// verifies, and a changed fee fails it. The signature of another owner fails it too.
    #[test]
    fn the_suffix_of_a_landed_execute_carries_the_owners_signature() {
        let (owner, other) = (Keypair::new(), Keypair::new());
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let accounts = AccountMap::default();
        let suffix = suffix(&ed25519_execute(FEE, &[0; 64]), &ed25519(&owner), &accounts);
        assert!(suffix.contains("\nRelay: 0.000005 SOL to "), "{suffix}");
        assert!(suffix.contains("\nVault: 0\nNetwork: "), "{suffix}");
        let mut of_vault_one = ed25519_execute(FEE, &[0; 64]);
        of_vault_one.data[8] = 1;
        let other_suffix = super::tests::suffix(&of_vault_one, &ed25519(&owner), &accounts);
        assert!(other_suffix.contains("\nVault: 1\nNetwork: "), "{other_suffix}");
        let signature = owner.sign_message(format!("{PART}{suffix}").as_bytes());

        let landed = ed25519_execute(FEE, signature.as_ref());
        assert_eq!(verified(&landed, &ed25519(&owner), &call, &accounts), Some(true));
        assert_eq!(
            verified(&ed25519_execute(FEE + 1, signature.as_ref()), &ed25519(&owner), &call, &accounts),
            Some(false)
        );
        assert_eq!(verified(&landed, &ed25519(&other), &call, &accounts), Some(false));

        let signed =
            BunkerExecute::parse(&landed).unwrap().signed(&call, &ed25519(&owner), &accounts, "devnet").unwrap();
        assert_eq!(SignedText::of(PART, Some(&signed.authorization())).verified, Some(true));
    }

    /// An ML-DSA-44 owner's landed execute verifies with the key in the owner's key account. History
    /// waits for that account, and refuses one that another program owns. The account that the
    /// execute names does not choose the key.
    #[test]
    fn a_landed_execute_of_an_ml_dsa_44_owner_verifies_with_its_stored_key() {
        let signer = ml_dsa_44_owner();
        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let unsigned = BunkerExecute::parse(&execute(FEE, signer.key_account, MlDsa44::KIND, &[0; 2_420])).unwrap();
        assert!(unsigned.signed(&call, &signer.owner, &AccountMap::default(), "devnet").is_none());

        let accounts = signer.accounts(BUNKER_PROGRAM);
        let suffix = unsigned.signed(&call, &signer.owner, &accounts, "devnet").unwrap().suffix;
        let signature = signer.sign(&format!("{PART}{suffix}"));

        let landed = execute(FEE, signer.key_account, MlDsa44::KIND, &signature);
        let as_ed25519 = BunkerOwner { kind: OwnerKind::Ed25519, ..signer.owner };
        assert_eq!(verified(&landed, &signer.owner, &call, &accounts), Some(true));
        assert_eq!(
            verified(&execute(FEE + 1, signer.key_account, MlDsa44::KIND, &signature), &signer.owner, &call, &accounts),
            Some(false)
        );
        assert_eq!(
            verified(&execute(FEE, BUNKER_PROGRAM, MlDsa44::KIND, &signature), &as_ed25519, &call, &accounts),
            Some(false)
        );
        assert_eq!(verified(&landed, &signer.owner, &call, &signer.accounts(Address([8; 32]))), None);
    }
}
