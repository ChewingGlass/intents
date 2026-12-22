//! How the implementation runs: through `execute`, or directly through `check_direct`. A direct
//! implementation cannot name `{payers.fee}`, because `check_direct` has only the authority to pay.
//! Every recipe already refuses that reference (`scope.rs`), so this module adds no check for it.

use intents_spec::{RecipeKind, Runs};

use super::Build;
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

impl Build<'_, '_> {
    /// `check_direct` rebuilds only a static or a program recipe. A builder also needs a pin, which
    /// the registry's index holds and no document states, so `check_direct` refuses its absence.
    pub(super) fn check_direct_recipe(&mut self, recipe: RecipeKind, pointer: &str) {
        let rebuilt = matches!(recipe, RecipeKind::Static | RecipeKind::Program);

        if self.runs == Runs::Direct && !rebuilt {
            self.sink.push(
                Diagnostic::new(
                    Code::DirectRecipe,
                    &format!("{pointer}/recipe/kind"),
                    "a direct implementation needs a static recipe or a pinned builder",
                )
                .help("write a `static` recipe or a `program` recipe, or remove `runs`"),
            );
        }
    }
}
