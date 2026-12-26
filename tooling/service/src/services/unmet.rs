//! Why an implementation does not apply: the `applies` check that failed, in words for a person.

use intents_engine::EngineError;
use intents_planner::failed_check;
use intents_spec::wire::AppliesChecks;
use intents_spec::{
    AddressSource, Applies, AppliesV1, Implementation, Index, InputSchema, Interface, Segment, SpecError, ValueRef,
};

use crate::describe::{applies_text, short_name, unmet_text, Names};

/// A failed `applies` check: its sentence, the input that it is about, and the implementation's
/// message for it, which a client shows on that input.
pub(crate) struct Unmet {
    pub reason: String,
    pub input: Option<String>,
    pub message: Option<String>,
    /// The count of checks that hold. The implementation with the most is the closest one.
    pub checks_held: usize,
}

impl Unmet {
    /// The check that `error` breaks, or `None` when it breaks none. The message is a sentence for a
    /// person when the implementation states none. `reference` names the implementation.
    pub fn of_error(interface: &[u8], implementation: &[u8], reference: &str, error: &EngineError) -> Option<Self> {
        let interface = Interface::parse(interface).ok()?;
        let implementation = Implementation::parse(implementation).ok()?;
        let applies = failed_check(&implementation, error)?;
        let names = Names::of_interface(&interface).ok()?.with_accounts(&implementation).ok()?;
        let checks = implementation.applies_checks().ok()?;
        let stored = checks.get(usize::from(applies))?;
        let sentence = applies_text(&implementation, stored, &names).ok()?;
        let check = stored.applies().ok()?;

        let input = subject_input(&implementation, check.subject())
            .and_then(|input| InputSchema::new(interface, implementation).name(input).ok())
            .map(|name| String::from_utf8_lossy(name).into_owned());
        let stated =
            implementation.applies_message(applies).ok()?.map(|text| String::from_utf8_lossy(text).into_owned());
        let message = stated.or_else(|| Some(unmet_text(check.kind(), input.as_deref()?, short_name(reference))));

        Some(Self {
            reason: format!("the check \"{sentence}\" does not hold"),
            input,
            message,
            checks_held: checks_held(checks, applies, &check).ok()?,
        })
    }
}

/// The engine runs the checks of inputs first, and the checks of accounts after them.
fn checks_held(checks: &[AppliesV1], failed: Index<AppliesChecks>, check: &Applies) -> Result<usize, SpecError> {
    let reads_input =
        checks.iter().map(|stored| Ok(stored.applies()?.input().is_some())).collect::<Result<Vec<_>, SpecError>>()?;
    let failed_reads_input = check.input().is_some();

    Ok(reads_input
        .iter()
        .enumerate()
        .filter(|(index, reads_input)| match failed_reads_input {
            true => **reads_input && *index < usize::from(failed),
            false => **reads_input || *index < usize::from(failed),
        })
        .count())
}

/// The input that `subject` is, or the input that an account's address derives from: the mint of a
/// token account, or the first input in the seeds of a PDA. An argument that names an earlier
/// account derives from that account's input.
fn subject_input(implementation: &Implementation<'_>, subject: ValueRef) -> Option<ValueRef> {
    let Some(account) = subject.account() else { return subject.input_ref().map(|_| subject) };
    let input = |value| subject_input(implementation, value);

    match implementation.accounts().ok()?.get(usize::from(account))?.address().ok()? {
        AddressSource::Value { value, .. } => input(value),
        AddressSource::Ata { mint, owner, .. } => [mint, owner].into_iter().find_map(input),
        AddressSource::Pda { seeds, .. } => {
            implementation.seeds_in(seeds).ok()?.iter().find_map(|seed| match seed.segment.get().ok()? {
                Segment::Reference { value, .. } => input(value),
                Segment::Literal { .. } | Segment::AccountBytes { .. } => None,
            })
        }
        AddressSource::Static { .. } | AddressSource::AccountBytes { .. } => None,
    }
}
