use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::intents::progress::Progress;

#[derive(Deserialize)]
pub(crate) struct ContinueRequest {
    pub progress: Progress,
    #[serde(default, deserialize_with = "null_strings")]
    pub signatures: Vec<String>,
    pub built: Option<BuiltRequest>,
    #[serde(default)]
    pub stop: bool,
}

#[derive(Deserialize)]
pub(crate) struct BuiltRequest {
    #[serde(flatten)]
    pub answer: BuildAnswer,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum BuildAnswer {
    Instructions {
        instructions: Vec<super::wire::Instruction>,
        #[serde(default)]
        outputs: BTreeMap<String, String>,
    },
    Transaction {
        transaction: String,
        #[serde(default)]
        outputs: BTreeMap<String, String>,
    },
}

pub(crate) fn null_strings<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Option::<Vec<String>>::deserialize(deserializer).map(Option::unwrap_or_default)
}
