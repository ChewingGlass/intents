//! How the implementation runs: through `execute`, or directly through `check_direct`. A direct
//! implementation cannot name `{payers.fee}`, because `check_direct` has only the authority to pay.
//! Every recipe already refuses that reference (`scope.rs`), so this module adds no check for it.

use intents_spec::{RecipeKind, Runs};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{named, Node, Sink};

pub(crate) const RUNS: [(&str, Runs); 2] = [("execute", Runs::Execute), ("direct", Runs::Direct)];

/// `"runs": "direct"`. An implementation without the key runs through `execute`.
pub(super) fn read_runs(node: Option<Node<'_>>, sink: &mut Sink) -> Option<Runs> {
    node.map_or(Some(Runs::Execute), |node| named(&node, &RUNS, "ways to run", sink))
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
