//! The kind of each account before the span, read from its owner and its data, and the
//! authorities that each kind holds. Rule 3 keeps each authority that a signer input holds. A key
//! that can withdraw or close an account can move its lamports. Those lamports count as that key's
//! SOL only when no other key can move them (`controlled.rs`).
//!
//! The native kinds leave out what a normal use changes: a mint's supply, a stake account's state
//! and delegation, a nonce, a lookup table's addresses, a vote account's votes, and a program's
//! deploy slot. A Token-2022 mint holds the authorities of its extensions in a list of
//! type-length-value entries after the base mint, so their offsets differ for each mint.

use core::ops::Range;

use alloc::vec::Vec;

use intents_engine::token::{is_mint, Extensions, TokenAccount, ACCOUNT_TYPE_MINT, TOKEN_ACCOUNT_LEN};
use intents_spec::Address;

use crate::guards::GuardedAccount;
use crate::GuardError;

/// `Stake11111111111111111111111111111111111111`.
pub(crate) const STAKE_PROGRAM: Address = Address([
    6, 161, 216, 23, 145, 55, 84, 42, 152, 52, 55, 189, 254, 42, 122, 178, 85, 127, 83, 92, 138, 120, 114, 43, 104,
    164, 157, 192, 0, 0, 0, 0,
]);
/// `BPFLoaderUpgradeab1e11111111111111111111111`.
pub(crate) const UPGRADEABLE_LOADER: Address = Address([
    2, 168, 246, 145, 78, 136, 161, 176, 226, 16, 21, 62, 247, 99, 174, 43, 0, 194, 185, 61, 22, 193, 36, 210, 192, 83,
    122, 16, 4, 128, 0, 0,
]);
/// `Vote111111111111111111111111111111111111111`.
pub(crate) const VOTE_PROGRAM: Address = Address([
    7, 97, 72, 29, 53, 116, 116, 187, 124, 77, 118, 36, 235, 211, 189, 179, 216, 53, 94, 115, 209, 16, 67, 252, 13,
    163, 83, 128, 0, 0, 0, 0,
]);
/// `AddressLookupTab1e1111111111111111111111111`.
pub(crate) const LOOKUP_TABLE_PROGRAM: Address = Address([
    2, 119, 166, 175, 151, 51, 155, 122, 200, 141, 24, 146, 201, 4, 70, 245, 0, 2, 48, 146, 102, 246, 46, 83, 193, 24,
    36, 73, 130, 0, 0, 0,
]);
pub(crate) const SYSTEM_PROGRAM: Address = Address([0; 32]);

const STAKE_LEN: usize = 200;
const NONCE_LEN: usize = 80;
/// The `UpgradeableLoaderState` tags of a buffer and of a program's data.
const BUFFER_TAG: [u8; 4] = [1, 0, 0, 0];
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
/// A lookup table's `ProgramState` tag.
const LOOKUP_TABLE_TAG: [u8; 4] = [1, 0, 0, 0];
/// The vote state versions whose node key and withdrawer sit at bytes 4 and 36.
const VOTE_VERSIONS: [[u8; 4]; 3] = [[1, 0, 0, 0], [2, 0, 0, 0], [3, 0, 0, 0]];
/// The tag of a set `COption` key in an SPL mint, and of a set `Option` key.
const COPTION_SOME: [u8; 4] = [1, 0, 0, 0];
const OPTION_SOME: [u8; 1] = [1];

/// What an account is before the span. Every guarded account has exactly one state, so a new state
/// breaks every site that must decide what it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccountState {
    /// No lamports: no account, or one that the span may create.
    Absent,
    /// A System account with no data, such as a wallet or an address that someone funded.
    Wallet,
    Nonce,
    /// A token account. A blank one holds nothing and names no delegate or close authority.
    Token {
        blank: bool,
    },
    Mint,
    Stake,
    ProgramData,
    Buffer,
    LookupTable,
    Vote,
    /// Another account of the upgradeable loader, such as a program, which holds no authority.
    Loader,
    /// An account of a kind that the implementation declares.
    Declared,
    /// An account whose kind the code does not know.
    Unknown,
}

impl AccountState {
    /// `token` is [`GuardedAccount::token`] of `account`.
    pub(crate) fn of(account: &GuardedAccount<'_>, token: Option<TokenAccount<'_>>, declared: bool) -> Self {
        let (owner, data) = (&account.owner, account.data);
        let tagged = |tag: &[u8]| data.starts_with(tag);

        if account.lamports == 0 {
            Self::Absent
        } else if *owner == SYSTEM_PROGRAM {
            match data.len() {
                0 => Self::Wallet,
                NONCE_LEN => Self::Nonce,
                _ => Self::Unknown,
            }
        } else if let Some(token) = token {
            Self::Token { blank: token.is_blank() }
        } else if is_mint(owner, data) {
            Self::Mint
        } else if *owner == STAKE_PROGRAM && data.len() == STAKE_LEN {
            Self::Stake
        } else if *owner == UPGRADEABLE_LOADER && tagged(&PROGRAM_DATA_TAG) {
            Self::ProgramData
        } else if *owner == UPGRADEABLE_LOADER && tagged(&BUFFER_TAG) {
            Self::Buffer
        } else if *owner == UPGRADEABLE_LOADER {
            Self::Loader
        } else if *owner == LOOKUP_TABLE_PROGRAM && tagged(&LOOKUP_TABLE_TAG) {
            Self::LookupTable
        } else if *owner == VOTE_PROGRAM && VOTE_VERSIONS.iter().any(|version| tagged(version)) {
            Self::Vote
        } else if declared {
            Self::Declared
        } else {
            Self::Unknown
        }
    }
}

/// A 32-byte key at `key`, set only when `set_tag` starts `kept`. When the key names an owner whose
/// authorities rule 3 keeps, the bytes of `kept` keep their value. `withdraws` marks a key that can
/// take the account's lamports, or whose lockup can hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Authority {
    pub(crate) key: u16,
    pub(crate) kept: Range<u16>,
    pub(crate) set_tag: Option<&'static [u8]>,
    pub(crate) withdraws: bool,
}

impl Authority {
    const fn fixed(key: u16, kept: Range<u16>, set_tag: Option<&'static [u8]>, withdraws: bool) -> Self {
        Self { key, kept, set_tag, withdraws }
    }

    /// The key in `data`, when it is set.
    pub(crate) fn set_key(&self, data: &[u8]) -> Option<Address> {
        let start = usize::from(self.kept.start);
        let set = self.set_tag.is_none_or(|tag| data.get(start..).is_some_and(|rest| rest.starts_with(tag)));

        key_at(data, self.key).filter(|_| set)
    }
}

/// The 32-byte key at `at` in `data`.
pub(crate) fn key_at(data: &[u8], at: u16) -> Option<Address> {
    data.get(usize::from(at)..)?.first_chunk::<KEY_LEN>().map(|key| Address(*key))
}

const KEY_LEN: usize = 32;

/// The authorities of an account in `state`. A token account's authorities have their own guard.
pub(crate) fn authorities(state: AccountState, data: &[u8]) -> Result<Vec<Authority>, GuardError> {
    let some = Some(&COPTION_SOME[..]);
    let option = Some(&OPTION_SOME[..]);

    Ok(match state {
        AccountState::Nonce => alloc::vec![Authority::fixed(8, 8..40, None, true)],
        AccountState::Stake => alloc::vec![
            Authority::fixed(12, 12..124, None, false),
            Authority::fixed(44, 12..124, None, true),
            Authority::fixed(92, 12..124, None, true),
        ],
        // The mint authority takes the lamports above rent with `WithdrawExcessLamports`.
        AccountState::Mint => {
            let base = [Authority::fixed(4, 0..36, some, true), Authority::fixed(50, 46..82, some, false)];

            base.into_iter().chain(extension_authorities(data)?).collect()
        }
        AccountState::ProgramData => alloc::vec![Authority::fixed(13, 12..45, option, true)],
        AccountState::Buffer => alloc::vec![Authority::fixed(5, 4..37, option, true)],
        AccountState::LookupTable => alloc::vec![Authority::fixed(22, 21..54, option, true)],
        AccountState::Vote => alloc::vec![Authority::fixed(36, 4..68, None, true)],
        AccountState::Absent
        | AccountState::Wallet
        | AccountState::Token { .. }
        | AccountState::Loader
        | AccountState::Declared
        | AccountState::Unknown => Vec::new(),
    })
}

/// The authority keys of a Token-2022 mint extension: each key's offset in the extension's value,
/// how many bytes from the value's start keep their value with it, and whether it can close the
/// mint. Keys of an extension that holds none, or that this list does not know, are left out.
fn extension_keys(extension: u16) -> &'static [(u16, u16, bool)] {
    match extension {
        // The transfer fee config authority and the withheld withdraw authority.
        1 => &[(0, 64, false), (32, 64, false)],
        // The mint close authority.
        3 => &[(0, 32, true)],
        // Confidential transfer, interest rate, permanent delegate, confidential transfer fee,
        // token metadata, token group, scaled UI amount, and permissioned burn.
        4 | 10 | 12 | 16 | 19 | 21 | 25 | 28 => &[(0, 32, false)],
        // The transfer hook, metadata pointer, group pointer, and member pointer: the authority and
        // the address that it sets.
        14 | 18 | 20 | 22 => &[(0, 64, false)],
        // The pause authority and the paused flag.
        26 => &[(0, 33, false)],
        _ => &[],
    }
}

/// The authorities of each extension of a Token-2022 mint. Token-2022 writes no malformed entry,
/// so one fails the guard.
fn extension_authorities(data: &[u8]) -> Result<Vec<Authority>, GuardError> {
    if data.get(TOKEN_ACCOUNT_LEN) != Some(&ACCOUNT_TYPE_MINT) {
        return Ok(Vec::new());
    }

    let mut entries = Extensions::of(data).ok_or(GuardError::Violated)?;
    let mut authorities = Vec::new();

    while let Some(entry) = entries.next() {
        let entry = entry.map_err(|_| GuardError::Violated)?;
        let end = data.len().checked_sub(entries.rest().len()).ok_or(GuardError::Overflow)?;
        let start = offset(end.checked_sub(entry.value.len()).ok_or(GuardError::Overflow)?)?;

        for (key, kept, withdraws) in extension_keys(entry.kind) {
            let key = start.checked_add(*key).ok_or(GuardError::Overflow)?;
            let end = start.checked_add(*kept).ok_or(GuardError::Overflow)?;
            authorities.push(Authority { key, kept: start..end, set_tag: None, withdraws: *withdraws });
        }
    }

    Ok(authorities)
}

fn offset(at: usize) -> Result<u16, GuardError> {
    u16::try_from(at).map_err(|_| GuardError::Overflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_constants_are_their_addresses() {
        let address = |text: &str| Address(solana_address::Address::from_str_const(text).to_bytes());

        assert_eq!(STAKE_PROGRAM, address("Stake11111111111111111111111111111111111111"));
        assert_eq!(UPGRADEABLE_LOADER, address("BPFLoaderUpgradeab1e11111111111111111111111"));
        assert_eq!(VOTE_PROGRAM, address("Vote111111111111111111111111111111111111111"));
        assert_eq!(LOOKUP_TABLE_PROGRAM, address("AddressLookupTab1e1111111111111111111111111"));
    }

    /// The wallet page lists the programs that the guard reads by kind. This list is the file that the
    /// page's test reads, so a kind of a new program fails here until the file names it.
    #[test]
    fn the_measured_programs_file_names_each_kind_of_program() {
        use alloc::format;
        use alloc::string::String;
        use intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};

        let named = |program: &Address| format!("kind {}", bs58::encode(program.0).into_string());
        let mut known: Vec<String> = [
            SYSTEM_PROGRAM,
            STAKE_PROGRAM,
            VOTE_PROGRAM,
            LOOKUP_TABLE_PROGRAM,
            UPGRADEABLE_LOADER,
            TOKEN_PROGRAM,
            TOKEN_2022_PROGRAM,
        ]
        .iter()
        .map(named)
        .collect();
        let mut listed: Vec<&str> =
            include_str!("../measured-programs.txt").lines().filter(|line| line.starts_with("kind ")).collect();
        known.sort();
        listed.sort_unstable();

        assert_eq!(listed, known);
    }

    /// Each extension's authority sits at the start of its value, whatever extensions come before.
    #[test]
    fn reads_the_authorities_of_each_extension_in_order() {
        let key = Address([7; 32]);
        let entry = |kind: u16, value: &[u8]| {
            [&kind.to_le_bytes()[..], &u16::try_from(value.len()).unwrap().to_le_bytes(), value].concat()
        };
        let mut mint = [0u8; 165].to_vec();
        mint.push(ACCOUNT_TYPE_MINT);
        mint.extend(entry(9, &[]));
        mint.extend(entry(3, &key.0));
        mint.extend(entry(14, &[[0; 32], key.0].concat()));
        mint.extend(entry(29, &key.0));

        let found = extension_authorities(&mint).unwrap();

        assert_eq!(found.len(), 2, "the close authority and the transfer hook");
        assert_eq!(found[0], Authority { key: 174, kept: 174..206, set_tag: None, withdraws: true });
        assert_eq!(found[1].kept, 210..274);
        assert_eq!(found[0].set_key(&mint), Some(key));
        assert_ne!(found[1].set_key(&mint), Some(key), "the hook's authority is unset");
    }

    #[test]
    fn a_set_tag_gates_the_key() {
        let key = Address([7; 32]);
        let set = [&[1, 0, 0, 0][..], &key.0].concat();
        let unset = [&[0, 0, 0, 0][..], &key.0].concat();
        let authority = Authority::fixed(4, 0..36, Some(&COPTION_SOME), false);

        assert_eq!(authority.set_key(&set), Some(key));
        assert_eq!(authority.set_key(&unset), None);
    }
}
