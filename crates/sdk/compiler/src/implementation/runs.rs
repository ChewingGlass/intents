//! How the implementation runs: through `execute`, or directly through `check_direct`. A direct
//! implementation cannot name `{payers.fee}`, because `check_direct` has only the authority to pay.
//! Every recipe already refuses that reference (`scope.rs`), so this module adds no check for it.

use intents_spec::Runs;

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{Node, Sink};

/// `"runs": "direct"`. An implementation without the key runs through `execute`.
pub(super) fn read_runs(node: Option<Node<'_>>, sink: &mut Sink) -> Option<Runs> {
    let Some(node) = node else {
        return Some(Runs::Execute);
    };

    match node.str(sink)? {
        "execute" => Some(Runs::Execute),
        "direct" => Some(Runs::Direct),
        other => {
            sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    format!("`{other}` is not how an implementation runs"),
                )
                .help("an implementation runs `execute` or `direct`"),
            );

            None
        }
    }
}
