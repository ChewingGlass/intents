//! The SPL Token and Token-2022 programs, the fields of a token account, and how to tell a mint
//! from a token account. Token-2022 keeps the offsets of SPL Token. It pads an account with
//! extensions past the length of a token account, and the byte at that length holds its type.

use core::ops::Range;

use crate::Address;

/// `TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`.
pub const TOKEN_PROGRAM: Address = Address([
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237, 95, 91, 55, 145,
    58, 140, 245, 133, 126, 255, 0, 169,
]);
/// `TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb`.
pub const TOKEN_2022_PROGRAM: Address = Address([
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77, 131, 185, 13, 39, 254,
    189, 249, 40, 216, 161, 139, 252,
]);
/// `So11111111111111111111111111111111111111112`, the native mint of SPL Token.
pub const WRAPPED_SOL: Address = Address([
    6, 155, 136, 87, 254, 171, 129, 132, 251, 104, 127, 99, 70, 24, 192, 53, 218, 196, 57, 220, 26, 235, 59, 85, 152,
    160, 240, 0, 0, 0, 0, 1,
]);

/// The length of an SPL Token mint, and of a Token-2022 mint before its extensions.
pub const MINT_LEN: usize = 82;
/// The length of a token account, and the offset of a Token-2022 account type.
pub const TOKEN_ACCOUNT_LEN: usize = 165;
/// A multisig. Token-2022 pads an account with extensions so that it never has this length.
const MULTISIG_LEN: usize = 355;

pub const ACCOUNT_TYPE_MINT: u8 = 1;
pub const ACCOUNT_TYPE_ACCOUNT: u8 = 2;

pub const MINT: Range<usize> = 0..32;
pub const OWNER: Range<usize> = 32..64;
pub const AMOUNT: Range<usize> = 64..72;
/// The delegate's `COption`: a 4-byte tag, then the address.
pub const DELEGATE: Range<usize> = 72..108;
/// The tag of the delegate's `COption`, which is zero for none.
pub const DELEGATE_TAG: Range<usize> = 72..76;
pub const DELEGATED_AMOUNT: Range<usize> = 121..129;
/// The close authority's `COption`: a 4-byte tag, then the address.
pub const CLOSE_AUTHORITY: Range<usize> = 129..165;
/// The tag of the close authority's `COption`, which is zero for none.
pub const CLOSE_AUTHORITY_TAG: Range<usize> = 129..133;
pub const STATE: usize = 108;
/// The tag of the `COption` of a native account's rent-exempt reserve.
pub const IS_NATIVE_TAG: Range<usize> = 109..113;

/// The mint authority's `COption`: a 4-byte tag, then the address.
pub const MINT_AUTHORITY: Range<usize> = 0..36;
pub const SUPPLY: Range<usize> = 36..44;
pub const DECIMALS_OFFSET: usize = 44;
pub const MINT_INITIALIZED: usize = 45;

/// Token-2022's `ExtensionType` numbers.
pub mod extension {
    pub const TRANSFER_FEE_CONFIG: u16 = 1;
    pub const TRANSFER_FEE_AMOUNT: u16 = 2;
    pub const MINT_CLOSE_AUTHORITY: u16 = 3;
    pub const CONFIDENTIAL_TRANSFER_MINT: u16 = 4;
    pub const CONFIDENTIAL_TRANSFER_ACCOUNT: u16 = 5;
    pub const DEFAULT_ACCOUNT_STATE: u16 = 6;
    pub const IMMUTABLE_OWNER: u16 = 7;
    pub const MEMO_TRANSFER: u16 = 8;
    pub const NON_TRANSFERABLE: u16 = 9;
    pub const INTEREST_BEARING_CONFIG: u16 = 10;
    pub const CPI_GUARD: u16 = 11;
    pub const PERMANENT_DELEGATE: u16 = 12;
    pub const NON_TRANSFERABLE_ACCOUNT: u16 = 13;
    pub const TRANSFER_HOOK: u16 = 14;
    pub const TRANSFER_HOOK_ACCOUNT: u16 = 15;
    pub const CONFIDENTIAL_TRANSFER_FEE_CONFIG: u16 = 16;
    pub const CONFIDENTIAL_TRANSFER_FEE_AMOUNT: u16 = 17;
    pub const METADATA_POINTER: u16 = 18;
    pub const TOKEN_METADATA: u16 = 19;
    pub const GROUP_POINTER: u16 = 20;
    pub const TOKEN_GROUP: u16 = 21;
    pub const GROUP_MEMBER_POINTER: u16 = 22;
    pub const TOKEN_GROUP_MEMBER: u16 = 23;
    pub const CONFIDENTIAL_MINT_BURN: u16 = 24;
    pub const SCALED_UI_AMOUNT: u16 = 25;
    pub const PAUSABLE: u16 = 26;
    pub const PAUSABLE_ACCOUNT: u16 = 27;
    pub const PERMISSIONED_BURN: u16 = 28;
}

/// The program that owns a token account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenProgram {
    Spl,
    Token2022,
}

impl TokenProgram {
    pub fn from_address(address: &Address) -> Option<Self> {
        match *address {
            TOKEN_PROGRAM => Some(Self::Spl),
            TOKEN_2022_PROGRAM => Some(Self::Token2022),
            _ => None,
        }
    }

    pub const fn address(self) -> Address {
        match self {
            Self::Spl => TOKEN_PROGRAM,
            Self::Token2022 => TOKEN_2022_PROGRAM,
        }
    }
}

/// The asset and authority that a token balance belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenIdentity {
    pub program: TokenProgram,
    pub mint: Address,
    pub authority: Address,
}

/// A delegate and the most it can spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delegation {
    pub delegate: Address,
    pub allowance: u64,
}

impl Delegation {
    pub fn permits(self, after: Self) -> bool {
        self.delegate == after.delegate && after.allowance <= self.allowance
    }
}

/// The delegate state of a valid token account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DelegationState {
    None,
    Some(Delegation),
}

impl DelegationState {
    pub fn permits_reduction_to(self, after: Self) -> bool {
        match after {
            Self::None => true,
            Self::Some(after) => matches!(self, Self::Some(before) if before.permits(after)),
        }
    }

    pub fn meets(self, requirement: Self) -> bool {
        match (self, requirement) {
            (Self::None, Self::None) => true,
            (Self::Some(actual), Self::Some(required)) => required.permits(actual),
            (Self::None, Self::Some(_)) | (Self::Some(_), Self::None) => false,
        }
    }
}

/// The state byte of a token account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenAccountState {
    Uninitialized,
    Initialized,
    Frozen,
}

/// The fields of a token account, read from its original data.
#[derive(Clone, Copy)]
pub struct TokenAccount<'a> {
    program: TokenProgram,
    data: &'a [u8],
}

impl<'a> TokenAccount<'a> {
    pub fn parse(owner: &Address, data: &'a [u8]) -> Option<Self> {
        let program = TokenProgram::from_address(owner)?;

        is_token_account(owner, data).then_some(Self { program, data })
    }

    pub fn identity(self) -> Option<TokenIdentity> {
        Some(TokenIdentity { program: self.program, mint: self.key(MINT)?, authority: self.key(OWNER)? })
    }

    pub fn balance(self) -> Option<u64> {
        self.integer(AMOUNT)
    }

    pub fn delegation(self) -> Option<DelegationState> {
        let allowance = self.integer(DELEGATED_AMOUNT)?;

        match optional_key(self.data, DELEGATE)? {
            Some(delegate) => Some(DelegationState::Some(Delegation { delegate, allowance })),
            None if allowance == 0 => Some(DelegationState::None),
            None => None,
        }
    }

    pub fn close_authority(self) -> Option<Option<Address>> {
        optional_key(self.data, CLOSE_AUTHORITY)
    }

    pub fn state(self) -> Option<TokenAccountState> {
        match self.data.get(STATE)? {
            0 => Some(TokenAccountState::Uninitialized),
            1 => Some(TokenAccountState::Initialized),
            2 => Some(TokenAccountState::Frozen),
            _ => None,
        }
    }

    /// A wrapped SOL account, which holds a rent-exempt reserve.
    pub fn is_native(self) -> bool {
        self.data.get(IS_NATIVE_TAG).is_some_and(|tag| tag != [0; 4])
    }

    /// The extensions of a Token-2022 account. An account of the base length holds none.
    pub fn extensions(self) -> Extensions<'a> {
        Extensions::of(self.data).unwrap_or(Extensions::NONE)
    }

    fn key(self, field: Range<usize>) -> Option<Address> {
        self.data.get(field)?.try_into().ok().map(Address)
    }

    fn integer(self, field: Range<usize>) -> Option<u64> {
        self.data.get(field)?.try_into().ok().map(u64::from_le_bytes)
    }
}

/// A mint of either token program, read in place.
#[derive(Clone, Copy)]
pub struct Mint<'a> {
    data: &'a [u8],
}

impl<'a> Mint<'a> {
    pub fn parse(owner: &Address, data: &'a [u8]) -> Option<Self> {
        is_mint(owner, data).then_some(Self { data })
    }

    pub fn is_initialized(self) -> bool {
        self.data.get(MINT_INITIALIZED) == Some(&1)
    }

    pub fn mint_authority(self) -> Option<Option<Address>> {
        optional_key(self.data, MINT_AUTHORITY)
    }

    pub fn supply(self) -> Option<u64> {
        self.data.get(SUPPLY)?.try_into().ok().map(u64::from_le_bytes)
    }

    pub fn decimals(self) -> Option<u8> {
        self.data.get(DECIMALS_OFFSET).copied()
    }

    /// The extensions of a Token-2022 mint. A mint of the base length holds none.
    pub fn extensions(self) -> Extensions<'a> {
        Extensions::of(self.data).unwrap_or(Extensions::NONE)
    }
}

/// A `COption` key: a 4-byte tag, then the address.
fn optional_key(data: &[u8], field: Range<usize>) -> Option<Option<Address>> {
    let (tag, key) = data.get(field)?.split_first_chunk::<4>()?;

    match tag {
        [0, 0, 0, 0] => Some(None),
        [1, 0, 0, 0] => Some(Some(Address(key.try_into().ok()?))),
        _ => None,
    }
}

pub fn is_token_program(owner: &Address) -> bool {
    *owner == TOKEN_PROGRAM || *owner == TOKEN_2022_PROGRAM
}

/// Whether `data`, owned by `owner`, is a mint of either token program.
pub fn is_mint(owner: &Address, data: &[u8]) -> bool {
    (data.len() == MINT_LEN && is_token_program(owner))
        || extension_account_type(owner, data) == Some(ACCOUNT_TYPE_MINT)
}

/// Whether `data`, owned by `owner`, is a token account of either token program.
pub fn is_token_account(owner: &Address, data: &[u8]) -> bool {
    (data.len() == TOKEN_ACCOUNT_LEN && is_token_program(owner))
        || extension_account_type(owner, data) == Some(ACCOUNT_TYPE_ACCOUNT)
}

/// Whether `data`, owned by `owner`, is a token account that holds nothing and that only its owner
/// controls: no amount, no delegate, and no close authority. Anyone can create an associated token
/// account in this state, so the guards treat it as one that does not exist.
pub fn is_blank_token_account(owner: &Address, data: &[u8]) -> bool {
    let empty = |range: Range<usize>| data.get(range).is_some_and(|bytes| bytes.iter().all(|byte| *byte == 0));

    is_token_account(owner, data) && empty(AMOUNT) && empty(DELEGATE_TAG) && empty(CLOSE_AUTHORITY_TAG)
}

/// Token-2022's `ExtensionType` numbers, by the camelCase name that a definition writes.
#[cfg(not(target_os = "solana"))]
pub const EXTENSION_TYPES: [(&str, u16); 28] = [
    ("transferFeeConfig", extension::TRANSFER_FEE_CONFIG),
    ("transferFeeAmount", extension::TRANSFER_FEE_AMOUNT),
    ("mintCloseAuthority", extension::MINT_CLOSE_AUTHORITY),
    ("confidentialTransferMint", extension::CONFIDENTIAL_TRANSFER_MINT),
    ("confidentialTransferAccount", extension::CONFIDENTIAL_TRANSFER_ACCOUNT),
    ("defaultAccountState", extension::DEFAULT_ACCOUNT_STATE),
    ("immutableOwner", extension::IMMUTABLE_OWNER),
    ("memoTransfer", extension::MEMO_TRANSFER),
    ("nonTransferable", extension::NON_TRANSFERABLE),
    ("interestBearingConfig", extension::INTEREST_BEARING_CONFIG),
    ("cpiGuard", extension::CPI_GUARD),
    ("permanentDelegate", extension::PERMANENT_DELEGATE),
    ("nonTransferableAccount", extension::NON_TRANSFERABLE_ACCOUNT),
    ("transferHook", extension::TRANSFER_HOOK),
    ("transferHookAccount", extension::TRANSFER_HOOK_ACCOUNT),
    ("confidentialTransferFeeConfig", extension::CONFIDENTIAL_TRANSFER_FEE_CONFIG),
    ("confidentialTransferFeeAmount", extension::CONFIDENTIAL_TRANSFER_FEE_AMOUNT),
    ("metadataPointer", extension::METADATA_POINTER),
    ("tokenMetadata", extension::TOKEN_METADATA),
    ("groupPointer", extension::GROUP_POINTER),
    ("tokenGroup", extension::TOKEN_GROUP),
    ("groupMemberPointer", extension::GROUP_MEMBER_POINTER),
    ("tokenGroupMember", extension::TOKEN_GROUP_MEMBER),
    ("confidentialMintBurn", extension::CONFIDENTIAL_MINT_BURN),
    ("scaledUiAmount", extension::SCALED_UI_AMOUNT),
    ("pausable", extension::PAUSABLE),
    ("pausableAccount", extension::PAUSABLE_ACCOUNT),
    ("permissionedBurn", extension::PERMISSIONED_BURN),
];

const TLV_OFFSET: usize = TOKEN_ACCOUNT_LEN + 1;
const TLV_HEADER_LEN: usize = 4;

/// Whether a Token-2022 mint or token account holds an extension of type `extension`. An account of
/// the base length holds none. `None` is data of another layout, or a TLV entry that overruns it.
pub fn holds_extension(owner: &Address, data: &[u8], extension: u16) -> Option<bool> {
    if *owner != TOKEN_2022_PROGRAM {
        return None;
    }

    if data.len() == MINT_LEN || data.len() == TOKEN_ACCOUNT_LEN {
        return Some(false);
    }

    extension_account_type(owner, data)?;

    Extensions::of(data)?.find(extension).ok().map(|value| value.is_some())
}

/// One type-length-value entry of a Token-2022 account's extensions. `offset` is where `value`
/// starts in the account data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extension<'a> {
    pub kind: u16,
    pub value: &'a [u8],
    pub offset: usize,
}

/// Token data that Token-2022 does not write: an entry with a type and no length, or a length that
/// runs past the end of the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTokenData;

/// The TLV entries of a Token-2022 mint or token account, after its account type byte. The walk
/// ends at an entry of type zero, or where fewer bytes than a type remain, as Token-2022's own walk
/// does. [`Extensions::rest`] then holds the bytes from that point. A malformed entry ends the walk
/// with one error.
#[derive(Clone, Copy, Debug)]
pub struct Extensions<'a> {
    rest: &'a [u8],
    at: usize,
}

impl<'a> Extensions<'a> {
    const NONE: Self = Self { rest: &[], at: TLV_OFFSET };

    /// The entries of `data`, or `None` when it holds no account type byte.
    pub fn of(data: &'a [u8]) -> Option<Self> {
        data.get(TLV_OFFSET..).map(|rest| Self { rest, at: TLV_OFFSET })
    }

    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }

    /// The value of the first entry of `kind`.
    pub fn find(self, kind: u16) -> Result<Option<&'a [u8]>, InvalidTokenData> {
        for entry in self {
            let entry = entry?;
            if entry.kind == kind {
                return Ok(Some(entry.value));
            }
        }

        Ok(None)
    }

    fn malformed(&mut self) -> Option<Result<Extension<'a>, InvalidTokenData>> {
        self.rest = &[];

        Some(Err(InvalidTokenData))
    }
}

impl<'a> Iterator for Extensions<'a> {
    type Item = Result<Extension<'a>, InvalidTokenData>;

    fn next(&mut self) -> Option<Self::Item> {
        let (kind, after_kind) = self.rest.split_first_chunk::<2>()?;
        let kind = u16::from_le_bytes(*kind);

        if kind == 0 {
            return None;
        }

        let Some((len, after)) = after_kind.split_first_chunk::<2>() else { return self.malformed() };
        let Some((value, rest)) = after.split_at_checked(usize::from(u16::from_le_bytes(*len))) else {
            return self.malformed();
        };
        let Some(offset) = self.at.checked_add(TLV_HEADER_LEN) else { return self.malformed() };
        let Some(next) = offset.checked_add(value.len()) else { return self.malformed() };

        self.rest = rest;
        self.at = next;

        Some(Ok(Extension { kind, value, offset }))
    }
}

/// The account type of a Token-2022 account with extensions.
fn extension_account_type(owner: &Address, data: &[u8]) -> Option<u8> {
    if *owner != TOKEN_2022_PROGRAM || data.len() <= TOKEN_ACCOUNT_LEN || data.len() == MULTISIG_LEN {
        return None;
    }

    data.get(TOKEN_ACCOUNT_LEN).copied()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    fn extended(account_type: u8) -> [u8; 200] {
        let mut data = [0; 200];
        data[TOKEN_ACCOUNT_LEN] = account_type;
        data
    }

    /// A Token-2022 mint whose TLV entries are `entries`, each a type and a value.
    fn mint_with(entries: &[(u16, &[u8])]) -> std::vec::Vec<u8> {
        let mut data = std::vec![0; TOKEN_ACCOUNT_LEN];
        data.push(ACCOUNT_TYPE_MINT);

        for (kind, value) in entries {
            data.extend(kind.to_le_bytes());
            data.extend(u16::try_from(value.len()).unwrap().to_le_bytes());
            data.extend(*value);
        }

        data
    }

    #[test]
    fn finds_an_extension_among_the_tlv_entries() {
        let fee = 1;
        let mint = mint_with(&[(18, &[7; 64]), (fee, &[0; 108])]);

        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &mint, fee), Some(true));
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &mint, 14), Some(false));
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &mint_with(&[(18, &[7; 64])]), fee), Some(false));
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &[0; MINT_LEN], fee), Some(false));
        assert_eq!(holds_extension(&TOKEN_PROGRAM, &mint, fee), None);
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &[0; MULTISIG_LEN], fee), None);

        let mut overrun = mint_with(&[(18, &[7; 64])]);
        overrun.truncate(overrun.len() - 1);
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &overrun, fee), None);

        let mut padded = mint_with(&[(18, &[7; 64])]);
        padded.extend([0; 8]);
        padded.extend(fee.to_le_bytes());
        assert_eq!(holds_extension(&TOKEN_2022_PROGRAM, &padded, fee), Some(false));
    }

    #[test]
    fn the_extensions_end_at_a_zero_type_and_stop_at_an_overrun() {
        let first = Extension { kind: 18, value: &[7; 2], offset: TLV_OFFSET + TLV_HEADER_LEN };
        let mut padded = mint_with(&[(18, &[7; 2])]);
        padded.extend([0, 0, 5]);
        let mut entries = Extensions::of(&padded).unwrap();

        assert_eq!(entries.next(), Some(Ok(first)));
        assert_eq!(entries.next(), None);
        assert_eq!(entries.rest(), [0, 0, 5]);

        let mut overrun = mint_with(&[(18, &[7; 2]), (3, &[1; 32])]);
        overrun.truncate(overrun.len() - 1);
        let walked: std::vec::Vec<_> = Extensions::of(&overrun).unwrap().collect();

        assert_eq!(walked, [Ok(first), Err(InvalidTokenData)]);
    }

    /// Token-2022 refuses a type with no length after it, and ends its walk where fewer bytes than
    /// a type remain.
    #[test]
    fn a_type_without_a_length_is_malformed_as_token_2022_reads_it() {
        let mut typed = mint_with(&[(18, &[7; 2])]);
        typed.extend([3, 0, 1]);
        let walked: std::vec::Vec<_> = Extensions::of(&typed).unwrap().collect();
        assert_eq!(walked.last(), Some(&Err(InvalidTokenData)));

        let mut one_byte = mint_with(&[(18, &[7; 2])]);
        one_byte.push(3);
        assert_eq!(Extensions::of(&one_byte).unwrap().count(), 1);
        assert_eq!(Extensions::of(&one_byte).unwrap().find(3), Ok(None));
    }

    #[test]
    fn reads_the_extensions_of_a_mint_in_order() {
        let mint = mint_with(&[(extension::NON_TRANSFERABLE, &[]), (extension::PAUSABLE, &[7, 1])]);
        let mint = Mint::parse(&TOKEN_2022_PROGRAM, &mint).unwrap();
        let kinds: std::vec::Vec<u16> = mint.extensions().map(|entry| entry.unwrap().kind).collect();

        assert_eq!(kinds, [extension::NON_TRANSFERABLE, extension::PAUSABLE]);
        assert_eq!(mint.extensions().find(extension::PAUSABLE), Ok(Some(&[7, 1][..])));
        assert_eq!(mint.extensions().find(extension::TRANSFER_HOOK), Ok(None));
    }

    #[test]
    fn an_uninitialized_type_ends_the_entries_and_a_value_past_the_data_is_one_error() {
        let mut ended = mint_with(&[]);
        ended.extend([0, 0, 9, 9, 26, 0]);
        assert_eq!(Extensions::of(&ended).unwrap().count(), 0);

        let mut overrun = mint_with(&[]);
        overrun.extend([26, 0, 9, 0, 1]);
        let entries: std::vec::Vec<_> = Extensions::of(&overrun).unwrap().collect();
        assert_eq!(entries, [Err(InvalidTokenData)]);
    }

    #[test]
    fn a_mint_with_the_wrong_account_type_is_not_a_mint() {
        let mut data = mint_with(&[(extension::PAUSABLE, &[0; 33])]);
        data[TOKEN_ACCOUNT_LEN] = ACCOUNT_TYPE_ACCOUNT;

        assert!(Mint::parse(&TOKEN_2022_PROGRAM, &data).is_none());
        assert!(TokenAccount::parse(&TOKEN_2022_PROGRAM, &data).is_some());
    }

    #[test]
    fn a_mint_and_a_token_account_read_their_fields() {
        let mut mint = std::vec![0; MINT_LEN];
        mint[MINT_AUTHORITY][..4].copy_from_slice(&[1, 0, 0, 0]);
        mint[4..36].copy_from_slice(&[5; 32]);
        mint[SUPPLY].copy_from_slice(&7u64.to_le_bytes());
        mint[DECIMALS_OFFSET] = 6;
        mint[MINT_INITIALIZED] = 1;
        let mint = Mint::parse(&TOKEN_PROGRAM, &mint).unwrap();

        assert_eq!(mint.mint_authority(), Some(Some(Address([5; 32]))));
        assert_eq!((mint.supply(), mint.decimals(), mint.is_initialized()), (Some(7), Some(6), true));
        assert_eq!(mint.extensions().count(), 0);

        let mut account = [0; TOKEN_ACCOUNT_LEN];
        account[STATE] = 2;
        account[IS_NATIVE_TAG].copy_from_slice(&[1, 0, 0, 0]);
        let account = TokenAccount::parse(&TOKEN_2022_PROGRAM, &account).unwrap();

        assert_eq!(account.state(), Some(TokenAccountState::Frozen));
        assert!(account.is_native());
        assert_eq!(account.extensions().count(), 0);
    }

    #[test]
    fn a_mint_a_token_account_and_a_multisig_are_told_apart() {
        let other = Address([9; 32]);

        assert!(is_mint(&TOKEN_PROGRAM, &[0; MINT_LEN]));
        assert!(is_mint(&TOKEN_2022_PROGRAM, &[0; MINT_LEN]));
        assert!(is_mint(&TOKEN_2022_PROGRAM, &extended(ACCOUNT_TYPE_MINT)));
        assert!(!is_mint(&TOKEN_2022_PROGRAM, &extended(ACCOUNT_TYPE_ACCOUNT)));
        assert!(!is_mint(&TOKEN_PROGRAM, &extended(ACCOUNT_TYPE_MINT)));
        assert!(!is_mint(&TOKEN_2022_PROGRAM, &[0; TOKEN_ACCOUNT_LEN]));
        assert!(!is_mint(&other, &[0; MINT_LEN]));

        assert!(is_token_account(&TOKEN_PROGRAM, &[0; TOKEN_ACCOUNT_LEN]));
        assert!(is_token_account(&TOKEN_2022_PROGRAM, &[0; TOKEN_ACCOUNT_LEN]));
        assert!(is_token_account(&TOKEN_2022_PROGRAM, &extended(ACCOUNT_TYPE_ACCOUNT)));
        assert!(!is_token_account(&TOKEN_2022_PROGRAM, &extended(ACCOUNT_TYPE_MINT)));
        assert!(!is_token_account(&TOKEN_PROGRAM, &extended(ACCOUNT_TYPE_ACCOUNT)));
        assert!(!is_token_account(&TOKEN_PROGRAM, &[0; MINT_LEN]));
        assert!(!is_token_account(&other, &[0; TOKEN_ACCOUNT_LEN]));

        assert!(!is_mint(&TOKEN_2022_PROGRAM, &[ACCOUNT_TYPE_MINT; MULTISIG_LEN]));
        assert!(!is_token_account(&TOKEN_2022_PROGRAM, &[ACCOUNT_TYPE_ACCOUNT; MULTISIG_LEN]));
    }
}
