//! What a remote build may write. `begin_intent` cannot rebuild a remote recipe's instructions,
//! so each writable account of a kind that the guards read must keep that kind's layout after the
//! span. An account of a kind that no guard reads stays unguarded: the endpoint can change it
//! within what the invoked programs allow (`DESIGN.md`, 4.16).

use alloc::vec::Vec;

use sdp_intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_ACCOUNT_LEN};
use sdp_intents_engine::DeclaredKind;
use sdp_intents_spec::labels::{Labels, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use sdp_intents_spec::{Address, RecipeKind, REGISTRY_PROGRAM};

use crate::guards::GuardedAccount;
use crate::kinds::AccountState;
use crate::GuardError;

/// Proof that a remote endpoint built the span. [`RemoteBuild::of`] is its only constructor, so
/// only a remote recipe can make a [`CoverageGuard::Unguarded`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RemoteBuild(());

impl RemoteBuild {
    pub(crate) fn of(recipe: RecipeKind) -> Option<Self> {
        match recipe {
            RecipeKind::Remote => Some(Self(())),
            RecipeKind::Static
            | RecipeKind::Program
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Flow
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => None,
        }
    }
}

pub(crate) enum CoverageGuard {
    Native { address: Address },
    Labels { address: Address },
    Declared { address: Address, owner: Address, data_len: u16, discriminator: Vec<u8> },
    Unguarded(RemoteBuild),
}

impl CoverageGuard {
    pub(crate) fn for_remote(
        account: &GuardedAccount<'_>,
        kinds: &[DeclaredKind<'_>],
        build: RemoteBuild,
    ) -> Result<Self, GuardError> {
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

        // A declared kind that matches here has a layout that no guard can pin, so it stays refused.
        let declares = kinds.iter().any(|kind| kind.matches(&account.owner, account.data));

        match native_layout(account) {
            NativeLayout::Covered => Ok(Self::Native { address: account.address }),
            NativeLayout::UnknownKind if !declares => Ok(Self::Unguarded(build)),
            NativeLayout::UnknownKind | NativeLayout::Unreadable => Err(GuardError::UnsupportedAccount),
        }
    }
}

/// How much of an account's layout the guards read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeLayout {
    Covered,
    /// The owner is no native kind, or a Token-2022 extension is one that the guards do not read.
    UnknownKind,
    /// A native kind whose data does not parse as that kind.
    Unreadable,
}

pub(crate) fn native_supported(account: &GuardedAccount<'_>) -> bool {
    native_layout(account) == NativeLayout::Covered
}

fn native_layout(account: &GuardedAccount<'_>) -> NativeLayout {
    if labels_identity(account).is_some() {
        return NativeLayout::Covered;
    }

    match AccountState::of(account, false) {
        AccountState::Mint => extensions_layout(account, ExtensionLayout::Mint),
        AccountState::Token { .. } => {
            let readable =
                account.token().is_some_and(|token| token.delegation().is_some() && token.close_authority().is_some());

            match readable {
                true => extensions_layout(account, ExtensionLayout::Token),
                false => NativeLayout::Unreadable,
            }
        }
        AccountState::Loader => {
            let program = account.data.len() == 36 && account.data.starts_with(&[2, 0, 0, 0]);

            match account.data == [0, 0, 0, 0] || program {
                true => NativeLayout::Covered,
                false => NativeLayout::Unreadable,
            }
        }
        AccountState::Absent
        | AccountState::Wallet
        | AccountState::Nonce
        | AccountState::Stake
        | AccountState::ProgramData
        | AccountState::Buffer
        | AccountState::LookupTable
        | AccountState::Vote => NativeLayout::Covered,
        AccountState::Declared => NativeLayout::Unreadable,
        AccountState::Unknown => NativeLayout::UnknownKind,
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

fn extensions_layout(account: &GuardedAccount<'_>, layout: ExtensionLayout) -> NativeLayout {
    if account.owner != TOKEN_2022_PROGRAM || account.data.len() <= TOKEN_ACCOUNT_LEN {
        return NativeLayout::Covered;
    }

    let Some((_, mut extensions)) = account.data.get(TOKEN_ACCOUNT_LEN..).and_then(|bytes| bytes.split_first()) else {
        return NativeLayout::Unreadable;
    };

    let mut unknown = false;

    while let Some(([tag_low, tag_high, len_low, len_high], value)) = extensions.split_first_chunk::<4>() {
        let tag = u16::from_le_bytes([*tag_low, *tag_high]);

        if tag == 0 {
            break;
        }

        let len = u16::from_le_bytes([*len_low, *len_high]);

        match CoveredExtension::parse(tag) {
            Some(extension) if !extension.fits(layout, len) => return NativeLayout::Unreadable,
            Some(_) => {}
            None => unknown = true,
        }

        let Some((_, remaining)) = value.split_at_checked(usize::from(len)) else {
            return NativeLayout::Unreadable;
        };

        extensions = remaining;
    }

    match (extensions.iter().all(|byte| *byte == 0), unknown) {
        (false, _) => NativeLayout::Unreadable,
        (true, true) => NativeLayout::UnknownKind,
        (true, false) => NativeLayout::Covered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guards::GuardInputs;
    use crate::{Snapshot, SnapshotView};
    use sdp_intents_engine::token::{ACCOUNT_TYPE_ACCOUNT, ACCOUNT_TYPE_MINT, TOKEN_PROGRAM};
    use sdp_intents_engine::Payers;

    const ADDRESS: Address = Address([7; 32]);
    const PAYER: Address = Address([8; 32]);
    const POOL_PROGRAM: Address = Address([4; 32]);

    fn layout(owner: Address, data: &[u8]) -> NativeLayout {
        native_layout(&GuardedAccount { address: ADDRESS, owner, lamports: 1, data })
    }

    fn remote() -> RemoteBuild {
        RemoteBuild::of(RecipeKind::Remote).unwrap()
    }

    /// The snapshot of a remote span that writes the accounts of `before`, evaluated on `after`.
    fn remote_holds(before: &[GuardedAccount<'_>], after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let inputs = GuardInputs {
            conditions: Vec::new(),
            owners: Vec::new(),
            remote: Some(remote()),
            accounts: before,
            named_atas: Vec::new(),
            payers: Payers { fee: &PAYER, rent: &PAYER },
            rent_cap: 0,
            signers: &[],
            kinds: Vec::new(),
        };
        let bytes = Snapshot::of(&inputs.guards()?, before)?.encode()?;

        SnapshotView::parse(&bytes)?.holds(after)
    }

    #[test]
    fn only_a_remote_recipe_proves_a_remote_build() {
        let proved: Vec<RecipeKind> = (0..=u8::MAX)
            .filter_map(|code| RecipeKind::try_from(code).ok())
            .filter(|kind| RemoteBuild::of(*kind).is_some())
            .collect();

        assert_eq!(proved, [RecipeKind::Remote]);
    }

    #[test]
    fn a_remote_span_changes_an_account_of_an_unknown_kind_unguarded() {
        let pool = GuardedAccount { address: ADDRESS, owner: POOL_PROGRAM, lamports: 1, data: &[5] };
        let changed = GuardedAccount { lamports: 2, data: &[6, 7], ..pool };

        assert!(matches!(CoverageGuard::for_remote(&pool, &[], remote()), Ok(CoverageGuard::Unguarded(_))));
        assert_eq!(remote_holds(&[pool], &[changed]), Ok(()));
    }

    #[test]
    fn a_new_account_of_a_remote_span_ends_as_a_kind_that_the_guards_read() {
        let empty = GuardedAccount { address: ADDRESS, owner: Address::default(), lamports: 0, data: &[] };
        let unknown = GuardedAccount { address: ADDRESS, owner: POOL_PROGRAM, lamports: 1, data: &[5] };

        assert_eq!(remote_holds(&[empty], &[empty]), Ok(()));
        assert_eq!(remote_holds(&[empty], &[unknown]), Err(GuardError::Violated));
    }

    #[test]
    fn a_remote_span_cannot_write_a_known_kind_that_does_not_parse() {
        let bad_delegate_tag = [&[0; 72][..], &[2, 0, 0, 0], &[0; 165 - 76]].concat();
        let token = GuardedAccount { address: ADDRESS, owner: TOKEN_PROGRAM, lamports: 1, data: &bad_delegate_tag };

        assert_eq!(layout(TOKEN_PROGRAM, &bad_delegate_tag), NativeLayout::Unreadable);
        assert!(matches!(CoverageGuard::for_remote(&token, &[], remote()), Err(GuardError::UnsupportedAccount)));
    }

    #[test]
    fn unknown_owners_and_token_extensions_are_unknown_kinds() {
        let extension = |kind, tag, len| [[0; TOKEN_ACCOUNT_LEN].as_slice(), &[kind, tag, 0, len, 0]].concat();

        assert_eq!(layout(POOL_PROGRAM, &[1]), NativeLayout::UnknownKind);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 7, 0)), NativeLayout::Covered);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 9, 0)), NativeLayout::Covered);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 29, 0)), NativeLayout::UnknownKind);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 29, 0)), NativeLayout::UnknownKind);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_MINT, 12, 32)), NativeLayout::Unreadable);
        assert_eq!(layout(TOKEN_2022_PROGRAM, &extension(ACCOUNT_TYPE_ACCOUNT, 9, 0)), NativeLayout::Unreadable);
    }
}
