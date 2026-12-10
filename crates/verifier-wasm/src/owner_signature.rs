//! An owner's signature checked by the kind that the chain records, for `@sdp/intents-verifier`'s
//! `ownerSignature`. The module links `owner-schemes`, so a page checks each scheme with the code
//! that the bunker runs.
//!
//! allow-verbose: the request is a wire format that `@sdp/intents-verifier` builds.
//! The input has the layout of the crate doc. Its message is JSON: `{ "identity": base58,
//! "message": base64, "signature": base64, "bunker"?: base58 }`, where `identity` is the 32 bytes in
//! `BunkerV1.owner`. With `bunker`, the kind is the byte that the bunker account records, and the
//! bunker must name the identity. Before `open`, or without `bunker`, the kind is that of the
//! owner's ML-DSA-44 key account, or Ed25519 when the bunker program holds none. A stored-key
//! owner's key comes from that key account, which `OwnerKey::parse` reads as the bunker reads it,
//! and its SHA-256 must be the identity. The caller names no kind and no key.
//!
//! The output is `{ "fetch": [address] }`, `{ "verified": { "ownerKind": u8 } }`, or
//! `{ "error": { code, message } }`.

use std::fmt;

use base64::Engine as _;
use sdp_intents_bunker_text::BUNKER_OWNER_KIND_OFFSET;
use sdp_intents_check_call::bunker::{
    owner_key_address, stored_public_key, BunkerAccount, BunkerAccountError, BUNKER_PROGRAM,
};
use sdp_intents_owner_schemes::ml_dsa_44::PreparedKeyBuf;
use sdp_intents_owner_schemes::{Ed25519, MlDsa44, OwnerKind, OwnerSignature};
use sdp_intents_planner::json::{base58, from_base58};
use sdp_intents_spec::Address;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::Input;

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    BadInput(String),
    UnknownKind,
    /// The bunker account or the key account is not the one that the bunker program writes.
    WrongAccount(&'static str),
    WrongSignature,
    WrongStoredKey,
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::BadInput(_) => "badInput",
            Self::UnknownKind => "unknownOwnerKind",
            Self::WrongAccount(_) => "ownerAccount",
            Self::WrongSignature | Self::WrongStoredKey => "wrongOwnerSignature",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadInput(message) => formatter.write_str(message),
            Self::UnknownKind => formatter.write_str("the bunker names an owner kind that the verifier does not check"),
            Self::WrongAccount(message) => formatter.write_str(message),
            Self::WrongSignature => formatter.write_str("a signature that does not verify over the bytes it signed"),
            Self::WrongStoredKey => formatter.write_str("a stored key that is not the key of the identity"),
        }
    }
}

enum Step {
    Fetch(Vec<Address>),
    Verified(OwnerKind),
}

pub(crate) fn owner_signature_json(input: &[u8]) -> Value {
    match verify(input) {
        Ok(Step::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Step::Verified(kind)) => json!({ "verified": { "ownerKind": kind.get() } }),
        Err(refusal) => json!({ "error": { "code": refusal.code(), "message": refusal.to_string() } }),
    }
}

fn verify(input: &[u8]) -> Result<Step, Refusal> {
    let input = Input::parse(input).map_err(|error| Refusal::BadInput(error.to_string()))?;
    let request = Request::parse(&input.message)?;
    let places = OwnerAccounts::of(&request)?;

    let missing = input.missing(places.bunker.into_iter().chain([places.ml_dsa_44_key]));
    if !missing.is_empty() {
        return Ok(Step::Fetch(missing));
    }

    let kind = places.recorded_kind(&input, &request.identity)?;
    let signed = OwnerSignature::new(kind.get(), &request.signature);
    let checked = match kind {
        OwnerKind::Ed25519 => signed.verify::<Ed25519>(&request.identity.0, &[&request.message]),
        OwnerKind::MlDsa44 => {
            let public_key = places.stored_key(&input, &request.identity)?;
            let prepared = PreparedKeyBuf::prepare(public_key).map_err(|_| Refusal::WrongStoredKey)?;
            let identity = prepared.identity().map_err(|_| Refusal::WrongStoredKey)?;

            signed.verify::<MlDsa44>(identity, &[&request.message])
        }
    };

    checked.map(|()| Step::Verified(kind)).map_err(|_| Refusal::WrongSignature)
}

struct Request {
    identity: Address,
    bunker: Option<Address>,
    message: Vec<u8>,
    signature: Vec<u8>,
}

impl Request {
    fn parse(bytes: &[u8]) -> Result<Self, Refusal> {
        let request: Value = serde_json::from_slice(bytes).map_err(|error| Refusal::BadInput(error.to_string()))?;
        let field = |name: &str| {
            request
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| Refusal::BadInput(format!("the input has no {name}")))
        };
        let base64 = |name: &str| {
            base64::engine::general_purpose::STANDARD
                .decode(field(name)?)
                .map_err(|error| Refusal::BadInput(format!("{name}: {error}")))
        };
        let identity = from_base58(field("identity")?)
            .ok_or_else(|| Refusal::BadInput("the identity is not a base58 address".into()))?;
        let bunker = request
            .get("bunker")
            .map(|bunker| {
                bunker
                    .as_str()
                    .and_then(from_base58)
                    .ok_or_else(|| Refusal::BadInput("the bunker is not a base58 address".into()))
            })
            .transpose()?;

        Ok(Self { identity, bunker, message: base64("message")?, signature: base64("signature")? })
    }
}

/// The bunker account that the request names, and the identity's key account for each kind that
/// stores its key.
struct OwnerAccounts {
    bunker: Option<Address>,
    ml_dsa_44_key: Address,
}

impl OwnerAccounts {
    fn of(request: &Request) -> Result<Self, Refusal> {
        let ml_dsa_44_key = owner_key_address::<MlDsa44>(&request.identity).map_err(Refusal::BadInput)?;

        Ok(Self { bunker: request.bunker, ml_dsa_44_key })
    }

    /// No ML-DSA-44 key account at an Ed25519 owner's seeds can exist, because `register_key` needs
    /// a key whose SHA-256 is the identity.
    fn recorded_kind(&self, input: &Input, identity: &Address) -> Result<OwnerKind, Refusal> {
        let Some(bunker) = self.bunker.and_then(|bunker| input.account(&bunker).flatten()) else {
            return Ok(match input.account(&self.ml_dsa_44_key).flatten() {
                Some(_) => OwnerKind::MlDsa44,
                None => OwnerKind::Ed25519,
            });
        };

        let not_the_bunker = Refusal::WrongAccount("the bunker account does not name the identity as its owner");
        if bunker.owner != BUNKER_PROGRAM {
            return Err(not_the_bunker);
        }

        match BunkerAccount::parse(&bunker.data) {
            Ok(account) if account.owner() == *identity => Ok(account.owner_kind()),
            Err(BunkerAccountError::BadHeader) if names_an_unknown_kind(&bunker.data, identity) => {
                Err(Refusal::UnknownKind)
            }
            Ok(_) | Err(_) => Err(not_the_bunker),
        }
    }

    fn stored_key<'i>(&self, input: &'i Input, identity: &Address) -> Result<&'i [u8], Refusal> {
        let account = input
            .account(&self.ml_dsa_44_key)
            .flatten()
            .filter(|account| account.owner == BUNKER_PROGRAM)
            .ok_or(Refusal::WrongAccount("the bunker holds no key account for the owner"))?;
        let public_key = stored_public_key::<MlDsa44>(&account.data)
            .map_err(|_| Refusal::WrongAccount("the owner's key account is not a complete key account"))?;

        match <[u8; 32]>::from(Sha256::digest(public_key)) == identity.0 {
            true => Ok(public_key),
            false => Err(Refusal::WrongStoredKey),
        }
    }
}

/// Whether `data` is the identity's bunker with an owner kind that this crate does not know, such as
/// one that a later program adds.
fn names_an_unknown_kind(data: &[u8], identity: &Address) -> bool {
    let owner = data.get(8..40);
    let kind = data.get(8 + BUNKER_OWNER_KIND_OFFSET).copied();

    owner == Some(identity.0.as_slice()) && kind.is_some_and(|kind| OwnerKind::try_from(kind).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_check_call::bunker::{BunkerHeaderV1, OwnerKeyHeaderV1};
    use sdp_intents_owner_schemes::OwnerScheme as _;
    use sdp_intents_planner::Account;

    /// RFC 8032, section 7.1, test 2: the one-byte message `0x72`.
    const KEY: [u8; 32] = [
        0x3d, 0x40, 0x17, 0xc3, 0xe8, 0x43, 0x89, 0x5a, 0x92, 0xb7, 0x0a, 0xa7, 0x4d, 0x1b, 0x7e, 0xbc, 0x9c, 0x98,
        0x2c, 0xcf, 0x2e, 0xc4, 0x96, 0x8c, 0xc0, 0xcd, 0x55, 0xf1, 0x2a, 0xf4, 0x66, 0x0c,
    ];
    const SIGNATURE: [u8; 64] = [
        0x92, 0xa0, 0x09, 0xa9, 0xf0, 0xd4, 0xca, 0xb8, 0x72, 0x0e, 0x82, 0x0b, 0x5f, 0x64, 0x25, 0x40, 0xa2, 0xb2,
        0x7b, 0x54, 0x16, 0x50, 0x3f, 0x8f, 0xb3, 0x76, 0x22, 0x23, 0xeb, 0xdb, 0x69, 0xda, 0x08, 0x5a, 0xc1, 0xe4,
        0x3e, 0x15, 0x99, 0x6e, 0x45, 0x8f, 0x36, 0x13, 0xd0, 0xf1, 0x1d, 0x8c, 0x38, 0x7b, 0x2e, 0xae, 0xb4, 0x30,
        0x2a, 0xee, 0xb0, 0x0d, 0x29, 0x16, 0x12, 0xbb, 0x0c, 0x00,
    ];
    const KEY_ACCOUNT_LEN: usize = 21_864;

    fn base64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    /// The bunker that each request names.
    const BUNKER: Address = Address([6; 32]);

    /// The module's input: the request, which names [`BUNKER`], then each account that the caller
    /// fetched.
    fn input(identity: &Address, message: &[u8], signature: &[u8], accounts: &[(Address, Option<Account>)]) -> Vec<u8> {
        let request = json!({
            "identity": base58(identity),
            "bunker": base58(&BUNKER),
            "message": base64(message),
            "signature": base64(signature),
        })
        .to_string();
        let mut bytes = [u32::try_from(request.len()).unwrap().to_le_bytes().as_slice(), request.as_bytes()].concat();
        bytes.extend(u32::try_from(accounts.len()).unwrap().to_le_bytes());

        for (address, account) in accounts {
            let address = base58(address);
            bytes.extend([u8::try_from(address.len()).unwrap()]);
            bytes.extend(address.as_bytes());
            let Some(account) = account else {
                bytes.push(0);
                continue;
            };

            let owner = base58(&account.owner);
            bytes.extend([1, u8::try_from(owner.len()).unwrap()]);
            bytes.extend(owner.as_bytes());
            bytes.extend(account.lamports.to_le_bytes());
            bytes.extend(u32::try_from(account.data.len()).unwrap().to_le_bytes());
            bytes.extend(&account.data);
        }

        bytes
    }

    fn bunker_account(identity: &Address, kind: u8) -> Account {
        let create_key = Address([7; 32]);
        let header =
            BunkerHeaderV1 { owner_kind: kind, ..BunkerHeaderV1::new(identity, OwnerKind::Ed25519, &create_key) };

        Account { owner: BUNKER_PROGRAM, lamports: 1, data: header.account_data(&[]).unwrap() }
    }

    /// The accounts of `identity` as the chain holds them: the bunker when it is open, and the
    /// ML-DSA-44 key account.
    fn chain(identity: &Address, bunker: Option<Account>, key: Option<Account>) -> Vec<(Address, Option<Account>)> {
        vec![(BUNKER, bunker), (owner_key_address::<MlDsa44>(identity).unwrap(), key)]
    }

    fn answer(identity: &Address, message: &[u8], signature: &[u8], accounts: &[(Address, Option<Account>)]) -> Value {
        owner_signature_json(&input(identity, message, signature, accounts))
    }

    #[test]
    fn the_module_asks_for_the_named_bunker_and_the_key_account_first() {
        let identity = Address(KEY);
        let key_account = owner_key_address::<MlDsa44>(&identity).unwrap();

        assert_eq!(
            answer(&identity, &[0x72], &SIGNATURE, &[]),
            json!({ "fetch": [base58(&BUNKER), base58(&key_account)] })
        );
    }

    /// A request that names no bunker reads the kind from the key account alone.
    #[test]
    fn without_a_bunker_the_kind_comes_from_the_key_account() {
        let identity = Address(KEY);
        let key_account = owner_key_address::<MlDsa44>(&identity).unwrap();
        let request =
            json!({ "identity": base58(&identity), "message": base64(&[0x72]), "signature": base64(&SIGNATURE) })
                .to_string();
        let bytes = |accounts: &[u8]| {
            [u32::try_from(request.len()).unwrap().to_le_bytes().as_slice(), request.as_bytes(), accounts].concat()
        };
        let address = base58(&key_account);
        let absent = [&1u32.to_le_bytes()[..], &[u8::try_from(address.len()).unwrap()], address.as_bytes(), &[0]];

        assert_eq!(owner_signature_json(&bytes(&[0; 4])), json!({ "fetch": [address] }));
        assert_eq!(owner_signature_json(&bytes(&absent.concat())), json!({ "verified": { "ownerKind": 0 } }));
    }

    #[test]
    fn an_ed25519_owner_verifies_before_and_after_its_bunker_opens() {
        let identity = Address(KEY);
        let verified = json!({ "verified": { "ownerKind": Ed25519::KIND } });

        assert_eq!(answer(&identity, &[0x72], &SIGNATURE, &chain(&identity, None, None)), verified);
        let opened = chain(&identity, Some(bunker_account(&identity, Ed25519::KIND)), None);
        assert_eq!(answer(&identity, &[0x72], &SIGNATURE, &opened), verified);
        assert_eq!(answer(&identity, &[0x73], &SIGNATURE, &opened)["error"]["code"], "wrongOwnerSignature");
        assert_eq!(answer(&identity, &[0x72], &SIGNATURE[..63], &opened)["error"]["code"], "wrongOwnerSignature");
    }

    /// The kind is the bunker's byte. A bunker that names a stored-key kind needs its key account.
    #[test]
    fn the_kind_comes_from_the_bunker_account() {
        let identity = Address(KEY);
        let ml_dsa = chain(&identity, Some(bunker_account(&identity, MlDsa44::KIND)), None);
        let unknown = chain(&identity, Some(bunker_account(&identity, 2)), None);

        assert_eq!(answer(&identity, &[0x72], &SIGNATURE, &ml_dsa)["error"]["code"], "ownerAccount");
        assert_eq!(
            answer(&identity, &[0x72], &SIGNATURE, &unknown)["error"],
            json!({
                "code": "unknownOwnerKind",
                "message": "the bunker names an owner kind that the verifier does not check",
            })
        );
    }

    #[test]
    fn a_bunker_of_another_owner_or_program_is_refused() {
        let identity = Address(KEY);
        let other = chain(&identity, Some(bunker_account(&Address([9; 32]), Ed25519::KIND)), None);
        let mut foreign = bunker_account(&identity, Ed25519::KIND);
        foreign.owner = Address([5; 32]);

        assert_eq!(answer(&identity, &[0x72], &SIGNATURE, &other)["error"]["code"], "ownerAccount");
        let foreign = chain(&identity, Some(foreign), None);
        assert_eq!(answer(&identity, &[0x72], &SIGNATURE, &foreign)["error"]["code"], "ownerAccount");
    }

    /// An ML-DSA-44 owner from a fixed seed, as the bunker records it: the SHA-256 of its key.
    struct KeyOwner {
        public_key: [u8; 1_312],
        signing_key: fips204::ml_dsa_44::PrivateKey,
    }

    impl KeyOwner {
        fn new(seed: u8) -> Self {
            use fips204::traits::{KeyGen as _, SerDes as _};
            let (public_key, signing_key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);

            Self { public_key: public_key.into_bytes(), signing_key }
        }

        fn identity(&self) -> Address {
            Address(Sha256::digest(self.public_key).into())
        }

        fn sign(&self, message: &[u8]) -> [u8; 2_420] {
            use fips204::traits::Signer as _;

            self.signing_key.try_sign_with_seed(&[7; 32], message, &[]).unwrap()
        }

        /// The key account as `register_key` leaves it, with `public_key` in place of the key.
        fn key_account(&self, public_key: &[u8]) -> Account {
            let mut data = vec![0; KEY_ACCOUNT_LEN];
            data[..8].copy_from_slice(&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes());
            data[8..1_320].copy_from_slice(public_key);

            Account { owner: BUNKER_PROGRAM, lamports: 1, data }
        }
    }

    #[test]
    fn an_ml_dsa_44_owner_verifies_with_the_key_that_its_key_account_holds() {
        let (owner, other) = (KeyOwner::new(42), KeyOwner::new(43));
        let identity = owner.identity();
        let signature = owner.sign(b"send 1 SOL");
        let verified = json!({ "verified": { "ownerKind": MlDsa44::KIND } });
        let before_open = chain(&identity, None, Some(owner.key_account(&owner.public_key)));
        let opened = chain(
            &identity,
            Some(bunker_account(&identity, MlDsa44::KIND)),
            Some(owner.key_account(&owner.public_key)),
        );

        assert_eq!(answer(&identity, b"send 1 SOL", &signature, &before_open), verified);
        assert_eq!(answer(&identity, b"send 1 SOL", &signature, &opened), verified);
        assert_eq!(answer(&identity, b"send 2 SOL", &signature, &opened)["error"]["code"], "wrongOwnerSignature");
        let others = other.sign(b"send 1 SOL");
        assert_eq!(answer(&identity, b"send 1 SOL", &others, &opened)["error"]["code"], "wrongOwnerSignature");

        let swapped = chain(&identity, None, Some(owner.key_account(&other.public_key)));
        assert_eq!(
            answer(&identity, b"send 1 SOL", &signature, &swapped)["error"],
            json!({ "code": "wrongOwnerSignature", "message": "a stored key that is not the key of the identity" })
        );
    }

    /// The key account parses as the bunker parses it: the full length, the header and the kind.
    #[test]
    fn a_partial_or_foreign_key_account_is_refused() {
        let owner = KeyOwner::new(42);
        let identity = owner.identity();
        let signature = owner.sign(b"send 1 SOL");
        let mut partial = owner.key_account(&owner.public_key);
        partial.data.truncate(10_240);
        let mut reserved = owner.key_account(&owner.public_key);
        reserved.data[7] = 1;
        let mut foreign = owner.key_account(&owner.public_key);
        foreign.owner = Address([5; 32]);

        for key in [partial, reserved, foreign] {
            let accounts = chain(&identity, Some(bunker_account(&identity, MlDsa44::KIND)), Some(key));
            assert_eq!(answer(&identity, b"send 1 SOL", &signature, &accounts)["error"]["code"], "ownerAccount");
        }
    }

    #[test]
    fn a_malformed_input_is_refused() {
        let identity = Address(KEY);
        let no_identity = json!({ "message": "", "signature": "" }).to_string();
        let no_message = json!({ "identity": base58(&identity), "signature": "" }).to_string();

        for request in [no_identity, no_message] {
            let bytes =
                [u32::try_from(request.len()).unwrap().to_le_bytes().as_slice(), request.as_bytes(), &[0; 4]].concat();
            assert_eq!(owner_signature_json(&bytes)["error"]["code"], "badInput");
        }

        assert_eq!(owner_signature_json(b"not an input")["error"]["code"], "badInput");
    }
}
