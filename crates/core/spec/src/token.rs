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

        match self.optional_key(DELEGATE)? {
            Some(delegate) => Some(DelegationState::Some(Delegation { delegate, allowance })),
            None if allowance == 0 => Some(DelegationState::None),
            None => None,
        }
    }

    pub fn close_authority(self) -> Option<Option<Address>> {
        self.optional_key(CLOSE_AUTHORITY)
    }

    fn key(self, field: Range<usize>) -> Option<Address> {
        self.data.get(field)?.try_into().ok().map(Address)
    }

    fn optional_key(self, field: Range<usize>) -> Option<Option<Address>> {
        let (tag, key) = self.data.get(field)?.split_first_chunk::<4>()?;

        match tag {
            [0, 0, 0, 0] => Some(None),
            [1, 0, 0, 0] => Some(Some(Address(key.try_into().ok()?))),
            _ => None,
        }
    }

    fn integer(self, field: Range<usize>) -> Option<u64> {
        self.data.get(field)?.try_into().ok().map(u64::from_le_bytes)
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
    ("transferFeeConfig", 1),
    ("transferFeeAmount", 2),
    ("mintCloseAuthority", 3),
    ("confidentialTransferMint", 4),
    ("confidentialTransferAccount", 5),
    ("defaultAccountState", 6),
    ("immutableOwner", 7),
    ("memoTransfer", 8),
    ("nonTransferable", 9),
    ("interestBearingConfig", 10),
    ("cpiGuard", 11),
    ("permanentDelegate", 12),
    ("nonTransferableAccount", 13),
    ("transferHook", 14),
    ("transferHookAccount", 15),
    ("confidentialTransferFeeConfig", 16),
    ("confidentialTransferFeeAmount", 17),
    ("metadataPointer", 18),
    ("tokenMetadata", 19),
    ("groupPointer", 20),
    ("tokenGroup", 21),
    ("groupMemberPointer", 22),
    ("tokenGroupMember", 23),
    ("confidentialMintBurn", 24),
    ("scaledUiAmount", 25),
    ("pausable", 26),
    ("pausableAccount", 27),
    ("permissionedBurn", 28),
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

    for entry in Extensions::of(data)? {
        if entry.ok()?.kind == extension {
            return Some(true);
        }
    }

    Some(false)
}

/// One type-length-value entry of a Token-2022 account's extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extension<'a> {
    pub kind: u16,
    pub value: &'a [u8],
}

/// A TLV entry whose length runs past the end of the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overrun;

/// The TLV entries of a Token-2022 mint or token account, after its account type byte. The walk
/// ends at an entry of type zero, or where fewer bytes than a header remain. [`Extensions::rest`]
/// then holds the bytes from that point. An entry that overruns the data ends the walk.
#[derive(Clone, Copy, Debug)]
pub struct Extensions<'a> {
    rest: &'a [u8],
}

impl<'a> Extensions<'a> {
    /// The entries of `data`, or `None` when it holds no account type byte.
    pub fn of(data: &'a [u8]) -> Option<Self> {
        data.get(TLV_OFFSET..).map(|rest| Self { rest })
    }

    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }
}

impl<'a> Iterator for Extensions<'a> {
    type Item = Result<Extension<'a>, Overrun>;

    fn next(&mut self) -> Option<Self::Item> {
        let ([kind_low, kind_high, len_low, len_high], after) = self.rest.split_first_chunk::<TLV_HEADER_LEN>()?;
        let kind = u16::from_le_bytes([*kind_low, *kind_high]);

        if kind == 0 {
            return None;
        }

        let Some((value, rest)) = after.split_at_checked(usize::from(u16::from_le_bytes([*len_low, *len_high]))) else {
            self.rest = &[];
            return Some(Err(Overrun));
        };

        self.rest = rest;

        Some(Ok(Extension { kind, value }))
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
        let mut padded = mint_with(&[(18, &[7; 2])]);
        padded.extend([0, 0, 5]);
        let mut entries = Extensions::of(&padded).unwrap();

        assert_eq!(entries.next(), Some(Ok(Extension { kind: 18, value: &[7; 2] })));
        assert_eq!(entries.next(), None);
        assert_eq!(entries.rest(), [0, 0, 5]);

        let mut overrun = mint_with(&[(18, &[7; 2]), (3, &[1; 32])]);
        overrun.truncate(overrun.len() - 1);
        let walked: std::vec::Vec<_> = Extensions::of(&overrun).unwrap().collect();

        assert_eq!(walked, [Ok(Extension { kind: 18, value: &[7; 2] }), Err(Overrun)]);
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
