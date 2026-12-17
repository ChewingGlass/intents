//! The default message: the IDL's display text, with each placeholder turned into the input that
//! binds its slot. The compile then runs the signing checks on it, as on a written message.

use super::{Entry, Slot};
use crate::diagnostic::{Code, Diagnostic, Remedy};
use crate::reader::Sink;

/// `text` with `${data.<path>}` and `${accounts.<name>}` as `{inputs.<input>}`, or `None` with a
/// finding for a placeholder that no input binds.
pub(super) fn translate(text: &str, entry: &Entry, sink: &mut Sink) -> Option<String> {
    let mut parts = text.split("${");
    let first = parts.next().unwrap_or_default().to_owned();

    parts.try_fold(first, |mut message, part| {
        let Some((placeholder, rest)) = part.split_once('}') else {
            return refuse(entry, sink, format!("the display text `{text}` has an open placeholder"));
        };

        let slot = match placeholder.split_once('.') {
            Some(("data", path)) => Some(Slot::Data(path.to_owned())),
            Some(("accounts", name)) if !name.contains('.') => Some(Slot::Account(name.to_owned())),
            _ => None,
        };
        let Some(input) = slot.as_ref().and_then(|slot| entry.bound(slot)) else {
            return refuse(entry, sink, format!("no input binds `${{{placeholder}}}` of the display text"));
        };

        message.push_str(&format!("{{inputs.{input}}}{rest}"));
        Some(message)
    })
}

fn refuse(entry: &Entry, sink: &mut Sink, message: String) -> Option<String> {
    sink.push(
        Diagnostic::new(Code::UnresolvedSlot, &entry.pointer, message)
            .remedy(Remedy::Json("bind it in \"inputs\", or write the \"message\"")),
    );

    None
}
