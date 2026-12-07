use alloc::vec::Vec;

use sdp_intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_ACCOUNT_LEN};
use sdp_intents_engine::DeclaredKind;
use sdp_intents_spec::labels::{Labels, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use sdp_intents_spec::{Address, REGISTRY_PROGRAM};

use crate::guards::GuardedAccount;
use crate::kinds::AccountState;
use crate::GuardError;

pub(crate) enum CoverageGuard {
    Native { address: Address },
    Labels { address: Address },
    Declared { address: Address, owner: Address, data_len: u16, discriminator: Vec<u8> },
}

impl CoverageGuard {
    pub(crate) fn for_remote(account: &GuardedAccount<'_>, kinds: &[DeclaredKind<'_>]) -> Result<Self, GuardError> {
        if labels_identity(account).is_some() {
            return Ok(Self::Labels { address: account.address });
        }

        let declared =
            kinds.iter().find(|kind| kind.covers_remote_layout() && kind.matches(&account.owner, account.data));

        if AccountState::of(account, declared.is_some()) == AccountState::Declared {
            let kind = declared.ok_or(GuardError::UnsupportedAccount)?;
            let data_len = u16::try_from(account.data.len()).map_err(|_| GuardError::UnsupportedAccount)?;
            let fields_fit = kind
                .authorities()
                .try_fold(true, |fit, authority| Ok::<_, GuardError>(fit && authority?.bytes().end <= data_len))?;

            if !fields_fit {
                return Err(GuardError::UnsupportedAccount);
            }

            return Ok(Self::Declared {
                address: account.address,
                owner: kind.owner,
                data_len,
                discriminator: kind.discriminator.to_vec(),
            });
        }

        if native_supported(account) {
            Ok(Self::Native { address: account.address })
        } else {
            Err(GuardError::UnsupportedAccount)
        }
    }
}

pub(crate) fn native_supported(account: &GuardedAccount<'_>) -> bool {
    if labels_identity(account).is_some() {
        return true;
    }

    match AccountState::of(account, false) {
        AccountState::Mint => extensions_supported(account, ExtensionLayout::Mint),
        AccountState::Token { .. } => {
            account.token().is_some_and(|token| token.delegation().is_some() && token.close_authority().is_some())
                && extensions_supported(account, ExtensionLayout::Token)
        }
        AccountState::Loader => {
            account.data == [0, 0, 0, 0] || (account.data.len() == 36 && account.data.starts_with(&[2, 0, 0, 0]))
        }
        AccountState::Absent
        | AccountState::Wallet
        | AccountState::Nonce
        | AccountState::Stake
        | AccountState::ProgramData
        | AccountState::Buffer
        | AccountState::LookupTable
        | AccountState::Vote => true,
        AccountState::Declared | AccountState::Unknown => false,
    }
}

const LABELS_IDENTITY_START: usize = LABELS_DISCRIMINATOR.len();
const LABELS_IDENTITY_LEN: usize = core::mem::offset_of!(LabelsHeaderV1, kind_count);
const LABELS_IDENTITY_END: usize = LABELS_IDENTITY_START + LABELS_IDENTITY_LEN;

pub(crate) fn labels_identity<'data>(account: &GuardedAccount<'data>) -> Option<&'data [u8]> {
    if account.owner != REGISTRY_PROGRAM || account.closed() {
        return None;
    }

    Labels::parse(account.data).ok()?;

    account.data.get(LABELS_IDENTITY_START..LABELS_IDENTITY_END)
}

pub(crate) fn declared_holds(
    account: &GuardedAccount<'_>,
    owner: Address,
    data_len: u16,
    discriminator: &[u8],
) -> bool {
    account.lamports == 0
        || (account.owner == owner
            && usize::from(data_len) == account.data.len()
            && account.data.starts_with(discriminator))
}

#[derive(Clone, Copy)]
enum ExtensionLayout {
    Mint,
    Token,
}

#[derive(Clone, Copy)]
enum CoveredExtension {
    MintCloseAuthority,
    NonTransferable,
    PermanentDelegate,
    ImmutableOwner,
    NonTransferableAccount,
}

impl CoveredExtension {
    fn parse(tag: u16) -> Option<Self> {
        match tag {
            3 => Some(Self::MintCloseAuthority),
            7 => Some(Self::ImmutableOwner),
            9 => Some(Self::NonTransferable),
            12 => Some(Self::PermanentDelegate),
            13 => Some(Self::NonTransferableAccount),
            _ => None,
        }
    }

    fn fits(self, layout: ExtensionLayout, len: u16) -> bool {
        // The mint guards cover both mint extension authorities. The other extensions hold no data.
        match self {
            Self::MintCloseAuthority | Self::PermanentDelegate => matches!((layout, len), (ExtensionLayout::Mint, 32)),
            Self::NonTransferable => matches!((layout, len), (ExtensionLayout::Mint, 0)),
            Self::ImmutableOwner | Self::NonTransferableAccount => matches!((layout, len), (ExtensionLayout::Token, 0)),
        }
    }
}

fn extensions_supported(account: &GuardedAccount<'_>, layout: ExtensionLayout) -> bool {
    if account.owner != TOKEN_2022_PROGRAM || account.data.len() <= TOKEN_ACCOUNT_LEN {
        return true;
    }

    let Some((_, mut extensions)) = account.data.get(TOKEN_ACCOUNT_LEN..).and_then(|bytes| bytes.split_first()) else {
        return false;
    };

    while let Some(([tag_low, tag_high, len_low, len_high], value)) = extensions.split_first_chunk::<4>() {
        let tag = u16::from_le_bytes([*tag_low, *tag_high]);

        if tag == 0 {
            break;
        }

        let len = u16::from_le_bytes([*len_low, *len_high]);

        if !CoveredExtension::parse(tag).is_some_and(|extension| extension.fits(layout, len)) {
            return false;
        }

        let Some((_, remaining)) = value.split_at_checked(usize::from(len)) else {
            return false;
        };

        extensions = remaining;
    }

    extensions.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_engine::token::{ACCOUNT_TYPE_ACCOUNT, ACCOUNT_TYPE_MINT};

    fn native(owner: Address, data: &[u8]) -> bool {
        native_supported(&GuardedAccount { address: Address([7; 32]), owner, lamports: 1, data })
    }

    #[test]
    fn coverage_checks_the_account_before_and_after_the_span() {
        let address = Address([7; 32]);
        let unknown = GuardedAccount { address, owner: Address([4; 32]), lamports: 1, data: &[5] };
        let empty = GuardedAccount { address, owner: Address::default(), lamports: 0, data: &[] };
        let before = [empty];
        let payer = Address([8; 32]);
        let inputs = crate::guards::GuardInputs {
            conditions: Vec::new(),
            remote: true,
            accounts: &before,
            named_atas: Vec::new(),
            payers: sdp_intents_engine::Payers { fee: &payer, rent: &payer },
            rent_cap: 0,
            signers: &[],
            kinds: Vec::new(),
        };

        assert!(matches!(CoverageGuard::for_remote(&unknown, &[]), Err(GuardError::UnsupportedAccount)));

        let bytes = crate::Snapshot::of(&inputs.guards().unwrap(), &before).unwrap().encode().unwrap();
        let snapshot = crate::SnapshotView::parse(&bytes).unwrap();

        assert_eq!(snapshot.holds(&[empty]), Ok(()));
        assert_eq!(snapshot.holds(&[unknown]), Err(GuardError::Violated));
    }

    #[test]
    fn unknown_owners_and_token_extensions_lack_remote_coverage() {
        assert!(!native(Address([4; 32]), &[1]));
        let extension = |kind, tag, len| [[0; TOKEN_ACCOUNT_LEN].as_slice(), &[kind, tag, 0, len, 0]].concat();

        assert!(native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 7, 0)));
        assert!(native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 9, 0)));
        assert!(!native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 29, 0)));
        assert!(!native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 29, 0)));
        assert!(!native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 12, 32)));
        assert!(!native(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 9, 0)));
    }
}
