//! The command that a display gives, as `packages/intents-command/src/model/grammar.ts` reads it.
//! The leading words are the verb. The words between typed inputs are fillers, and the words after
//! the last typed input are not part of the command. An input that the scope fills takes only its
//! own words, so the words before them stay as the tail of the command. The options are the inputs
//! that the person may set after the template by the words of their names, such as "min out".

use std::collections::HashMap;

use super::model::{referenced, Interface, Role};
use super::Tree;
use crate::diagnostic::{Code, Diagnostic};

const ARTICLES: [&str; 3] = ["the", "a", "an"];
const PREPOSITIONS: [&str; 7] = ["in", "of", "for", "to", "under", "from", "on"];
const VIA: &str = "via";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Word(String),
    Slot { intent: bool },
}

/// `unit` is the word after an integer slot that its input's name ends in, such as "bps" for
/// `shareBps`. `filled` names an input that the scope fills.
enum Piece<'t> {
    Text(&'t str),
    Slot { key: &'t str, intent: bool, unit: Option<String> },
    Dropped { filled: Option<&'t str> },
}

pub(super) struct Phrase {
    verb: Vec<String>,
    steps: Vec<Step>,
    options: Vec<Vec<String>>,
}

/// A display's lowercase words, without punctuation and articles.
fn words_in(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['(', ')', ':', ';', ',', '.'], " ")
        .split_whitespace()
        .filter(|word| !ARTICLES.contains(word))
        .map(str::to_owned)
        .collect()
}

/// "minOut" as "min out".
pub(super) fn name_words(name: &str) -> Vec<String> {
    let spaced: String =
        name.chars().flat_map(|c| [c.is_ascii_uppercase().then_some(' '), Some(c)]).flatten().collect();

    spaced
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The display as text and references, one text before, between and after the references.
pub(super) fn split(display: &str) -> Vec<(&str, Option<(&str, &str)>)> {
    let mut parts = Vec::new();
    let mut text_from = 0usize;
    let mut at = 0usize;

    while let Some(open) = display.get(at..).and_then(|rest| rest.find('{')).map(|found| found.saturating_add(at)) {
        let rest = display.get(open..).unwrap_or_default();
        let reference = rest.find('}').and_then(|close| rest.get(..=close)).and_then(|reference| {
            ["inputs", "outputs"].into_iter().find_map(|kind| Some((kind, referenced(reference, kind)?)))
        });

        at = match reference {
            Some((kind, name)) => {
                parts.push((display.get(text_from..open).unwrap_or_default(), Some((kind, name))));
                text_from = open.saturating_add(kind.len()).saturating_add(name.len()).saturating_add(3);
                text_from
            }
            None => open.saturating_add(1),
        };
    }

    parts.push((display.get(text_from..).unwrap_or_default(), None));
    parts
}

impl Phrase {
    /// The grammar of an action, or `None` when its display has no verb or a stated input has a type
    /// that nobody types.
    pub fn of(interface: &Interface<'_>, tree: &Tree<'_>) -> Option<Self> {
        if interface.inputs.iter().any(|input| input.role() == Role::Stated && !input.is_typed()) {
            return None;
        }

        let stated = pieces(interface, false);
        let pieces = if stated.iter().any(|piece| matches!(piece, Piece::Slot { .. })) {
            stated
        } else {
            pieces(interface, true)
        };
        let (lead, rest) = pieces.split_first()?;
        let verb = match (lead, rest.first()) {
            (Piece::Text(text), Some(Piece::Dropped { filled: Some(filled) })) => {
                without_filled_name(text, filled).filter(|verb| !verb.is_empty()).unwrap_or_else(|| words_in(text))
            }
            (Piece::Text(text), _) => words_in(text),
            (Piece::Slot { .. } | Piece::Dropped { .. }, _) => Vec::new(),
        };

        if verb.is_empty() {
            return None;
        }

        let named: Vec<&str> = rest
            .iter()
            .filter_map(|piece| match piece {
                Piece::Slot { key, .. } => Some(*key),
                Piece::Text(_) | Piece::Dropped { .. } => None,
            })
            .collect();

        Some(Self { verb, steps: steps(rest), options: options(interface, tree, &named) })
    }

    /// The parse skips a filler that the person leaves out, so two actions with one verb and as many
    /// slots can read one command. It prefers the reading that leaves out the fewest words of its
    /// tail, so a tail tells two commands apart.
    fn shape(&self) -> Shape {
        let slots = self.steps.iter().filter(|step| matches!(step, Step::Slot { .. })).count();
        let last_slot = self.steps.iter().rposition(|step| matches!(step, Step::Slot { .. }));
        let after_last = self.steps.iter().skip(last_slot.map_or(0, |at| at.saturating_add(1)));
        let tail = after_last.filter_map(|step| match step {
            Step::Word(word) => Some(word.as_str()),
            Step::Slot { .. } => None,
        });

        Shape { verb: self.verb.join(" "), slots, tail: tail.collect::<Vec<_>>().join(" ") }
    }
}

/// What tells two commands apart: the verb, the number of slots, and the words after the last slot.
#[derive(PartialEq, Eq, Hash)]
struct Shape {
    verb: String,
    slots: usize,
    tail: String,
}

fn pieces<'v>(interface: &Interface<'v>, with_options: bool) -> Vec<Piece<'v>> {
    let mut used: Vec<&str> = Vec::new();
    let own = !interface.in_multisig_scope();
    let parts = split(interface.display);
    let after = |index: usize| parts.get(index.saturating_add(1)).map_or("", |(text, _)| *text);

    parts
        .iter()
        .enumerate()
        .flat_map(|(index, (text, reference))| {
            let slot = reference.map(|(kind, name)| {
                let input = interface.input(name).filter(|input| kind == "inputs" && input.is_typed());
                let filled = input.is_some_and(|input| input.scope_fills() || (own && input.own_scope_fills()));
                let role = input.map(|input| input.role());
                let stated = role == Some(Role::Stated) && !filled;
                let optional = with_options && role == Some(Role::Option);

                match input {
                    Some(input) if filled => Piece::Dropped { filled: Some(input.name) },
                    Some(input) if (stated || optional) && !used.contains(&name) => {
                        used.push(name);
                        let unit = input.is_integer() && input.amount_unit().is_none();
                        let first = words_in(after(index)).into_iter().next();
                        let unit = first.filter(|word| unit && name_words(input.name).last() == Some(word));

                        Piece::Slot { key: input.name, intent: input.base() == Some("intent"), unit }
                    }
                    Some(_) | None => Piece::Dropped { filled: None },
                }
            });

            [Some(Piece::Text(text)), slot]
        })
        .flatten()
        .collect()
}

/// A filler stays only when a slot follows it, so an input that the wallet fills takes its fillers
/// with it. An input that the scope fills takes only its own words, and a slot reads its own unit
/// word. An intent slot takes the rest of the command, so it moves to the end.
fn steps(pieces: &[Piece<'_>]) -> Vec<Step> {
    let placed = pieces.iter().enumerate().flat_map(|(index, piece)| {
        let next = pieces.get(index.saturating_add(1));
        let words = |words: Vec<String>, tail: bool| words.into_iter().map(move |word| (Step::Word(word), tail));

        match (piece, next) {
            (Piece::Slot { intent, .. }, _) => vec![(Step::Slot { intent: *intent }, false)],
            (Piece::Text(text), Some(Piece::Dropped { filled: Some(filled) })) => {
                let unit = match index.checked_sub(1).and_then(|before| pieces.get(before)) {
                    Some(Piece::Slot { unit, .. }) => unit.as_deref(),
                    Some(Piece::Text(_) | Piece::Dropped { .. }) | None => None,
                };
                let mut kept = without_filled_name(text, filled).unwrap_or_default();

                if kept.first().map(String::as_str) == unit && unit.is_some() {
                    kept.remove(0);
                }

                words(kept, true).collect()
            }
            (Piece::Text(_), Some(Piece::Dropped { filled: None })) | (Piece::Dropped { .. }, _) => Vec::new(),
            (Piece::Text(text), _) => words(words_in(text), false).collect(),
        }
    });
    let placed: Vec<(Step, bool)> = placed.collect();
    let last_slot = placed.iter().rposition(|(step, _)| matches!(step, Step::Slot { .. }));
    let mut steps: Vec<Step> = placed
        .into_iter()
        .enumerate()
        .filter(|(index, (_, tail))| last_slot.is_some_and(|last| *index <= last || *tail))
        .map(|(_, (step, _))| step)
        .collect();

    if let Some(at) = steps.iter().position(|step| matches!(step, Step::Slot { intent: true })) {
        let intent = steps.remove(at);
        steps.push(intent);
    }

    steps
}

/// The words of `text` before a preposition and the name of the input `filled`, which the scope
/// fills, or `None` when `text` does not end with them.
fn without_filled_name(text: &str, filled: &str) -> Option<Vec<String>> {
    let all = words_in(text);
    let name = name_words(filled);
    let cut = all.len().checked_sub(name.len())?.checked_sub(1)?;
    let (kept, rest) = all.split_at(cut);
    let (preposition, named) = rest.split_first()?;

    (named == name.as_slice() && PREPOSITIONS.contains(&preposition.as_str())).then(|| kept.to_vec())
}

/// The words of each option: unnamed optional inputs, bounds, lookups, the unbound inputs of the
/// reads that fill an input, and `via`.
fn options(interface: &Interface<'_>, tree: &Tree<'_>, named: &[&str]) -> Vec<Vec<String>> {
    let bounds: Vec<&str> = interface.bounds().iter().map(|bound| bound.name).collect();
    let own = !interface.in_multisig_scope();
    let inputs = interface.inputs.iter().filter(|input| input.is_typed()).filter_map(|input| match input.role() {
        Role::Option if !named.contains(&input.name) => Some(input.name),
        Role::Stated if own && input.own_scope_fills() && !named.contains(&input.name) => Some(input.name),
        Role::Lookup { .. } => Some(input.name),
        Role::Read { .. } if bounds.contains(&input.name) => Some(input.name),
        Role::Option | Role::Read { .. } | Role::Acting | Role::NewKey | Role::Stated => None,
    });
    let filling: Vec<&str> = interface
        .inputs
        .iter()
        .filter_map(|input| match input.role() {
            Role::Read { read, .. } => Some(read),
            Role::Acting | Role::NewKey | Role::Lookup { .. } | Role::Option | Role::Stated => None,
        })
        .collect();
    let read_inputs = interface.reads.iter().filter(|read| filling.contains(&read.name)).flat_map(|read| {
        let reader = tree.interface(read.interface);
        let unbound = reader.into_iter().flat_map(|reader| reader.inputs.iter());

        unbound.filter(|input| input.is_typed() && !read.bound.contains(&input.name)).map(|input| input.name)
    });

    inputs.chain(read_inputs).map(name_words).chain([vec![VIA.to_owned()]]).collect()
}

/// The actions of each scope whose commands read alike, by id. A wallet can offer the actions of
/// several organizations at once, so the check spans every organization.
pub(super) struct Ambiguous<'v>(HashMap<&'v str, Vec<&'v str>>);

pub(super) fn ambiguous_verbs<'v>(tree: &Tree<'v>) -> Ambiguous<'v> {
    let mut groups: HashMap<(bool, Shape), Vec<&str>> = HashMap::new();

    for interface in tree.interfaces.values().filter(|interface| interface.is_action()) {
        if let Some(phrase) = Phrase::of(interface, tree) {
            groups.entry((interface.in_multisig_scope(), phrase.shape())).or_default().push(interface.id);
        }
    }

    let alike = groups.into_values().filter(|ids| ids.len() > 1).flat_map(|ids| {
        ids.clone().into_iter().map(move |id| (id, ids.iter().copied().filter(|other| *other != id).collect()))
    });

    Ambiguous(alike.collect())
}

impl Ambiguous<'_> {
    pub fn findings(&self, id: &str) -> Vec<Diagnostic> {
        let Some(others) = self.0.get(id) else { return Vec::new() };
        let mut others = others.clone();
        others.sort_unstable();

        let message = format!(
            "a command of this display also reads as {}, which has the same verb and as many values",
            others.join(", ")
        );
        vec![Diagnostic::new(Code::AmbiguousVerb, "/display", message).help(
            "start the display with other words: the parse skips a filler word that the person leaves out, and \
             the words after the last input are not part of the command",
        )]
    }
}

/// A filler word that also starts an option's words: a person who types it cannot tell which one
/// the command reads.
pub(super) fn filler_findings(phrase: &Phrase) -> Vec<Diagnostic> {
    let fillers = phrase.steps.iter().filter_map(|step| match step {
        Step::Word(word) => Some(word),
        Step::Slot { .. } => None,
    });
    let mut found: Vec<Diagnostic> = Vec::new();

    for filler in fillers {
        let Some(option) = phrase.options.iter().find(|option| option.first() == Some(filler)) else { continue };
        let message = format!("the filler word `{filler}` also starts the option `{}`", option.join(" "));

        if !found.iter().any(|known| known.message == message) {
            found.push(Diagnostic::new(Code::FillerCollision, "/display", message).help(format!(
                "word the display without `{filler}` between its inputs, or rename the input whose words start with it"
            )));
        }
    }

    found
}
