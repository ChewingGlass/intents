//! The `restrictions` key of an implementation: `"notStated"`, or an object in the vocabulary of the
//! Earn API of the Solana Developer Platform (`DESIGN.md`, 4.22). The compiler sorts each country
//! list and drops a repeated code, so a decompile and compile gives the same bytes. The decompiler
//! writes every key of a stated object, and writes `"notStated"` for a document that states nothing.

use std::collections::BTreeSet;

use intents_spec::time::CalendarDay;
use intents_spec::{Answer, CountryCodeV1, Implementation, Restrictions, SpecError, StatedRestrictions};
use serde_json::{Map, Value};

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{Node, Object, Sink};

pub(crate) const NOT_STATED: &str = "notStated";

const PROHIBITED: &str = "prohibited";
const QUALIFIED_ONLY: &str = "qualifiedOnly";
const TERMS_URL: &str = "termsUrl";
const REVIEWED_AT: &str = "reviewedAt";

/// The JSON key of each flag, in the order that the decompiler writes them.
const FLAG_KEYS: [&str; 4] = ["requiresKyc", "requiresKyb", "geographicallyRestricted", "protocolScreens"];

/// The four answers of a stated object, in the order of [`FLAG_KEYS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flags {
    pub requires_kyc: Answer,
    pub requires_kyb: Answer,
    pub geographically_restricted: Answer,
    pub protocol_screens: Answer,
}

impl Flags {
    fn in_key_order(self) -> [Answer; 4] {
        [self.requires_kyc, self.requires_kyb, self.geographically_restricted, self.protocol_screens]
    }

    fn from_key_order([requires_kyc, requires_kyb, geographically_restricted, protocol_screens]: [Answer; 4]) -> Self {
        Self { requires_kyc, requires_kyb, geographically_restricted, protocol_screens }
    }
}

/// What a stated object holds, with each country list sorted and each code once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stated {
    pub prohibited: BTreeSet<CountryCodeV1>,
    pub qualified_only: BTreeSet<CountryCodeV1>,
    pub flags: Flags,
    pub terms_url: Option<String>,
    pub reviewed_at: Option<CalendarDay>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Draft {
    NotStated,
    Stated(Stated),
}

/// The countries and the answers that the `use` form of a program file adds to a named set. An
/// absent answer keeps the answer of the set.
pub(crate) struct Additions {
    pub prohibited: BTreeSet<CountryCodeV1>,
    pub qualified_only: BTreeSet<CountryCodeV1>,
    pub flags: [Option<Answer>; 4],
}

/// How restrictive an answer is. Unknown can be yes, so it is more restrictive than no.
fn strictness(answer: Answer) -> u8 {
    match answer {
        Answer::No => 0,
        Answer::Unknown => 1,
        Answer::Yes => 2,
    }
}

impl Stated {
    /// The set with `additions`, or the key of the first answer that would make the set less
    /// restrictive.
    pub(crate) fn with(mut self, additions: Additions) -> Result<Self, &'static str> {
        let base = self.flags.in_key_order();
        let mut merged = base;

        for ((slot, added), key) in merged.iter_mut().zip(additions.flags).zip(FLAG_KEYS) {
            match added {
                Some(added) if strictness(added) < strictness(*slot) => return Err(key),
                Some(added) => *slot = added,
                None => {}
            }
        }

        self.flags = Flags::from_key_order(merged);
        self.prohibited.extend(additions.prohibited);
        self.qualified_only.extend(additions.qualified_only);

        Ok(self)
    }
}

/// `"notStated"`, or a stated object.
pub(crate) fn read_restrictions(node: &Node<'_>, sink: &mut Sink) -> Option<Draft> {
    if let Some(text) = node.value.as_str() {
        return match text == NOT_STATED {
            true => Some(Draft::NotStated),
            false => {
                let message = format!("`{text}` is not `{NOT_STATED}`");
                sink.push(
                    Diagnostic::new(Code::InvalidValue, &node.pointer, message)
                        .help("state `\"notStated\"`, or an object with the restrictions that the terms state"),
                );
                None
            }
        };
    }

    let mut object = node.object(sink)?;
    let stated = read_stated(&mut object, sink);
    object.finish(sink);

    stated.map(Draft::Stated)
}

fn read_stated(object: &mut Object<'_>, sink: &mut Sink) -> Option<Stated> {
    let prohibited = read_countries(object.field(PROHIBITED), sink);
    let qualified_only = read_countries(object.field(QUALIFIED_ONLY), sink);
    let flags = read_flags(object, sink);
    let terms_url = object.field(TERMS_URL).map(|node| read_terms_url(&node, sink));
    let reviewed_at = object.field(REVIEWED_AT).map(|node| read_day(&node, sink));

    Some(Stated {
        prohibited: prohibited?,
        qualified_only: qualified_only?,
        flags: Flags::from_key_order(flags?.map(|answer| answer.unwrap_or(Answer::Unknown))),
        terms_url: present(terms_url)?,
        reviewed_at: present(reviewed_at)?,
    })
}

/// The additions of the `use` form. It states no terms URL and no review day, because those belong
/// to the named set.
pub(crate) fn read_additions(object: &mut Object<'_>, sink: &mut Sink) -> Option<Additions> {
    let prohibited = read_countries(object.field(PROHIBITED), sink);
    let qualified_only = read_countries(object.field(QUALIFIED_ONLY), sink);
    let flags = read_flags(object, sink);

    Some(Additions { prohibited: prohibited?, qualified_only: qualified_only?, flags: flags? })
}

fn read_flags(object: &mut Object<'_>, sink: &mut Sink) -> Option<[Option<Answer>; 4]> {
    let answers = FLAG_KEYS.map(|key| object.field(key).map(|node| read_answer(&node, sink)));

    answers.into_iter().map(present).collect::<Option<Vec<_>>>()?.try_into().ok()
}

/// `Some(None)` for an absent key, `None` for a key whose value did not read.
fn present<T>(read: Option<Option<T>>) -> Option<Option<T>> {
    match read {
        None => Some(None),
        Some(value) => value.map(Some),
    }
}

fn read_answer(node: &Node<'_>, sink: &mut Sink) -> Option<Answer> {
    match node.value {
        Value::Null => Some(Answer::Unknown),
        Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) | Value::Object(_) => {
            node.bool(sink).map(|known| Answer::from(Some(known)))
        }
    }
}

/// An absent list is empty.
fn read_countries(node: Option<Node<'_>>, sink: &mut Sink) -> Option<BTreeSet<CountryCodeV1>> {
    let Some(node) = node else { return Some(BTreeSet::new()) };
    let codes: Vec<Option<CountryCodeV1>> = node.array(sink)?.iter().map(|code| read_country(code, sink)).collect();

    codes.into_iter().collect()
}

fn read_country(node: &Node<'_>, sink: &mut Sink) -> Option<CountryCodeV1> {
    let text = node.str(sink)?;
    let country = CountryCodeV1::parse(text).ok();

    if country.is_none() {
        let message = format!("`{text}` is not an ISO 3166-1 alpha-2 code");
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, message)
                .help("write the two upper-case letters of the country, such as `US`"),
        );
    }

    country
}

fn read_terms_url(node: &Node<'_>, sink: &mut Sink) -> Option<String> {
    let url = node.str(sink)?;

    if !intents_spec::is_https_url(url) {
        sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "the terms URL is not an HTTPS URL"));
        return None;
    }

    Some(url.to_owned())
}

fn read_day(node: &Node<'_>, sink: &mut Sink) -> Option<CalendarDay> {
    let text = node.str(sink)?;
    let day = CalendarDay::parse(text);

    if day.is_none() {
        let message = format!("`{text}` is not a day such as `2026-11-30`");
        sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, message));
    }

    day
}

/// The JSON that the decompiler and the program file write: `"notStated"`, or every key of a stated
/// object in one order. An absent terms URL or review day is left out.
pub(crate) fn json(draft: &Draft) -> Value {
    let Draft::Stated(stated) = draft else { return Value::from(NOT_STATED) };
    let countries = |set: &BTreeSet<CountryCodeV1>| {
        Value::Array(set.iter().filter_map(|country| country.as_str().ok()).map(Value::from).collect())
    };

    let mut object = Map::new();
    object.insert(PROHIBITED.to_owned(), countries(&stated.prohibited));
    object.insert(QUALIFIED_ONLY.to_owned(), countries(&stated.qualified_only));
    object.extend(
        FLAG_KEYS
            .iter()
            .zip(stated.flags.in_key_order())
            .map(|(key, answer)| ((*key).to_owned(), answer.known().map_or(Value::Null, Value::Bool))),
    );
    object.extend(stated.terms_url.as_ref().map(|url| (TERMS_URL.to_owned(), Value::from(url.as_str()))));
    object.extend(stated.reviewed_at.map(|day| (REVIEWED_AT.to_owned(), Value::from(day.to_string()))));

    Value::Object(object)
}

/// The `restrictions` of a published implementation, as the decompiler writes them. A client reads
/// them without the interface or the organizations that a decompile needs.
pub fn implementation_restrictions(bytes: &[u8]) -> Result<Value, SpecError> {
    of_view(&Implementation::parse(bytes)?).map(|draft| json(&draft))
}

/// The restrictions of a document, as the build reads them.
pub(crate) fn of_view(view: &Implementation<'_>) -> Result<Draft, SpecError> {
    match view.restrictions()? {
        Restrictions::NotStated => Ok(Draft::NotStated),
        Restrictions::Stated(stated) => Ok(Draft::Stated(of_stated(stated))),
    }
}

fn of_stated(stated: StatedRestrictions<'_>) -> Stated {
    Stated {
        prohibited: stated.prohibited.iter().copied().collect(),
        qualified_only: stated.qualified_only.iter().copied().collect(),
        flags: Flags {
            requires_kyc: stated.requires_kyc,
            requires_kyb: stated.requires_kyb,
            geographically_restricted: stated.geographically_restricted,
            protocol_screens: stated.protocol_screens,
        },
        terms_url: stated.terms_url.map(str::to_owned),
        reviewed_at: stated.reviewed_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: &Value) -> Result<Draft, Vec<Code>> {
        let mut sink = Sink::default();
        let draft = read_restrictions(&Node::root(value), &mut sink);

        sink.into_result(draft).map_err(|report| report.codes())
    }

    #[test]
    fn sorts_each_list_drops_a_repeat_and_writes_every_key() {
        let source = json!({ "prohibited": ["US", "CA", "US"], "geographicallyRestricted": true });
        let draft = read(&source).unwrap();

        assert_eq!(
            json(&draft),
            json!({
                "prohibited": ["CA", "US"],
                "qualifiedOnly": [],
                "requiresKyc": null,
                "requiresKyb": null,
                "geographicallyRestricted": true,
                "protocolScreens": null,
            })
        );
        assert_eq!(read(&json(&draft)), Ok(draft));
    }

    #[test]
    fn not_stated_is_a_string() {
        assert_eq!(read(&json!("notStated")), Ok(Draft::NotStated));
        assert_eq!(json(&Draft::NotStated), json!("notStated"));
        assert_eq!(read(&json!("none")), Err(vec![Code::InvalidValue]));
    }

    #[test]
    fn refuses_a_bad_code_a_lower_case_code_a_url_that_is_not_https_and_a_bad_day() {
        for source in [
            json!({ "prohibited": ["XX"] }),
            json!({ "qualifiedOnly": ["us"] }),
            json!({ "termsUrl": "http://example.com/terms" }),
            json!({ "reviewedAt": "2026-02-30" }),
        ] {
            assert_eq!(read(&source), Err(vec![Code::InvalidValue]), "{source}");
        }

        assert_eq!(read(&json!({ "basis": "provider_terms" })), Err(vec![Code::UnknownKey]));
        assert_eq!(read(&json!({ "requiresKyc": "yes" })), Err(vec![Code::WrongType]));
    }

    fn stated(source: Value) -> Stated {
        match read(&source) {
            Ok(Draft::Stated(stated)) => stated,
            other => panic!("{other:?}"),
        }
    }

    fn additions(source: Value) -> Additions {
        let mut sink = Sink::default();
        let mut object = Node::root(&source).object(&mut sink).unwrap();
        let additions = read_additions(&mut object, &mut sink);
        object.finish(&mut sink);

        sink.into_result(additions).unwrap()
    }

    #[test]
    fn additions_add_countries_and_tighten_answers() {
        let set = stated(json!({ "prohibited": ["US"], "requiresKyc": false }));
        let merged = set.with(additions(json!({ "prohibited": ["CA"], "requiresKyc": true }))).unwrap();

        assert_eq!(merged.prohibited, stated(json!({ "prohibited": ["CA", "US"] })).prohibited);
        assert_eq!(merged.flags.requires_kyc, Answer::Yes);
    }

    #[test]
    fn additions_cannot_loosen_an_answer() {
        let set = stated(json!({ "geographicallyRestricted": true, "requiresKyb": null }));

        assert_eq!(
            set.clone().with(additions(json!({ "geographicallyRestricted": false }))),
            Err("geographicallyRestricted")
        );
        assert_eq!(set.with(additions(json!({ "requiresKyb": false }))), Err("requiresKyb"));
    }
}
