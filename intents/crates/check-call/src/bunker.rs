//! The owner signs [`BunkerCall::text`]. A relayer sends its signature and compact invocation.
//! The registry renders the canonical text into the intent scratch account, and the bunker verifies
//! the signature over it before the vault acts.

mod cancel;
mod compact;
mod owner_key;
mod relayed;
mod scope;
mod settings;
mod signature_buffer;
mod signed_form;
pub use cancel::cancel_call;
pub use scope::{rent_exempt, scope_call, ScopeChange};
pub use sdp_intents_bunker_text::{
    bunker_account_len, ScopeEntry, ScopeMode, ScopeRule, StoredScope, WALLET_LOOKUP_DISCRIMINATOR, WALLET_LOOKUP_LEN,
};
pub use sdp_intents_bunker_text::{
    BunkerNonces, CancelScope, EpochNonce, Lane, LaneNonce, MessageAge, MessageWindow, RecentSlot, CLOCK_SKEW_SECONDS,
    LANES,
};
pub use settings::{settings_call, Settings};
pub use signed_form::{envelope_from_json, signed_form_json};
mod wallet;

pub use compact::{
    compact_invocation, compact_payload, execute_accounts, CompactPayload, SignatureSource, SignedArguments,
};
pub use owner_key::{owner_key_address, register_key_transaction, stored_public_key};
pub use relayed::{RelayedCall, RelayedOpen, RelayedPayment, RelayedSignature};
pub use sdp_intents_bunker_text::{stored_key_owner, OwnerKeyError, OwnerKeyHeaderV1, OwnerKeyLayout};
pub use signature_buffer::{
    buffered_transactions, close_signature_buffer, signature_buffer_address, signature_buffer_transaction,
    signature_placement, signed_transactions, write_signature_buffer, written_signature, SignaturePlacement,
    SignedTransactions,
};
pub use wallet::{
    bunker_owner, bunker_owner_kind, wallet_lookup_address, wallet_lookup_owner, wallet_maximum, wallet_registration,
    wallet_registration_transaction, WALLET_LOOKUP_SEED,
};

use sdp_intents_planner::{AccountMeta, Budget, Instruction, Plan, PlannedLabels, Transaction, REGISTRY_PROGRAM};

use crate::check_call::CheckCall;
pub use crate::check_call::NewSigner;
use crate::text;
pub use sdp_intents_bunker_text::offchain;
pub use sdp_intents_bunker_text::offchain::{EnvelopeError, SignedForm};
pub use sdp_intents_bunker_text::{bunker_message_suffix, BunkerRent, RelayFee, LONGEST_MAXIMUM_SECONDS};
pub use sdp_intents_owner_schemes::{
    Ed25519, MlDsa44, OwnerKind, OwnerScheme, OwnerSignature, OwnerSignatureBuf, StoredKeyScheme,
};
use sdp_intents_registry_client::{account_discriminator, borsh_bytes, instruction_discriminator, labels_address};
use sdp_intents_spec::{AccountRole, Address};

pub use sdp_intents_bunker_text::BUNKER_PROGRAM;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
/// The name of the bunker's account type, whose Anchor discriminator starts its data.
pub const BUNKER_ACCOUNT: &str = "BunkerV2";
/// `SysvarS1otHashes111111111111111111111111111`, which `open` reads to seed the bunker's epoch.
const SLOT_HASHES: Address = Address([
    6, 167, 213, 23, 25, 47, 10, 175, 198, 242, 101, 227, 251, 119, 204, 122, 218, 130, 197, 41, 208, 190, 59, 19, 110,
    45, 0, 85, 32, 0, 0, 0,
]);

/// The most that `open` adds to the vault's book: a new book of one kind and one entry.
pub const OPENED_BOOK_LEN: usize =
    sdp_intents_spec::labels::HEADER_LEN + sdp_intents_spec::labels::KIND_LEN + sdp_intents_spec::labels::ENTRY_LEN;

/// A bunker's account holds an 8-byte discriminator before `BunkerV2`.
const EPOCH_OFFSET: usize = 8 + sdp_intents_bunker_text::BUNKER_EPOCH_OFFSET;
const LANES_OFFSET: usize = 8 + sdp_intents_bunker_text::BUNKER_LANES_OFFSET;
/// Canonical rendering, signature verification, and CPI add to the measured top-level plan cost.
const EXECUTE_UNITS: u32 = 350_000;

/// The compute that the bunker spends to verify an owner of `kind`, beyond an Ed25519 owner's. One
/// ML-DSA-44 verification with the prepared key measured about 260,000.
pub(crate) const fn verify_units(kind: OwnerKind) -> u32 {
    match kind {
        OwnerKind::Ed25519 => 0,
        OwnerKind::MlDsa44 => 300_000,
    }
}
const HEAP_SIZE: u32 = 64 * 1024;

/// The bunker's account, which holds its owner and nonce, and its vault, which holds the funds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BunkerAddresses {
    pub bunker: Address,
    pub vault: Address,
}

pub fn addresses(owner: &Address) -> Result<BunkerAddresses, String> {
    let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);
    let find = |seed: &[u8]| {
        solana_address::Address::try_find_program_address(&[seed, &owner.0], &program)
            .map(|(address, _)| Address(address.to_bytes()))
            .ok_or_else(|| "the bunker has no program address".to_owned())
    };

    Ok(BunkerAddresses {
        bunker: find(sdp_intents_bunker_text::BUNKER_SEED)?,
        vault: find(sdp_intents_bunker_text::BUNKER_VAULT_SEED)?,
    })
}

/// The nonces that a bunker's account holds, or `None` when the bytes are not a bunker's.
pub fn nonces(account_data: &[u8]) -> Option<BunkerNonces> {
    if account_data.get(..8)? != account_discriminator(BUNKER_ACCOUNT) {
        return None;
    }

    let epoch = *account_data.get(EPOCH_OFFSET..)?.first_chunk::<32>()?;
    let (lanes, _) = account_data.get(LANES_OFFSET..)?.as_chunks::<32>();
    let lanes = <[[u8; 32]; LANES]>::try_from(lanes.get(..LANES)?).ok()?;

    Some(BunkerNonces { epoch, lanes })
}

/// The bunker's call for a plan: the text that the owner signs, and the instructions that run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunkerCall {
    pub text: String,
    /// The execute lacks the signature that [`signed_transaction`] appends.
    pub instructions: Vec<Instruction>,
    pub expires_at: u64,
    pub compute_unit_limit: u32,
    pub loaded_accounts_data_size_limit: u32,
    /// The keys that sign beside the fee payer. The caller generated each for this request.
    pub new_signers: Vec<NewSigner>,
}

/// The state of the owner's bunker that the call depends on.
pub struct BunkerState<'a> {
    pub owner: &'a Address,
    /// The kind that the bunker's account records (`bunker_owner_kind`).
    pub owner_kind: OwnerKind,
    /// The nonces, or `None` when the bunker has no account yet. A bunker opens in its own
    /// transaction, because its epoch takes the newest slot hash when it opens.
    pub nonces: Option<BunkerNonces>,
    /// The lane that the text names. The caller picks one that no other unsent text names.
    pub lane: Lane,
    /// The cluster that the bunker program names, such as `mainnet`.
    pub cluster: &'a str,
    /// The earliest start of the text. It starts later when the start would make the text outlive
    /// the wallet's maximum lifetime.
    pub issued_at: u64,
    pub maximum: MessageAge,
}

pub use sdp_intents_bunker_text::RelayTokenAccounts;

impl BunkerCall {
    pub fn from_plan(plan: &Plan, state: &BunkerState<'_>) -> Result<Self, String> {
        Self::from_plan_with_fee(plan, state, None, None)
    }

    /// A token fee needs existing token accounts. The vault pays the fee after the intent passes.
    pub fn from_plan_with_fee(
        plan: &Plan,
        state: &BunkerState<'_>,
        fee: Option<&RelayFee>,
        tokens: Option<&RelayTokenAccounts>,
    ) -> Result<Self, String> {
        let [intent] = plan.intents.as_slice() else { return Err("a bunker runs one intent".to_owned()) };
        let addresses = addresses(state.owner)?;
        refuse_foreign_book(intent.labels.as_ref(), &addresses.vault)?;
        let extra = intent
            .message_accounts
            .iter()
            .chain(&intent.input_accounts)
            .map(|address| address.0)
            .collect::<std::collections::BTreeSet<_>>();

        let extra = extra.into_iter().map(Address).collect::<Vec<_>>();
        let check = CheckCall::from_plan(plan, &extra, &addresses.vault)?;

        if check.accounts.get(1).is_some_and(|payer| payer.address == addresses.vault) {
            let options =
                sdp_intents_spec::Intent::parse(&intent.intent).and_then(|intent| intent.options()).map_err(text)?;

            if !options.assertions {
                return Err("bunker-funded rent requires onchain guarantees".to_owned());
            }
        }

        let rent = check.accounts.get(1).filter(|payer| payer.address == addresses.vault).map(|_| {
            sdp_intents_bunker_text::BunkerRent {
                max_lamports: check.rent_cap_lamports,
                vault: &addresses.vault,
                vault_label: intent.labels.as_ref().and_then(|labels| labels.owner_label.as_deref()),
            }
        });

        let issued_at = start_within(state.issued_at, check.expires_at, state.maximum);
        let window = MessageWindow::new(issued_at, check.expires_at, issued_at, state.maximum)
            .map_err(|_| "the message exceeds the wallet's maximum message lifetime")?;
        let nonce =
            state.nonces.ok_or("the bunker is not open: send its open transaction first")?.lane_nonce(state.lane);
        let suffix = sdp_intents_bunker_text::bunker_message_suffix(state.cluster, &nonce, window, rent.as_ref(), fee);

        let text = format!("{}{suffix}", intent.text);

        let expires_at = check.expires_at;
        let new_signers = check.new_signers.clone();
        let signed = SignedArgs { issued_at: window.issued_at(), nonce };
        let owner_key = owner_key_account(state.owner_kind, state.owner)?;
        let execute = execute_instruction(check, &addresses, owner_key, &signed, fee, tokens)?;
        let budget = plan.transaction.budget;

        Ok(Self {
            text,
            instructions: vec![execute],
            expires_at,
            compute_unit_limit: budget
                .compute_unit_limit
                .saturating_add(EXECUTE_UNITS)
                .saturating_add(verify_units(state.owner_kind)),
            loaded_accounts_data_size_limit: budget.loaded_accounts_data_size_limit.saturating_mul(2),
            new_signers,
        })
    }
}

/// The text that `owner` signs to open its bunker on `cluster`.
pub fn open_text(owner: &Address, cluster: &str) -> Result<String, String> {
    let addresses = addresses(owner)?;

    Ok(sdp_intents_bunker_text::bunker_open_text(cluster, &addresses.bunker, &addresses.vault))
}

/// The owner's signature of its open text ([`open_text`]), and the kind that verifies it. The bunker
/// has no state before `open`, so the open names the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedOpen<'a> {
    pub kind: OwnerKind,
    pub signature: TextSignature<'a>,
}

/// `open` also labels the vault `my vault` in the vault's own book, through the registry.
fn open_instruction(
    payer: &Address,
    owner: &Address,
    addresses: &BunkerAddresses,
    open: &SignedOpen<'_>,
) -> Result<Instruction, String> {
    let book = labels_address(&addresses.vault, "").map_err(text)?;

    Ok(Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(*payer, AccountRole::WritableSigner),
            meta(addresses.bunker, AccountRole::Writable),
            meta(SYSTEM_PROGRAM, AccountRole::Readonly),
            meta(SLOT_HASHES, AccountRole::Readonly),
            meta(addresses.vault, AccountRole::Readonly),
            meta(book, AccountRole::Writable),
            meta(REGISTRY_PROGRAM, AccountRole::Readonly),
            owner_key_account(open.kind, owner)?,
        ],
        data: [&instruction_discriminator("open")[..], &owner.0, &[open.kind.get()], &open.signature.tail()?].concat(),
    })
}

/// The text's start: `earliest`, or later when `earliest` would make it outlive `maximum`.
fn start_within(earliest: u64, expires_at: u64, maximum: MessageAge) -> u64 {
    earliest.max(expires_at.saturating_sub(u64::from(maximum.seconds())))
}

/// The arguments of `execute` that the text states, before the owner's signature.
struct SignedArgs {
    issued_at: u64,
    nonce: LaneNonce,
}

fn execute_instruction(
    check: CheckCall,
    addresses: &BunkerAddresses,
    owner_key: AccountMeta,
    signed: &SignedArgs,
    fee: Option<&RelayFee>,
    tokens: Option<&RelayTokenAccounts>,
) -> Result<Instruction, String> {
    let fixed = [
        meta(addresses.bunker, AccountRole::Writable),
        meta(addresses.vault, AccountRole::Writable),
        meta(REGISTRY_PROGRAM, AccountRole::Readonly),
        meta(wallet_lookup_address(&addresses.vault)?, AccountRole::Readonly),
        owner_key,
        signature_buffer::no_signature_buffer(),
    ];
    let payment = fee.map(|fee| payment_accounts(fee, &addresses.vault, tokens)).transpose()?.unwrap_or_default();
    let account_keys = check.accounts.iter().map(|account| account.address).collect::<Vec<_>>();
    let invocation = sdp_intents_bunker_wire::compact(&check.data, &account_keys).map_err(text)?;
    let relay_fee = match fee {
        None => vec![0],
        Some(fee) => [&[1][..], &fee.amount.get().to_le_bytes()].concat(),
    };

    Ok(Instruction {
        program: BUNKER_PROGRAM,
        accounts: fixed.into_iter().chain(payment).chain(check.accounts).collect(),
        data: [
            &instruction_discriminator("execute")[..],
            &relay_fee,
            &vec_bytes(&invocation)?,
            &signed.issued_at.to_le_bytes(),
            &[signed.nonce.lane.get()],
            &signed.nonce.value,
        ]
        .concat(),
    })
}

fn payment_accounts(
    fee: &RelayFee,
    vault: &Address,
    tokens: Option<&RelayTokenAccounts>,
) -> Result<Vec<AccountMeta>, String> {
    if fee.recipient == *vault {
        return Err("a relay fee pays another account".to_owned());
    }

    if fee.mint == SYSTEM_PROGRAM {
        return Ok(vec![meta(fee.recipient, AccountRole::Writable), meta(SYSTEM_PROGRAM, AccountRole::Readonly)]);
    }

    let tokens = tokens.ok_or("a token relay fee needs source and destination token accounts")?;

    Ok(vec![
        meta(fee.recipient, AccountRole::Writable),
        meta(fee.mint, AccountRole::Readonly),
        meta(tokens.source, AccountRole::Writable),
        meta(tokens.destination, AccountRole::Writable),
        meta(tokens.token_program, AccountRole::Readonly),
    ])
}

/// The owner's signature of a call's text, and the form in which the owner's wallet signed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSignature<'a> {
    pub signature: OwnerSignature<'a>,
    pub form: SignedForm<'a>,
}

/// The zero Ed25519 signature that stands in for the owner's signature before the owner signs.
const UNSIGNED_ED25519: [u8; Ed25519::SIGNATURE_LEN] = [0; Ed25519::SIGNATURE_LEN];

impl<'a> TextSignature<'a> {
    pub fn of_text(signature: OwnerSignature<'a>) -> Self {
        Self { signature, form: SignedForm::Text }
    }

    /// An Ed25519 owner's signature of the raw text.
    pub fn ed25519_text(signature: &'a [u8; Ed25519::SIGNATURE_LEN]) -> Self {
        Self::of_text(OwnerSignature::new(Ed25519::KIND, signature))
    }

    /// A zero Ed25519 signature of the raw text, in place of the owner's signature.
    pub fn unsigned() -> TextSignature<'static> {
        TextSignature::ed25519_text(&UNSIGNED_ED25519)
    }

    /// The bytes that `owner` signed for `text`, once the form is checked against the text.
    pub fn message(&self, owner: &Address, text: &str) -> Result<Vec<u8>, EnvelopeError> {
        let content = [text.as_bytes()];

        Ok(self.form.preamble(&owner.0, &content)?.message(&content))
    }

    /// The bytes that end an owner call's data: the envelope, the owner kind, then the signature,
    /// each slice after its `u32` length.
    pub fn tail(&self) -> Result<Vec<u8>, String> {
        Ok([vec_bytes(self.form.wire())?, vec![self.signature.kind()], vec_bytes(self.signature.bytes())?].concat())
    }

    /// The bytes that end an execute's data with the signature in its args: the envelope, the
    /// variant of the signature's source, the owner kind, then the signature.
    pub fn execute_tail(&self) -> Result<Vec<u8>, String> {
        let signature = [vec![self.signature.kind()], vec_bytes(self.signature.bytes())?].concat();

        Ok([vec_bytes(self.form.wire())?, vec![compact::SIGNATURE_IN_ARGS], signature].concat())
    }
}

/// The transaction carries the signature, its envelope, and the compact invocation.
/// Each key that signs is the fee payer or one of the call's new signers. It can exceed the size of
/// one transaction, and [`signed_transactions`] then puts the signature in a buffer.
pub fn signed_transaction(
    call: &BunkerCall,
    owner: &TextSignature<'_>,
    fee_payer: &Address,
) -> Result<Transaction, String> {
    let (execute, before) = call.instructions.split_last().ok_or("the bunker call contains no instruction")?;
    let signers =
        call.instructions.iter().flat_map(|instruction| &instruction.accounts).filter(|meta| meta.role.signer());
    let named_signer = |address: &Address| call.new_signers.iter().any(|new| new.address == *address);

    if signers.clone().any(|meta| meta.address != *fee_payer && !named_signer(&meta.address))
        || call.new_signers.iter().any(|new| !signers.clone().any(|meta| meta.address == new.address))
    {
        return Err("the call's signers are not the fee payer and its new signers".to_owned());
    }

    let tail = match is_execute(execute) {
        true => owner.execute_tail()?,
        false => owner.tail()?,
    };
    let data = [&execute.data[..], &tail].concat();
    let execute = Instruction { data, ..execute.clone() };

    Ok(Transaction {
        fee_payer: *fee_payer,
        instructions: before.iter().cloned().chain([execute]).collect(),
        budget: Budget {
            compute_unit_limit: call.compute_unit_limit,
            loaded_accounts_data_size_limit: call.loaded_accounts_data_size_limit,
            heap_size: HEAP_SIZE,
        },
        priority_fee_lamports: 0,
    })
}

/// Whether `instruction` is the bunker's `execute`, whose args name the source of the owner's
/// signature. The other owner calls carry the signature itself.
pub(crate) fn is_execute(instruction: &Instruction) -> bool {
    instruction.program == BUNKER_PROGRAM && instruction.data.starts_with(&instruction_discriminator("execute"))
}

/// The bunker prints labels only from the vault's own book (`SignedTextPolicy::PdaBook` of
/// `sdp-intents-inner-intent`), so a plan that names another book fails here, before the owner
/// signs.
fn refuse_foreign_book(labels: Option<&PlannedLabels>, vault: &Address) -> Result<(), String> {
    let own = labels_address(vault, "").map_err(|error| error.to_string())?;

    match labels {
        Some(labels) if labels.book != own => {
            Err("a bunker's text prints labels only from the vault's own book".to_owned())
        }
        _ => Ok(()),
    }
}

pub(crate) fn meta(address: Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address, role }
}

/// The account in the place of the owner's key account, for an Ed25519 owner, which stores no key.
pub(crate) fn no_owner_key() -> AccountMeta {
    meta(BUNKER_PROGRAM, AccountRole::Readonly)
}

/// The owner's key account that each owner call names: the key account of a kind that stores its
/// key, or the bunker program for an Ed25519 owner.
pub fn owner_key_account(kind: OwnerKind, owner: &Address) -> Result<AccountMeta, String> {
    match kind {
        OwnerKind::Ed25519 => Ok(no_owner_key()),
        OwnerKind::MlDsa44 => Ok(meta(owner_key_address::<MlDsa44>(owner)?, AccountRole::Readonly)),
    }
}

pub(crate) fn vec_bytes(bytes: &[u8]) -> Result<Vec<u8>, String> {
    borsh_bytes(bytes).ok_or_else(|| "a vector is longer than a borsh length holds".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slot_hashes_address_is_the_sysvar() {
        let sysvar = solana_address::Address::from_str_const("SysvarS1otHashes111111111111111111111111111");

        assert_eq!(SLOT_HASHES.0, sysvar.to_bytes());
    }

    #[test]
    fn a_text_starts_early_only_within_the_wallets_maximum() {
        let maximum = MessageAge::DEFAULT;

        assert_eq!(start_within(1_000, 1_250, maximum), 1_000);
        assert_eq!(start_within(1_000, 1_301, maximum), 1_001);
    }

    /// An owner call names the key account of an ML-DSA-44 owner, and the bunker program in its
    /// place for an Ed25519 owner.
    #[test]
    fn an_owner_call_names_the_key_account_of_its_kind() {
        let owner = Address([7; 32]);
        let key_account = owner_key_address::<MlDsa44>(&owner).unwrap();

        assert_eq!(owner_key_account(OwnerKind::Ed25519, &owner), Ok(meta(BUNKER_PROGRAM, AccountRole::Readonly)));
        assert_eq!(owner_key_account(OwnerKind::MlDsa44, &owner), Ok(meta(key_account, AccountRole::Readonly)));
    }

    #[test]
    fn a_plan_may_print_only_the_vaults_book() {
        let vault = Address([7; 32]);
        let labels = |book| PlannedLabels { book, hints: vec![0], owner_label: None };
        let own = labels_address(&vault, "").unwrap();
        let foreign = labels_address(&Address([8; 32]), "").unwrap();

        assert!(refuse_foreign_book(None, &vault).is_ok());
        assert!(refuse_foreign_book(Some(&labels(own)), &vault).is_ok());
        assert!(refuse_foreign_book(Some(&labels(foreign)), &vault).is_err());
    }
}
