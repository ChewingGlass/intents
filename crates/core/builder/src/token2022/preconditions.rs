//! The checks that run before the builder adds an instruction. Each one refuses a transfer that
//! Token-2022 would fail, so a caller gets a code instead of a failed simulation.
//!
//! The mint check refuses an extension type that it does not know. A new mint extension can change
//! what the recipient receives without a failure, and the final simulation does not see that. A new
//! account extension can only stop a transfer, and the final simulation fails then, so the account
//! checks read only the extensions that they need.

use intents_spec::chain::token::{
    extension as kind, Extension, InvalidTokenData, Mint, TokenAccount, TokenAccountState, TOKEN_2022_PROGRAM,
};

use super::hook::UncheckedDataAccount;
use super::refusal::{Refusal, Stop};
use crate::account::{Loaded, ProgramAccount};
use crate::address::to_spec;
use crate::programs::TOKEN_2022;
use pinocchio::account::AccountView;
use pinocchio::address::Address;

const TRANSFER_HOOK_PROGRAM_OFFSET: usize = 32;
const PAUSABLE_PAUSED_OFFSET: usize = 32;
const DEFAULT_STATE_FROZEN: u8 = 2;
/// The offset of `allow_non_confidential_credits` in `ConfidentialTransferAccount`.
const NON_CONFIDENTIAL_CREDITS_OFFSET: usize = 262;

/// A mint or a token account. The base of neither holds a type tag.
pub struct Token2022State;

impl ProgramAccount for Token2022State {
    const OWNER: Address = TOKEN_2022;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// The accounts of the implementation. The source and the destination are the owners' ATAs.
pub struct TransferAccounts<'v> {
    pub mint: &'v Loaded<Token2022State>,
    pub from: &'v UncheckedDataAccount,
    pub to: &'v Address,
    pub source: &'v Loaded<Option<Token2022State>>,
    pub destination: &'v Loaded<Option<Token2022State>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// The destination does not exist yet, so the transfer creates it first.
    Create,
    Exists,
}

/// The first bytes of the destination that the transfer creates: the mint and the owner, as the ATA
/// program writes them. They never change for the account's life, so a hook reads the same bytes
/// when the transfer runs. A hook that reads any later byte of a new destination is unresolvable.
pub struct CreatedDestination([u8; 64]);

impl CreatedDestination {
    pub fn new(mint: &Address, owner: &Address) -> Self {
        let mut bytes = [0; 64];
        let (mint_bytes, owner_bytes) = bytes.split_at_mut(32);
        mint_bytes.copy_from_slice(mint.as_ref());
        owner_bytes.copy_from_slice(owner.as_ref());

        Self(bytes)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preconditions {
    pub decimals: u8,
    pub hook_program: Option<Address>,
    pub destination: Destination,
}

/// What the mint's extensions require of the transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MintRules {
    pub hook_program: Option<Address>,
    pub freezes_new_accounts: bool,
}

pub fn check(accounts: &TransferAccounts<'_>, amount: u64, has_memo: bool) -> Result<Preconditions, Stop> {
    let mint_data = accounts.mint.data()?;
    let mint = initialized_mint(&mint_data)?;
    let rules = MintRules::of(&mint)?;

    check_source(accounts.source, accounts.mint.address(), amount)?;

    Ok(Preconditions {
        decimals: mint.decimals().ok_or(InvalidTokenData)?,
        hook_program: rules.hook_program,
        destination: check_destination(accounts.destination, &rules, has_memo)?,
    })
}

impl MintRules {
    /// What the extensions of `mint` require of a transfer, or the refusal of a mint that the
    /// builder does not transfer.
    pub fn of(mint: &Mint<'_>) -> Result<Self, Refusal> {
        mint.extensions().try_fold(Self::default(), |rules, extension| rules.with(extension?))
    }

    /// No transfer hook, and new accounts are not frozen.
    pub fn is_plain(&self) -> bool {
        self.hook_program.is_none() && !self.freezes_new_accounts
    }

    pub fn with(self, extension: Extension<'_>) -> Result<Self, Refusal> {
        match extension.kind {
            kind::NON_TRANSFERABLE => Err(Refusal::NonTransferable),
            kind::INTEREST_BEARING_CONFIG => Err(Refusal::InterestBearing),
            kind::SCALED_UI_AMOUNT => Err(Refusal::ScaledUiAmount),
            kind::PAUSABLE if flag(extension.value, PAUSABLE_PAUSED_OFFSET)? => Err(Refusal::MintPaused),
            kind::TRANSFER_HOOK => Ok(Self { hook_program: hook_program(extension.value)?, ..self }),
            kind::DEFAULT_ACCOUNT_STATE => {
                let state = extension.value.first().ok_or(Refusal::InvalidTokenData)?;

                Ok(Self { freezes_new_accounts: *state == DEFAULT_STATE_FROZEN, ..self })
            }
            kind::PAUSABLE
            | kind::TRANSFER_FEE_CONFIG
            | kind::MINT_CLOSE_AUTHORITY
            | kind::CONFIDENTIAL_TRANSFER_MINT
            | kind::PERMANENT_DELEGATE
            | kind::CONFIDENTIAL_TRANSFER_FEE_CONFIG
            | kind::METADATA_POINTER
            | kind::TOKEN_METADATA
            | kind::GROUP_POINTER
            | kind::TOKEN_GROUP
            | kind::GROUP_MEMBER_POINTER
            | kind::TOKEN_GROUP_MEMBER
            | kind::CONFIDENTIAL_MINT_BURN
            | kind::PERMISSIONED_BURN => Ok(self),
            _ => Err(Refusal::UnsupportedExtension),
        }
    }
}

/// Whether a program other than Token-2022 can move `account`'s tokens with no extra accounts, such
/// as a swap into a pool's vault. A Token-2022 mint with a transfer hook, a frozen default state, or
/// an extension that [`MintRules`] refuses cannot. A mint of SPL Token can.
pub fn moves_plainly(account: &AccountView) -> bool {
    let Some(data) = crate::account::data::<Token2022State>(account) else {
        return true;
    };
    let rules = initialized_mint(&data).ok().and_then(|mint| MintRules::of(&mint).ok());

    rules.is_some_and(|rules| rules.is_plain())
}

/// A Token-2022 mint that its program initialized.
fn initialized_mint(data: &[u8]) -> Result<Mint<'_>, InvalidTokenData> {
    Mint::parse(&TOKEN_2022_PROGRAM, data).filter(|mint| mint.is_initialized()).ok_or(InvalidTokenData)
}

fn token_account(data: &[u8]) -> Result<TokenAccount<'_>, InvalidTokenData> {
    TokenAccount::parse(&TOKEN_2022_PROGRAM, data).ok_or(InvalidTokenData)
}

/// The program of a `TransferHook` extension. An all-zero program means no hook.
fn hook_program(value: &[u8]) -> Result<Option<Address>, Refusal> {
    let program = value.get(TRANSFER_HOOK_PROGRAM_OFFSET..).and_then(|rest| rest.first_chunk::<32>());
    let program = program.ok_or(Refusal::InvalidTokenData)?;

    Ok((*program != [0; 32]).then(|| Address::new_from_array(*program)))
}

fn flag(value: &[u8], offset: usize) -> Result<bool, Refusal> {
    value.get(offset).map(|byte| *byte != 0).ok_or(Refusal::InvalidTokenData)
}

fn check_source(source: &Loaded<Option<Token2022State>>, mint: &Address, amount: u64) -> Result<(), Stop> {
    let data = source.data_created().ok_or(Refusal::NoSourceAccount)?;
    let account = token_account(&data)?;

    if account.identity().ok_or(InvalidTokenData)?.mint != to_spec(mint) {
        return Err(Refusal::InvalidTokenData.into());
    }

    match account.state().ok_or(InvalidTokenData)? {
        TokenAccountState::Uninitialized => return Err(Refusal::NoSourceAccount.into()),
        TokenAccountState::Frozen => return Err(Refusal::SourceFrozen.into()),
        TokenAccountState::Initialized => {}
    }

    if account.balance().ok_or(InvalidTokenData)? < amount {
        return Err(Refusal::InsufficientFunds.into());
    }

    Ok(())
}

/// A destination that no program created yet can hold lamports. The ATA program still creates the
/// token account there.
fn check_destination(
    destination: &Loaded<Option<Token2022State>>,
    rules: &MintRules,
    has_memo: bool,
) -> Result<Destination, Stop> {
    let Some(data) = destination.data_created() else {
        if rules.freezes_new_accounts {
            return Err(Refusal::DestinationFrozen.into());
        }

        return Ok(Destination::Create);
    };

    let account = token_account(&data)?;

    match account.state().ok_or(InvalidTokenData)? {
        TokenAccountState::Uninitialized => return Err(Refusal::InvalidTokenData.into()),
        TokenAccountState::Frozen => return Err(Refusal::DestinationFrozen.into()),
        TokenAccountState::Initialized => {}
    }

    if !has_memo && requires_memo(&account)? {
        return Err(Refusal::MemoRequired.into());
    }

    if !accepts_non_confidential_credits(&account)? {
        return Err(Refusal::ConfidentialOnly.into());
    }

    Ok(Destination::Exists)
}

fn requires_memo(account: &TokenAccount<'_>) -> Result<bool, Stop> {
    match account.extensions().find(kind::MEMO_TRANSFER)? {
        Some(value) => Ok(flag(value, 0)?),
        None => Ok(false),
    }
}

fn accepts_non_confidential_credits(account: &TokenAccount<'_>) -> Result<bool, Stop> {
    match account.extensions().find(kind::CONFIDENTIAL_TRANSFER_ACCOUNT)? {
        Some(value) => Ok(flag(value, NON_CONFIDENTIAL_CREDITS_OFFSET)?),
        None => Ok(true),
    }
}

#[cfg(test)]
mod tests {
    use core::mem::offset_of;

    use spl_token_2022_interface::extension::confidential_transfer::ConfidentialTransferAccount;
    use spl_token_2022_interface::extension::pausable::PausableConfig;
    use spl_token_2022_interface::extension::transfer_hook::TransferHook;

    use super::*;

    fn extension(kind: u16, value: &[u8]) -> Extension<'_> {
        Extension { kind, value, offset: 0 }
    }

    #[test]
    fn the_extension_kinds_are_the_token_2022_numbers() {
        use spl_token_2022_interface::extension::ExtensionType;

        let kinds = [
            (kind::TRANSFER_FEE_CONFIG, ExtensionType::TransferFeeConfig),
            (kind::TRANSFER_FEE_AMOUNT, ExtensionType::TransferFeeAmount),
            (kind::MINT_CLOSE_AUTHORITY, ExtensionType::MintCloseAuthority),
            (kind::CONFIDENTIAL_TRANSFER_MINT, ExtensionType::ConfidentialTransferMint),
            (kind::CONFIDENTIAL_TRANSFER_ACCOUNT, ExtensionType::ConfidentialTransferAccount),
            (kind::DEFAULT_ACCOUNT_STATE, ExtensionType::DefaultAccountState),
            (kind::IMMUTABLE_OWNER, ExtensionType::ImmutableOwner),
            (kind::MEMO_TRANSFER, ExtensionType::MemoTransfer),
            (kind::NON_TRANSFERABLE, ExtensionType::NonTransferable),
            (kind::INTEREST_BEARING_CONFIG, ExtensionType::InterestBearingConfig),
            (kind::CPI_GUARD, ExtensionType::CpiGuard),
            (kind::PERMANENT_DELEGATE, ExtensionType::PermanentDelegate),
            (kind::NON_TRANSFERABLE_ACCOUNT, ExtensionType::NonTransferableAccount),
            (kind::TRANSFER_HOOK, ExtensionType::TransferHook),
            (kind::TRANSFER_HOOK_ACCOUNT, ExtensionType::TransferHookAccount),
            (kind::CONFIDENTIAL_TRANSFER_FEE_CONFIG, ExtensionType::ConfidentialTransferFeeConfig),
            (kind::CONFIDENTIAL_TRANSFER_FEE_AMOUNT, ExtensionType::ConfidentialTransferFeeAmount),
            (kind::METADATA_POINTER, ExtensionType::MetadataPointer),
            (kind::TOKEN_METADATA, ExtensionType::TokenMetadata),
            (kind::GROUP_POINTER, ExtensionType::GroupPointer),
            (kind::TOKEN_GROUP, ExtensionType::TokenGroup),
            (kind::GROUP_MEMBER_POINTER, ExtensionType::GroupMemberPointer),
            (kind::TOKEN_GROUP_MEMBER, ExtensionType::TokenGroupMember),
            (kind::CONFIDENTIAL_MINT_BURN, ExtensionType::ConfidentialMintBurn),
            (kind::SCALED_UI_AMOUNT, ExtensionType::ScaledUiAmount),
            (kind::PAUSABLE, ExtensionType::Pausable),
            (kind::PAUSABLE_ACCOUNT, ExtensionType::PausableAccount),
            (kind::PERMISSIONED_BURN, ExtensionType::PermissionedBurn),
        ];

        assert!(kinds.iter().all(|(number, extension)| *number == u16::from(*extension)));
        assert!(ExtensionType::try_from(&(kind::PERMISSIONED_BURN + 1).to_le_bytes()[..]).is_err());
    }

    #[test]
    fn the_base_offsets_are_those_of_the_interface() {
        use intents_spec::chain::token::{AMOUNT, DECIMALS_OFFSET, MINT_INITIALIZED, MINT_LEN, STATE, SUPPLY};
        use intents_spec::chain::token::{IS_NATIVE_TAG, TOKEN_ACCOUNT_LEN};
        use spl_token_2022_interface::pod::{PodAccount, PodMint};

        assert_eq!(size_of::<PodMint>(), MINT_LEN);
        assert_eq!(size_of::<PodAccount>(), TOKEN_ACCOUNT_LEN);
        assert_eq!(offset_of!(PodMint, supply), SUPPLY.start);
        assert_eq!(offset_of!(PodMint, decimals), DECIMALS_OFFSET);
        assert_eq!(offset_of!(PodMint, is_initialized), MINT_INITIALIZED);
        assert_eq!(offset_of!(PodAccount, amount), AMOUNT.start);
        assert_eq!(offset_of!(PodAccount, state), STATE);
        assert_eq!(offset_of!(PodAccount, is_native), IS_NATIVE_TAG.start);
    }

    #[test]
    fn the_extension_offsets_are_those_of_the_interface() {
        assert_eq!(offset_of!(TransferHook, program_id), TRANSFER_HOOK_PROGRAM_OFFSET);
        assert_eq!(offset_of!(PausableConfig, paused), PAUSABLE_PAUSED_OFFSET);
        assert_eq!(
            offset_of!(ConfidentialTransferAccount, allow_non_confidential_credits),
            NON_CONFIDENTIAL_CREDITS_OFFSET
        );
    }

    #[test]
    fn the_mint_rules_follow_the_extensions() {
        let hook = [[0; 32], [5; 32]].concat();
        let rules = MintRules::default();

        assert_eq!(
            rules.with(extension(kind::TRANSFER_HOOK, &hook)),
            Ok(MintRules { hook_program: Some(Address::new_from_array([5; 32])), freezes_new_accounts: false })
        );
        assert_eq!(rules.with(extension(kind::TRANSFER_HOOK, &[0; 64])), Ok(rules));
        assert_eq!(
            rules.with(extension(kind::DEFAULT_ACCOUNT_STATE, &[DEFAULT_STATE_FROZEN])),
            Ok(MintRules { hook_program: None, freezes_new_accounts: true })
        );
        assert_eq!(rules.with(extension(kind::PERMANENT_DELEGATE, &[1; 32])), Ok(rules));
        assert_eq!(rules.with(extension(kind::TRANSFER_FEE_CONFIG, &[0; 108])), Ok(rules));
    }

    #[test]
    fn a_mint_with_a_hook_or_frozen_new_accounts_is_not_plain() {
        let hook = MintRules { hook_program: Some(Address::new_from_array([5; 32])), freezes_new_accounts: false };
        let frozen = MintRules { hook_program: None, freezes_new_accounts: true };

        assert!(MintRules::default().is_plain());
        assert!(!hook.is_plain());
        assert!(!frozen.is_plain());
    }

    #[test]
    fn the_mint_rules_refuse_what_stops_a_transfer() {
        let rules = MintRules::default();
        let paused = [[0; 32].as_slice(), &[1]].concat();

        assert_eq!(rules.with(extension(kind::NON_TRANSFERABLE, &[])), Err(Refusal::NonTransferable));
        assert_eq!(rules.with(extension(kind::PAUSABLE, &paused)), Err(Refusal::MintPaused));
        assert_eq!(rules.with(extension(kind::PAUSABLE, &[0; 33])), Ok(rules));
        assert_eq!(rules.with(extension(kind::INTEREST_BEARING_CONFIG, &[0; 52])), Err(Refusal::InterestBearing));
        assert_eq!(rules.with(extension(kind::SCALED_UI_AMOUNT, &[0; 56])), Err(Refusal::ScaledUiAmount));
        assert_eq!(rules.with(extension(kind::MEMO_TRANSFER, &[1])), Err(Refusal::UnsupportedExtension));
        assert_eq!(rules.with(extension(kind::PERMISSIONED_BURN + 1, &[])), Err(Refusal::UnsupportedExtension));
        assert_eq!(rules.with(extension(kind::TRANSFER_HOOK, &[0; 40])), Err(Refusal::InvalidTokenData));
    }
}
