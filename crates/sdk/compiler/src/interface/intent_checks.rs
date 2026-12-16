//! What a read's `intent` output builds (`DESIGN.md`, 4.20). The output names a
//! `bytes` output of the same read that holds the hash of the instructions, and an address output
//! that pays the intent's rent: `"builds": "{outputs.instructions}", "rentPayer": "{outputs.vault}"`.

use intents_spec::wire::IntentCheckV1;
use intents_spec::{BaseType, Index, ValueType};

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{Node, Sink};
use crate::scope::Field;

use super::{Build, OutputDraft};

/// `"builds"` and `"rentPayer"` of a read's `intent` output, as JSON states them.
pub(super) struct CheckDraft<'v> {
    builds: Node<'v>,
    rent_payer: Node<'v>,
}

/// An output's check needs `rentPayer`.
pub(super) fn read_check<'v>(
    builds: Node<'v>,
    rent_payer: Option<Node<'v>>,
    sink: &mut Sink,
) -> Option<CheckDraft<'v>> {
    match rent_payer {
        Some(rent_payer) => Some(CheckDraft { builds, rent_payer }),
        None => {
            sink.push(Diagnostic::new(
                Code::MissingKey,
                &builds.pointer,
                "`builds` needs the output that is `rentPayer`",
            ));
            None
        }
    }
}

impl Build {
    /// The check of each `intent` output that states one. Only a read states a check.
    pub(super) fn intent_checks(&mut self, outputs: &[OutputDraft<'_>], read: bool) -> Vec<IntentCheckV1> {
        let fields: Vec<&Field> = outputs.iter().map(|draft| &draft.field).collect();

        outputs
            .iter()
            .zip(0u8..)
            .filter_map(|(draft, output)| {
                let check = draft.check.as_ref()?;

                if !read || draft.field.shape.value_type != scalar(BaseType::StatedIntent) {
                    let finding = "only a read's `intent` output states what it builds";
                    self.sink.push(Diagnostic::new(Code::InvalidValue, &check.builds.pointer, finding));
                    return None;
                }

                let builds = self.output_reference(&check.builds, scalar(BaseType::Bytes), &fields);
                let rent_payer = self.output_reference(&check.rent_payer, scalar(BaseType::Address), &fields);

                Some(IntentCheckV1 {
                    output: Index::new(output),
                    builds: Index::new(builds?),
                    rent_payer: Index::new(rent_payer?),
                })
            })
            .collect()
    }

    /// The index of the output that `{outputs.<name>}` names, which must be of `value_type`.
    fn output_reference(&mut self, node: &Node<'_>, value_type: ValueType, outputs: &[&Field]) -> Option<u8> {
        let text = node.str(&mut self.sink)?;
        let Some(name) = text.strip_prefix("{outputs.").and_then(|rest| rest.strip_suffix('}')) else {
            let finding = format!("`{text}` names no output");
            self.sink
                .push(Diagnostic::new(Code::BadTemplate, &node.pointer, finding).help("such as `{outputs.vault}`"));
            return None;
        };

        let position = outputs.iter().position(|output| output.name == name);
        let finding = match position.and_then(|position| Some((position, outputs.get(position)?))) {
            None => format!("no output `{name}`"),
            Some((_, output)) if output.shape.value_type != value_type => {
                format!("the output `{name}` is of another type than the check needs")
            }
            Some((position, _)) => return u8::try_from(position).ok(),
        };

        self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
        None
    }
}

fn scalar(base: BaseType) -> ValueType {
    ValueType { base, array: false }
}
