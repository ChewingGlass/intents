//! The region and compliance restrictions that the publisher of an implementation states, in the
//! vocabulary of the Earn API of the Solana Developer Platform (`DESIGN.md`, 4.22). They are a client
//! hint. Nothing onchain reads them, and the signed text does not hold them.
//!
//! A zero `statement` is "not stated", so a document without the hint states nothing. A stated hint
//! with every answer unknown and no country is a different value, so "not stated" never reads as
//! "no restrictions".

use bytemuck::{Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::{Checked, PodU16};
use crate::Entry;
#[cfg(not(target_os = "solana"))]
use crate::{time::CalendarDay, Implementation, SpecError};

/// The ISO 3166-1 alpha-2 codes that are officially assigned.
pub const COUNTRIES: usize = 249;

wire_code! {
    /// Whether the publisher states restrictions. Zero is not stated.
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum Statement {
        NotStated = 0,
        Stated = 1,
    }
}

wire_code! {
    /// A yes or no that can be unknown. Zero is unknown, so an unset byte claims nothing.
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum Answer {
        Unknown = 0,
        No = 1,
        Yes = 2,
    }
}

/// A day as stored, or zeros for no day.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ReviewDayV1 {
    pub year: PodU16,
    pub month: u8,
    pub day: u8,
}

/// The fixed part of the restrictions hint. The terms URL and the two country tables are beside it
/// in the document.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct RestrictionsV1 {
    pub statement: Checked<Statement, 1>,
    /// The participant must complete KYC.
    pub requires_kyc: Checked<Answer, 1>,
    /// The participating business must complete KYB.
    pub requires_kyb: Checked<Answer, 1>,
    /// The terms restrict participation by geography.
    pub geographically_restricted: Checked<Answer, 1>,
    /// The protocol refuses users that are not eligible, so the country lists are not the gate.
    pub protocol_screens: Checked<Answer, 1>,
    /// The day that the publisher last read the terms.
    pub reviewed_at: ReviewDayV1,
}

/// An ISO 3166-1 alpha-2 code in upper case, such as `US`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Pod, Zeroable, Entry)]
pub struct CountryCodeV1 {
    pub code: [u8; 2],
}

const _: () = assert!(core::mem::size_of::<ReviewDayV1>() == 4);
const _: () = assert!(core::mem::size_of::<RestrictionsV1>() == 9);
const _: () = assert!(core::mem::size_of::<CountryCodeV1>() == 2);
const _: () = assert!(core::mem::align_of::<RestrictionsV1>() == 1);
const _: () = assert!(core::mem::align_of::<CountryCodeV1>() == 1);

#[cfg(not(target_os = "solana"))]
pub use offchain::{is_https_url, Restrictions, StatedRestrictions};

#[cfg(not(target_os = "solana"))]
mod offchain {
    use super::*;

    /// The ISO 3166-1 alpha-2 codes that are officially assigned, in order.
    #[rustfmt::skip]
    const ASSIGNED: [&str; COUNTRIES] = [
        "AD", "AE", "AF", "AG", "AI", "AL", "AM", "AO", "AQ", "AR", "AS", "AT", "AU", "AW", "AX", "AZ",
        "BA", "BB", "BD", "BE", "BF", "BG", "BH", "BI", "BJ", "BL", "BM", "BN", "BO", "BQ", "BR", "BS",
        "BT", "BV", "BW", "BY", "BZ", "CA", "CC", "CD", "CF", "CG", "CH", "CI", "CK", "CL", "CM", "CN",
        "CO", "CR", "CU", "CV", "CW", "CX", "CY", "CZ", "DE", "DJ", "DK", "DM", "DO", "DZ", "EC", "EE",
        "EG", "EH", "ER", "ES", "ET", "FI", "FJ", "FK", "FM", "FO", "FR", "GA", "GB", "GD", "GE", "GF",
        "GG", "GH", "GI", "GL", "GM", "GN", "GP", "GQ", "GR", "GS", "GT", "GU", "GW", "GY", "HK", "HM",
        "HN", "HR", "HT", "HU", "ID", "IE", "IL", "IM", "IN", "IO", "IQ", "IR", "IS", "IT", "JE", "JM",
        "JO", "JP", "KE", "KG", "KH", "KI", "KM", "KN", "KP", "KR", "KW", "KY", "KZ", "LA", "LB", "LC",
        "LI", "LK", "LR", "LS", "LT", "LU", "LV", "LY", "MA", "MC", "MD", "ME", "MF", "MG", "MH", "MK",
        "ML", "MM", "MN", "MO", "MP", "MQ", "MR", "MS", "MT", "MU", "MV", "MW", "MX", "MY", "MZ", "NA",
        "NC", "NE", "NF", "NG", "NI", "NL", "NO", "NP", "NR", "NU", "NZ", "OM", "PA", "PE", "PF", "PG",
        "PH", "PK", "PL", "PM", "PN", "PR", "PS", "PT", "PW", "PY", "QA", "RE", "RO", "RS", "RU", "RW",
        "SA", "SB", "SC", "SD", "SE", "SG", "SH", "SI", "SJ", "SK", "SL", "SM", "SN", "SO", "SR", "SS",
        "ST", "SV", "SX", "SY", "SZ", "TC", "TD", "TF", "TG", "TH", "TJ", "TK", "TL", "TM", "TN", "TO",
        "TR", "TT", "TV", "TW", "TZ", "UA", "UG", "UM", "US", "UY", "UZ", "VA", "VC", "VE", "VG", "VI",
        "VN", "VU", "WF", "WS", "YE", "YT", "ZA", "ZM", "ZW",
    ];

    impl CountryCodeV1 {
        /// The code, or `BadCode` when it is not an assigned code in upper case.
        pub fn parse(text: &str) -> Result<Self, SpecError> {
            let [first, second] = *text.as_bytes() else { return Err(SpecError::BadCode) };
            let country = Self { code: [first, second] };

            country.as_str().map(|_| country)
        }

        pub fn as_str(&self) -> Result<&str, SpecError> {
            let text = core::str::from_utf8(&self.code).map_err(|_| SpecError::BadCode)?;

            match ASSIGNED.binary_search(&text) {
                Ok(_) => Ok(text),
                Err(_) => Err(SpecError::BadCode),
            }
        }
    }

    impl Answer {
        /// `Some(true)` for yes, `Some(false)` for no, and `None` when it is unknown.
        pub fn known(self) -> Option<bool> {
            match self {
                Self::Unknown => None,
                Self::No => Some(false),
                Self::Yes => Some(true),
            }
        }
    }

    impl From<Option<bool>> for Answer {
        fn from(known: Option<bool>) -> Self {
            match known {
                None => Self::Unknown,
                Some(false) => Self::No,
                Some(true) => Self::Yes,
            }
        }
    }

    impl ReviewDayV1 {
        pub fn get(&self) -> Result<Option<CalendarDay>, SpecError> {
            if *self == Self::default() {
                return Ok(None);
            }

            CalendarDay::new(self.year.get(), self.month, self.day).map(Some).ok_or(SpecError::BadCode)
        }
    }

    impl From<Option<CalendarDay>> for ReviewDayV1 {
        fn from(day: Option<CalendarDay>) -> Self {
            day.map_or_else(Self::default, |day| Self {
                year: PodU16::new(day.year()),
                month: day.month(),
                day: day.day(),
            })
        }
    }

    /// The restrictions of an implementation, decoded.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Restrictions<'a> {
        /// The publisher states nothing. A client must not read it as "no restrictions".
        NotStated,
        Stated(StatedRestrictions<'a>),
    }

    /// What a publisher states. Each country list is sorted and holds each code once.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StatedRestrictions<'a> {
        /// Where a participant may not be located, resident or organized.
        pub prohibited: &'a [CountryCodeV1],
        /// Where only qualified, professional or accredited investors may take part.
        pub qualified_only: &'a [CountryCodeV1],
        pub requires_kyc: Answer,
        pub requires_kyb: Answer,
        pub geographically_restricted: Answer,
        pub protocol_screens: Answer,
        pub terms_url: Option<&'a str>,
        pub reviewed_at: Option<CalendarDay>,
    }

    impl<'a> Implementation<'a> {
        /// The restrictions that the publisher states. `parse` checked them, so this decodes only.
        pub fn restrictions(&self) -> Result<Restrictions<'a>, SpecError> {
            let fixed = &self.fixed().restrictions;

            match fixed.statement.get()? {
                Statement::NotStated => Ok(Restrictions::NotStated),
                Statement::Stated => Ok(Restrictions::Stated(self.stated_restrictions(fixed)?)),
            }
        }

        fn stated_restrictions(&self, fixed: &RestrictionsV1) -> Result<StatedRestrictions<'a>, SpecError> {
            let url = self.text(self.fixed().restrictions_terms_url)?;
            let terms_url = match url.is_empty() {
                true => None,
                false => Some(core::str::from_utf8(url).map_err(|_| SpecError::BadText)?),
            };

            Ok(StatedRestrictions {
                prohibited: self.prohibited_countries()?,
                qualified_only: self.qualified_only_countries()?,
                requires_kyc: fixed.requires_kyc.get()?,
                requires_kyb: fixed.requires_kyb.get()?,
                geographically_restricted: fixed.geographically_restricted.get()?,
                protocol_screens: fixed.protocol_screens.get()?,
                terms_url,
                reviewed_at: fixed.reviewed_at.get()?,
            })
        }

        /// A hint that is not stated is all zeros. A stated one holds assigned codes in order, each
        /// once, and an HTTPS terms URL or none.
        pub(in crate::implementation) fn validate_restrictions(&self) -> Result<(), SpecError> {
            let stated = match self.restrictions()? {
                Restrictions::NotStated => return self.check_not_stated(),
                Restrictions::Stated(stated) => stated,
            };

            [stated.prohibited, stated.qualified_only].into_iter().try_for_each(check_country_list)?;

            match stated.terms_url {
                Some(url) if !is_https_url(url) => Err(SpecError::BadText),
                Some(_) | None => Ok(()),
            }
        }

        fn check_not_stated(&self) -> Result<(), SpecError> {
            let fixed = self.fixed();
            let empty = fixed.restrictions == RestrictionsV1::default()
                && fixed.restrictions_terms_url.is_empty()
                && self.prohibited_countries()?.is_empty()
                && self.qualified_only_countries()?.is_empty();

            match empty {
                true => Ok(()),
                false => Err(SpecError::NotCanonical),
            }
        }
    }

    /// Each code is assigned, and the list is in strict order, so it holds each code once.
    fn check_country_list(countries: &[CountryCodeV1]) -> Result<(), SpecError> {
        countries.iter().try_for_each(|country| country.as_str().map(|_| ()))?;

        match countries.windows(2).all(|pair| matches!(pair, [first, second] if first < second)) {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }

    /// `https://` and a host, in printable ASCII with no space.
    pub fn is_https_url(url: &str) -> bool {
        let printable = url.bytes().all(|byte| byte.is_ascii_graphic());
        let host = url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next());

        printable && host.is_some_and(|host| !host.is_empty())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::test_support::Fixture;

        #[test]
        fn the_assigned_codes_are_in_strict_order() {
            assert!(ASSIGNED.windows(2).all(|pair| matches!(pair, [first, second] if first < second)));
            assert!(ASSIGNED.iter().all(|code| code.bytes().all(|byte| byte.is_ascii_uppercase())));
        }

        #[test]
        fn a_country_code_is_an_assigned_code_in_upper_case() {
            assert_eq!(CountryCodeV1::parse("US").map(|country| country.code), Ok(*b"US"));

            for refused in ["us", "Us", "XX", "USA", "U", ""] {
                assert_eq!(CountryCodeV1::parse(refused), Err(SpecError::BadCode), "{refused}");
            }
        }

        #[test]
        fn a_terms_url_is_https_with_a_host() {
            assert!(is_https_url("https://example.com/terms"));

            for refused in ["http://example.com", "https://", "https:///terms", "https://exa mple.com", "ftp://x"] {
                assert!(!is_https_url(refused), "{refused}");
            }
        }

        fn countries(codes: &[&[u8; 2]]) -> alloc::vec::Vec<CountryCodeV1> {
            codes.iter().map(|code| CountryCodeV1 { code: **code }).collect()
        }

        fn stated() -> RestrictionsV1 {
            RestrictionsV1 {
                statement: Statement::Stated.into(),
                geographically_restricted: Answer::Yes.into(),
                reviewed_at: CalendarDay::parse("2026-11-30").into(),
                ..RestrictionsV1::default()
            }
        }

        /// The system transfer with `edit` applied to its restrictions.
        fn parsed(edit: impl FnOnce(&mut Fixture)) -> Result<(), SpecError> {
            let mut fixture = Fixture::system_transfer();
            edit(&mut fixture);

            Implementation::parse(&fixture.build()).map(|_| ())
        }

        #[test]
        fn a_document_without_the_hint_states_nothing() {
            let bytes = Fixture::system_transfer().build();

            assert_eq!(Implementation::parse(&bytes).and_then(|view| view.restrictions()), Ok(Restrictions::NotStated));
        }

        #[test]
        fn reads_stated_restrictions() {
            let mut fixture = Fixture::system_transfer();
            fixture.restrictions.fixed = stated();
            fixture.restrictions.terms_url = fixture.text(b"https://example.com/terms");
            fixture.restrictions.prohibited = countries(&[b"CA", b"US"]);
            fixture.restrictions.qualified_only = countries(&[b"GB"]);
            let bytes = fixture.build();

            let Ok(Restrictions::Stated(stated)) = Implementation::parse(&bytes).and_then(|view| view.restrictions())
            else {
                panic!("the restrictions are not stated");
            };

            assert_eq!(stated.prohibited, countries(&[b"CA", b"US"]).as_slice());
            assert_eq!(stated.qualified_only, countries(&[b"GB"]).as_slice());
            assert_eq!(stated.geographically_restricted.known(), Some(true));
            assert_eq!(stated.requires_kyc.known(), None);
            assert_eq!(stated.terms_url, Some("https://example.com/terms"));
            assert_eq!(stated.reviewed_at, CalendarDay::parse("2026-11-30"));
        }

        #[test]
        fn a_stated_hint_with_nothing_known_parses() {
            let only_stated = RestrictionsV1 { statement: Statement::Stated.into(), ..RestrictionsV1::default() };

            assert_eq!(parsed(|fixture| fixture.restrictions.fixed = only_stated), Ok(()));
        }

        #[test]
        fn refuses_a_code_that_is_not_assigned_or_not_upper_case() {
            for code in [b"XX", b"us"] {
                let refused = parsed(|fixture| {
                    fixture.restrictions.fixed = stated();
                    fixture.restrictions.prohibited = countries(&[code]);
                });

                assert_eq!(refused, Err(SpecError::BadCode));
            }
        }

        #[test]
        fn refuses_a_duplicate_or_a_list_out_of_order() {
            for list in [countries(&[b"US", b"US"]), countries(&[b"US", b"CA"])] {
                let refused = parsed(|fixture| {
                    fixture.restrictions.fixed = stated();
                    fixture.restrictions.qualified_only = list;
                });

                assert_eq!(refused, Err(SpecError::NotCanonical));
            }
        }

        #[test]
        fn refuses_a_terms_url_that_is_not_https() {
            let refused = parsed(|fixture| {
                fixture.restrictions.fixed = stated();
                fixture.restrictions.terms_url = fixture.text(b"http://example.com/terms");
            });

            assert_eq!(refused, Err(SpecError::BadText));
        }

        #[test]
        fn refuses_a_day_that_does_not_exist_and_an_unknown_answer() {
            let bad_day =
                RestrictionsV1 { reviewed_at: ReviewDayV1 { year: PodU16::new(2026), month: 2, day: 30 }, ..stated() };
            let bad_answer = RestrictionsV1 { requires_kyb: crate::wire::Checked::from_bytes([3]), ..stated() };

            assert_eq!(parsed(|fixture| fixture.restrictions.fixed = bad_day), Err(SpecError::BadCode));
            assert_eq!(parsed(|fixture| fixture.restrictions.fixed = bad_answer), Err(SpecError::BadCode));
        }

        #[test]
        fn refuses_content_in_a_hint_that_is_not_stated() {
            let refused = parsed(|fixture| fixture.restrictions.prohibited = countries(&[b"US"]));
            let flag_only = RestrictionsV1 { requires_kyc: Answer::Yes.into(), ..RestrictionsV1::default() };

            assert_eq!(refused, Err(SpecError::NotCanonical));
            assert_eq!(parsed(|fixture| fixture.restrictions.fixed = flag_only), Err(SpecError::NotCanonical));
        }

        /// `publish` reads the hint as opaque bytes, so a document whose hint fails `parse` still
        /// passes the checks of the registry.
        #[test]
        fn publish_does_not_read_the_hint() {
            let interface = crate::test_support::InterfaceFixture::token_transfer().build();
            let interface = crate::Interface::publishable(&interface).unwrap();
            let mut fixture = Fixture::system_transfer();
            fixture.message = fixture.text(b"transfer {i3} {i2} from {i0} to {i1} with memo {i4}");
            fixture.restrictions.prohibited = countries(&[b"us", b"us"]);
            let bytes = fixture.build();

            assert!(Implementation::parse(&bytes).is_err());
            assert_eq!(Implementation::publishable(&bytes, interface).map(|_| ()), Ok(()));
        }

        #[test]
        fn the_codes_are_pinned() {
            assert_eq!([Statement::NotStated.code(), Statement::Stated.code()], [0, 1]);
            assert_eq!([Answer::Unknown.code(), Answer::No.code(), Answer::Yes.code()], [0, 1, 2]);
        }
    }
}
