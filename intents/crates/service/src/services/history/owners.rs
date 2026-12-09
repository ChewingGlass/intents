//! The owner that a bunker had when each of its texts ran. `open`, `migrate_bunker` and `set_owner`
//! list the bunker in the key account of the new owner, and their arguments name that owner and
//! its kind. A `set_owner` also names the key account of the owner before it. So history walks back
//! from the bunker's current owner: in the history of the owner's key account, the newest
//! transaction that listed the bunker made that owner the owner. The owners come only from these
//! transactions and the bunker's account, and never from a request.
//!
//! A bunker's history at a key account stops at a transaction that the RPC does not hold, at one
//! that removed the bunker where history expects the one that listed it, and at
//! [`MAX_OWNER_CALLS`]. A text before that point has no known owner, and history checks no
//! signature for it.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;

use serde_json::Value;
use solana_signature::Signature;

use sdp_intents_chain::{CachedRpc, Freshness, SignedEntry};
use sdp_intents_client::bunker::{bunker_owner, bunker_owner_kind, key_account_address, OwnerKind, BUNKER_PROGRAM};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use super::landed::{program_calls, ProgramCall};
use crate::ServiceError;

/// The most `getSignaturesForAddress` and `getTransaction` calls that one page spends on the owners
/// of all its bunkers.
pub const MAX_OWNER_CALLS: usize = 16;
const KEY_HISTORY_PAGE: usize = 1000;

/// `open` and `migrate_bunker` name the bunker after the payer and the create key.
const OPENED_BUNKER: usize = 2;
const SET_OWNER_BUNKER: usize = 0;
const SET_OWNER_PREVIOUS_KEY: usize = 2;
const SET_OWNER_KEY: usize = 3;

/// A bunker's owner, and the kind whose scheme verifies its signatures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BunkerOwner {
    pub owner: Address,
    pub kind: OwnerKind,
}

impl BunkerOwner {
    /// The account that holds the key of an owner whose kind stores its key. An Ed25519 owner is
    /// its own key.
    pub fn key_account(&self) -> Option<Address> {
        match self.kind {
            OwnerKind::Ed25519 => None,
            OwnerKind::MlDsa44 => key_account_address(self.kind, &self.owner).ok(),
        }
    }

    fn of_bunker(data: &[u8]) -> Option<Self> {
        Some(Self { owner: bunker_owner(data)?, kind: bunker_owner_kind(data)? })
    }

    /// The owner and the kind at the start of an instruction's arguments.
    fn named(args: &[u8]) -> Option<Self> {
        let (owner, rest) = args.split_first_chunk::<32>()?;
        let kind = OwnerKind::try_from(*rest.first()?).ok()?;

        Some(Self { owner: Address(*owner), kind })
    }
}

/// Where a landed transaction is: its slot, and its position on the page when the page holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandedAt {
    pub signature: Signature,
    pub slot: u64,
    page_position: Option<usize>,
}

/// Where a change is against a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Before,
    After,
    /// The two landed in one slot, and the page does not hold both.
    Unknown,
}

impl LandedAt {
    /// `page` is newest first, as `getSignaturesForAddress` returns it.
    pub fn of(entry: &SignedEntry, page: &[SignedEntry]) -> Self {
        let page_position = page.iter().position(|listed| listed.signature == entry.signature);

        Self { signature: entry.signature, slot: entry.slot, page_position }
    }

    fn place(&self, text: &Self) -> Place {
        match (self.slot.cmp(&text.slot), self.page_position.zip(text.page_position)) {
            (Ordering::Less, _) => Place::Before,
            (Ordering::Greater, _) => Place::After,
            (Ordering::Equal, Some((change, text))) if change > text => Place::Before,
            (Ordering::Equal, Some(_)) => Place::After,
            (Ordering::Equal, None) => Place::Unknown,
        }
    }
}

/// A transaction that made `owner` the bunker's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OwnerChange {
    at: LandedAt,
    owner: BunkerOwner,
}

/// The owner changes of one bunker, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnerHistory {
    changes: Vec<OwnerChange>,
}

impl OwnerHistory {
    /// The owner when the transaction at `text` ran. A text runs before a change in its own
    /// transaction, so the change does not apply to it.
    pub fn owner_at(&self, text: &LandedAt) -> Option<BunkerOwner> {
        let (place, change) = self
            .changes
            .iter()
            .filter(|change| change.at.signature != text.signature)
            .map(|change| (change.at.place(text), change))
            .find(|(place, _)| *place != Place::After)?;

        (place == Place::Before).then_some(change.owner)
    }
}

/// What one transaction did to a bunker's entry in a key account's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listing {
    /// `previous_key` is the key account of the owner before, or `None` when the bunker opened.
    Listed {
        owner: BunkerOwner,
        previous_key: Option<Address>,
    },
    Unlisted,
}

/// The listing of `bunker` in `key` that a bunker program call made, if any.
fn listing(call: &ProgramCall, bunker: &Address, key: &Address) -> Option<Listing> {
    let (discriminator, args) = call.data.split_first_chunk::<8>()?;
    let account = |at: usize| call.accounts.get(at);

    if *discriminator == instruction_discriminator("set_owner") {
        if account(SET_OWNER_BUNKER) != Some(bunker) {
            return None;
        }

        let previous_key = *account(SET_OWNER_PREVIOUS_KEY)?;
        let owner = BunkerOwner::named(args.get(1..)?)?;

        return match (account(SET_OWNER_KEY) == Some(key), previous_key == *key) {
            (true, _) => Some(Listing::Listed { owner, previous_key: Some(previous_key) }),
            (false, true) => Some(Listing::Unlisted),
            (false, false) => None,
        };
    }

    let opens = [instruction_discriminator("open"), instruction_discriminator("migrate_bunker")];
    if !opens.contains(discriminator) || account(OPENED_BUNKER) != Some(bunker) {
        return None;
    }

    let owner = BunkerOwner::named(args)?;
    (key_account_address(owner.kind, &owner.owner).ok()? == *key)
        .then_some(Listing::Listed { owner, previous_key: None })
}

/// The owner histories of a page's bunkers.
#[derive(Debug, Default)]
pub struct OwnerHistories {
    by_bunker: HashMap<Address, OwnerHistory>,
}

/// A bunker text on a page: the bunker that ran it, and the slot that it landed in.
pub struct BunkerTextAt {
    pub bunker: Address,
    pub slot: u64,
}

impl OwnerHistories {
    /// The histories of the bunkers of `texts`, each back to its oldest text. One uncached read of
    /// the bunkers' accounts, as a landed text can change the owner at any time, then at most
    /// [`MAX_OWNER_CALLS`] calls. `known` holds the answers that the page already read.
    pub async fn read(
        chain: &CachedRpc,
        page: &[SignedEntry],
        known: &HashMap<Signature, &Value>,
        texts: &[BunkerTextAt],
    ) -> Result<Self, ServiceError> {
        let oldest = texts.iter().fold(HashMap::<Address, u64>::new(), |mut oldest, text| {
            let slot = oldest.entry(text.bunker).or_insert(text.slot);
            *slot = (*slot).min(text.slot);

            oldest
        });

        if oldest.is_empty() {
            return Ok(Self::default());
        }

        let bunkers: Vec<Address> = oldest.keys().copied().collect();
        let accounts = chain.accounts(&bunkers, Freshness::Uncached).await?;
        let mut walk = OwnerWalk { chain, page, known, calls_left: MAX_OWNER_CALLS };
        let mut by_bunker = HashMap::new();

        for (bunker, account) in bunkers.iter().zip(accounts) {
            let current = account
                .filter(|account| account.owner == BUNKER_PROGRAM)
                .and_then(|account| BunkerOwner::of_bunker(&account.data));
            let Some(current) = current else { continue };

            let oldest_slot = oldest.get(bunker).copied().unwrap_or_default();
            by_bunker.insert(*bunker, walk.history(bunker, current, oldest_slot).await?);
        }

        Ok(Self { by_bunker })
    }

    pub fn owner_at(&self, bunker: &Address, text: &LandedAt) -> Option<BunkerOwner> {
        self.by_bunker.get(bunker)?.owner_at(text)
    }
}

/// The newest transaction in a key account's history that listed the bunker.
struct Found {
    change: OwnerChange,
    previous_key: Option<Address>,
}

/// The reads of one page's owner histories, within one budget of calls.
struct OwnerWalk<'a> {
    chain: &'a CachedRpc,
    page: &'a [SignedEntry],
    known: &'a HashMap<Signature, &'a Value>,
    calls_left: usize,
}

impl OwnerWalk<'_> {
    /// The owner changes of `bunker`, whose owner is `current`, back to the first change before
    /// `oldest_slot` or to the open.
    async fn history(
        &mut self,
        bunker: &Address,
        current: BunkerOwner,
        oldest_slot: u64,
    ) -> Result<OwnerHistory, ServiceError> {
        let Ok(mut key) = key_account_address(current.kind, &current.owner) else { return Ok(OwnerHistory::default()) };
        let mut changes = Vec::new();
        let mut before = None;

        while let Some(found) = self.newest_listing(bunker, &key, before).await? {
            changes.push(found.change);

            match found.previous_key {
                Some(previous_key) if found.change.at.slot >= oldest_slot => {
                    key = previous_key;
                    before = Some(found.change.at.signature);
                }
                Some(_) | None => break,
            }
        }

        Ok(OwnerHistory { changes })
    }

    /// The newest transaction before `before` in the history of `key` that listed `bunker` there.
    /// `None` when the history or the budget ends first, or when the bunker left the list later
    /// than the RPC's history of `key` shows it listed.
    async fn newest_listing(
        &mut self,
        bunker: &Address,
        key: &Address,
        mut before: Option<Signature>,
    ) -> Result<Option<Found>, ServiceError> {
        loop {
            if !self.spend() {
                return Ok(None);
            }

            let entries = self.chain.recent_signatures(key, before.as_ref(), KEY_HISTORY_PAGE).await?;

            for entry in entries.iter().filter(|entry| entry.error.is_none()) {
                let Some(answer) = self.answer(&entry.signature).await? else { return Ok(None) };
                let Ok(calls) = program_calls(&answer, &BUNKER_PROGRAM) else { return Ok(None) };

                match calls.iter().rev().find_map(|call| listing(call, bunker, key)) {
                    Some(Listing::Listed { owner, previous_key }) => {
                        let change = OwnerChange { at: LandedAt::of(entry, self.page), owner };

                        return Ok(Some(Found { change, previous_key }));
                    }
                    Some(Listing::Unlisted) => return Ok(None),
                    None => {}
                }
            }

            if entries.len() < KEY_HISTORY_PAGE {
                return Ok(None);
            }

            before = entries.last().map(|entry| entry.signature);
        }
    }

    /// The transaction with its meta, from the page or from one `getTransaction`. `None` when the
    /// budget is spent or the RPC does not hold it.
    async fn answer(&mut self, signature: &Signature) -> Result<Option<Cow<'_, Value>>, ServiceError> {
        if let Some(known) = self.known.get(signature) {
            return Ok(Some(Cow::Borrowed(*known)));
        }

        if !self.spend() {
            return Ok(None);
        }

        Ok(self.chain.landed_with_meta(&signature.to_string()).await?.map(Cow::Owned))
    }

    fn spend(&mut self) -> bool {
        let Some(left) = self.calls_left.checked_sub(1) else { return false };
        self.calls_left = left;

        true
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use solana_keypair::Keypair;
    use solana_rpc_client_api::request::RpcRequest;
    use solana_signer::Signer as _;

    use sdp_intents_client::bunker::{BunkerHeaderV1, MlDsa44, OwnerScheme as _};
    use sdp_intents_client::json::{base58, base64};
    use sdp_intents_client::{Blockhash, MessageVersion, WireMessage};
    use sdp_intents_planner::{AccountMeta, Budget, Instruction, LandedCall, Transaction};
    use sdp_intents_spec::AccountRole;

    use super::*;
    use crate::services::history::bunker::tests::{
        check, ed25519, ed25519_execute, execute, ml_dsa_44_owner, suffix, verified, BUNKER, PART,
    };

    const FEE: u64 = 5_000;
    const VAULT: Address = Address([2; 32]);

    fn key_of(owner: &BunkerOwner) -> Address {
        key_account_address(owner.kind, &owner.owner).unwrap()
    }

    fn signature(byte: u8) -> Signature {
        Signature::from([byte; 64])
    }

    fn entry(byte: u8, slot: u64) -> SignedEntry {
        SignedEntry { signature: signature(byte), slot, block_time: None, error: None }
    }

    fn meta(address: Address) -> AccountMeta {
        AccountMeta { address, role: AccountRole::Writable }
    }

    /// A `getTransaction` answer of a transaction with `instructions`, at the top level.
    fn answer(instructions: Vec<Instruction>) -> Value {
        let transaction = Transaction {
            fee_payer: Address([9; 32]),
            instructions,
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };
        let message = WireMessage::compile(&transaction, Blockhash::default(), MessageVersion::V1, &[]).unwrap();

        json!({ "slot": 1, "meta": { "err": null }, "transaction": [base64(&message.signed(&[[7; 64]]).unwrap()), "base64"] })
    }

    fn opened_by(owner: &BunkerOwner) -> Instruction {
        let accounts = [Address([5; 32]), Address([6; 32]), BUNKER, Address([0; 32]), key_of(owner)].map(meta);
        let data = [&instruction_discriminator("open")[..], &owner.owner.0, &[owner.kind.get()], &[0; 8]].concat();

        Instruction { program: BUNKER_PROGRAM, accounts: accounts.to_vec(), data }
    }

    fn set_owner(previous: &BunkerOwner, owner: &BunkerOwner) -> Instruction {
        let accounts = [BUNKER, VAULT, key_of(previous), key_of(owner), Address([0; 32])].map(meta);
        let data = [&instruction_discriminator("set_owner")[..], &[0], &owner.owner.0, &[owner.kind.get()]].concat();

        Instruction { program: BUNKER_PROGRAM, accounts: accounts.to_vec(), data }
    }

    /// A text that only names the bunker, which lists nothing.
    fn text() -> Instruction {
        Instruction {
            program: BUNKER_PROGRAM,
            accounts: vec![meta(BUNKER)],
            data: instruction_discriminator("execute").to_vec(),
        }
    }

    fn signatures(entries: &[&SignedEntry]) -> Value {
        let listed = entries.iter().map(|entry| json!({ "signature": entry.signature.to_string(), "slot": entry.slot, "blockTime": null, "err": null }));

        Value::from(listed.collect::<Vec<_>>())
    }

    fn bunker_account(owner: &BunkerOwner) -> Value {
        let data = BunkerHeaderV1::new(&owner.owner, owner.kind, &Address([4; 32])).account_data(&[]).unwrap();
        let account = json!({ "lamports": 1, "data": [base64(&data), "base64"], "owner": base58(&BUNKER_PROGRAM), "executable": false, "rentEpoch": 0 });

        json!({ "context": { "slot": 100 }, "value": [account] })
    }

    /// `bunker/owner.set` runs the instruction that the definition names.
    #[test]
    fn set_owner_has_the_discriminator_of_the_definition() {
        let definition: Value = serde_json::from_str(include_str!(
            "../../../../../definitions/bunker/implementations/bunker/owner/set/ed25519.json"
        ))
        .unwrap();

        assert_eq!(
            definition.pointer("/recipe/instructions/0/data/0/value"),
            Some(&json!(instruction_discriminator("set_owner")
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()))
        );
    }

    /// A opens the bunker and signs texts, rotates it to B, and B rotates it to the ML-DSA-44
    /// owner C. Each text verifies with the key of the owner when it ran, and a text that A signed
    /// after the rotation does not. The page reads only the open, which it does not hold.
    #[tokio::test]
    async fn each_text_verifies_with_the_owner_of_its_time() {
        let (a, b) = (Keypair::new(), Keypair::new());
        let (owner_a, owner_b) = (ed25519(&a), ed25519(&b));
        let c = ml_dsa_44_owner();
        let [opened, by_a, to_b, by_b, late_a, to_c, by_c] =
            [(1, 10), (2, 20), (3, 30), (4, 40), (5, 50), (6, 60), (7, 70)].map(|(byte, slot)| entry(byte, slot));
        let page = [&by_c, &to_c, &late_a, &by_b, &to_b, &by_a].map(Clone::clone);
        let held = [
            (by_c.signature, answer(vec![text()])),
            (to_c.signature, answer(vec![text(), set_owner(&owner_b, &c.owner)])),
            (late_a.signature, answer(vec![text()])),
            (by_b.signature, answer(vec![text()])),
            (to_b.signature, answer(vec![text(), set_owner(&owner_a, &owner_b)])),
            (by_a.signature, answer(vec![text()])),
        ];
        let known: HashMap<Signature, &Value> = held.iter().map(|(signature, answer)| (*signature, answer)).collect();
        let mocks = [
            (RpcRequest::GetMultipleAccounts, bunker_account(&c.owner)),
            (RpcRequest::GetSignaturesForAddress, signatures(&[&by_c, &to_c])),
            (RpcRequest::GetSignaturesForAddress, signatures(&[&to_b])),
            (RpcRequest::GetSignaturesForAddress, signatures(&[&opened])),
            (RpcRequest::GetTransaction, answer(vec![opened_by(&owner_a)])),
        ];
        let service = crate::tests::service_with(mocks.into_iter().collect());

        let texts = [BunkerTextAt { bunker: BUNKER, slot: by_a.slot }];
        let owners = OwnerHistories::read(&service.chain, &page, &known, &texts).await.unwrap();
        let owner_at = |entry: &SignedEntry| owners.owner_at(&BUNKER, &LandedAt::of(entry, &page));

        let calls = service.chain.calls();
        assert_eq!([calls.get_signatures_for_address, calls.get_transaction], [3, 1]);
        assert_eq!(
            [&by_a, &to_b, &by_b, &late_a, &to_c, &by_c].map(owner_at),
            [owner_a, owner_a, owner_b, owner_b, owner_b, c.owner].map(Some)
        );

        let check = check();
        let call = LandedCall::from_check(&check, &[Address([9; 32]); 8]).unwrap();
        let accounts = c.accounts(BUNKER_PROGRAM);
        let ed25519_text = |signer: &Keypair| {
            let suffix = suffix(&ed25519_execute(FEE, &[0; 64]), &owner_a, &accounts);

            ed25519_execute(FEE, signer.sign_message(format!("{PART}{suffix}").as_bytes()).as_ref())
        };
        let ml_dsa_44_text = {
            let unsigned = execute(FEE, c.key_account, MlDsa44::KIND, &[0; 2_420]);
            let suffix = suffix(&unsigned, &c.owner, &accounts);

            execute(FEE, c.key_account, MlDsa44::KIND, &c.sign(&format!("{PART}{suffix}")))
        };
        let landed = [
            (&by_a, ed25519_text(&a)),
            (&by_b, ed25519_text(&b)),
            (&late_a, ed25519_text(&a)),
            (&by_c, ml_dsa_44_text),
        ];
        let verdicts = landed.map(|(entry, text)| verified(&text, &owner_at(entry).unwrap(), &call, &accounts));

        assert_eq!(verdicts, [Some(true), Some(true), Some(false), Some(true)]);
    }

    /// The bunker names B, but the history of B's key account still ends with the rotation that
    /// moved the bunker away from B. History then knows no owner.
    #[tokio::test]
    async fn a_key_history_that_lags_the_bunker_names_no_owner() {
        let (owner_a, owner_b) = (ed25519(&Keypair::new()), ed25519(&Keypair::new()));
        let [to_b, to_a, text] = [(1, 10), (2, 20), (3, 30)].map(|(byte, slot)| entry(byte, slot));
        let mocks = [
            (RpcRequest::GetMultipleAccounts, bunker_account(&owner_b)),
            (RpcRequest::GetSignaturesForAddress, signatures(&[&to_a, &to_b])),
            (RpcRequest::GetTransaction, answer(vec![set_owner(&owner_b, &owner_a)])),
        ];
        let service = crate::tests::service_with(mocks.into_iter().collect());

        let texts = [BunkerTextAt { bunker: BUNKER, slot: text.slot }];
        let owners = OwnerHistories::read(&service.chain, &[], &HashMap::new(), &texts).await.unwrap();

        assert_eq!(owners.owner_at(&BUNKER, &LandedAt::of(&text, &[])), None);
    }

    /// A text in the slot of a change has a known owner only when the page orders the two.
    #[test]
    fn a_change_in_the_slot_of_a_text_needs_the_page_order() {
        let (owner_a, owner_b) = (ed25519(&Keypair::new()), ed25519(&Keypair::new()));
        let [opened, change, text] = [(1, 10), (2, 20), (3, 20)].map(|(byte, slot)| entry(byte, slot));
        let history = |page: &[SignedEntry]| OwnerHistory {
            changes: vec![
                OwnerChange { at: LandedAt::of(&change, page), owner: owner_b },
                OwnerChange { at: LandedAt::of(&opened, page), owner: owner_a },
            ],
        };
        let after = [text.clone(), change.clone()];
        let before = [change.clone(), text.clone()];

        assert_eq!(history(&[]).owner_at(&LandedAt::of(&text, &[])), None);
        assert_eq!(history(&after).owner_at(&LandedAt::of(&text, &after)), Some(owner_b));
        assert_eq!(history(&before).owner_at(&LandedAt::of(&text, &before)), Some(owner_a));
    }
}
