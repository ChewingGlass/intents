//! Words that find an interface besides its verb, such as `earn` for `vault.deposit`. Spec 1.8 adds
//! them. Their fixed part follows the input sources' fixed part in the extension area. Nobody signs
//! them, and no check reads them. A client's command line lists them.

use bytemuck::{Pod, Zeroable};

use super::sources::InterfaceSourcesV1;
use super::view::Interface;
use super::wire::{InterfaceExtensionV1, InterfaceLandedV1, InterfaceSuggestionsV1};
use crate::region::Region;
use crate::{PoolRefV1, SpecError, TableRefV1, GUARANTEES_MINOR};

pub const MAX_KEYWORDS: usize = 8;
pub const MAX_KEYWORD_LEN: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceKeywordsV1 {
    pub keywords: TableRefV1,
}

const _: () = assert!(core::mem::size_of::<InterfaceKeywordsV1>() == 3);

/// Why a keyword is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordError {
    TooMany,
    /// Empty, longer than [`MAX_KEYWORD_LEN`], or a character other than `a`-`z` and a space.
    BadText,
    Repeated,
    /// The interface's own verb, which finds it already.
    Verb,
}

impl core::fmt::Display for KeywordError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TooMany => "an interface has at most 8 keywords",
            Self::BadText => "a keyword is 1 to 24 lowercase letters or spaces",
            Self::Repeated => "a keyword is listed once",
            Self::Verb => "a keyword is not the interface's own verb",
        })
    }
}

/// The verb of a display: its words before the first placeholder, in lowercase, such as `send all`
/// for `Send all {inputs.mint} to {inputs.to}`.
pub fn display_verb(display: &[u8]) -> impl Iterator<Item = u8> + Clone + '_ {
    let end = display.iter().position(|byte| *byte == b'{').unwrap_or(display.len());
    let words = display.get(..end).unwrap_or_default();
    let start = words.iter().position(|byte| *byte != b' ').unwrap_or(words.len());
    let stop = words.iter().rposition(|byte| *byte != b' ').map_or(start, |last| last.saturating_add(1));

    words.get(start..stop).unwrap_or_default().iter().map(u8::to_ascii_lowercase)
}

/// Checks a list of keywords against the limits and the interface's verb.
pub fn check_keywords<'k>(
    keywords: impl Iterator<Item = &'k [u8]> + Clone,
    display: &[u8],
) -> Result<(), KeywordError> {
    if keywords.clone().count() > MAX_KEYWORDS {
        return Err(KeywordError::TooMany);
    }

    keywords.clone().enumerate().try_for_each(|(position, keyword)| {
        let text = (1..=MAX_KEYWORD_LEN).contains(&keyword.len())
            && keyword.iter().all(|byte| byte.is_ascii_lowercase() || *byte == b' ');
        let repeated = keywords.clone().skip(position.saturating_add(1)).any(|other| other == keyword);

        match () {
            () if !text => Err(KeywordError::BadText),
            () if repeated => Err(KeywordError::Repeated),
            () if display_verb(display).eq(keyword.iter().copied()) => Err(KeywordError::Verb),
            () => Ok(()),
        }
    })
}

impl<'a> Interface<'a> {
    /// The keywords' fixed part, or none before spec 1.8.
    pub fn keywords_doc(&self) -> Result<Option<&'a InterfaceKeywordsV1>, SpecError> {
        if self.spec_minor() < GUARANTEES_MINOR {
            return Ok(None);
        }

        let offset = core::mem::size_of::<InterfaceExtensionV1>()
            .saturating_add(core::mem::size_of::<InterfaceLandedV1>())
            .saturating_add(core::mem::size_of::<InterfaceSuggestionsV1>())
            .saturating_add(core::mem::size_of::<InterfaceSourcesV1>());

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    /// Each keyword's text.
    pub fn keywords(&self) -> Result<impl Iterator<Item = Result<&'a [u8], SpecError>> + Clone + '_, SpecError> {
        let entries: &'a [PoolRefV1] = match self.keywords_doc()? {
            Some(doc) => self.table(doc.keywords)?,
            None => &[],
        };

        Ok(entries.iter().map(|entry| self.text(*entry)))
    }

    pub(super) fn check_keywords(&self) -> Result<(), SpecError> {
        let keywords = self.keywords()?;
        keywords.clone().try_for_each(|keyword| keyword.map(|_| ()))?;
        let texts = keywords.map(|keyword| keyword.unwrap_or_default());

        check_keywords(texts, self.text(self.fixed().display)?).map_err(|_| SpecError::BadText)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verb_is_the_words_before_the_first_placeholder() {
        assert!(display_verb(b"Send all {inputs.mint} to {inputs.to}").eq(b"send all".iter().copied()));
        assert!(display_verb(b"Deposit {inputs.amount}").eq(b"deposit".iter().copied()));
    }

    #[test]
    fn refuses_keywords_outside_the_limits() {
        let display = b"Deposit {inputs.amount} {inputs.asset} into {inputs.vault}";
        let check = |words: &[&[u8]]| check_keywords(words.iter().copied(), display);

        assert_eq!(check(&[b"earn", b"new token"]), Ok(()));
        assert_eq!(check(&[b"Earn"]), Err(KeywordError::BadText));
        assert_eq!(check(&[b""]), Err(KeywordError::BadText));
        assert_eq!(check(&[b"earn", b"earn"]), Err(KeywordError::Repeated));
        assert_eq!(check(&[b"deposit"]), Err(KeywordError::Verb));
        assert_eq!(check(&[&b"a"[..]; 9]), Err(KeywordError::TooMany));
    }
}
