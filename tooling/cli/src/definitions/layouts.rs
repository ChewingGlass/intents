//! What a later version of a locked head must keep to stay in its major. The version lock holds it
//! for each head, so `compile` and `lint` judge a new version without the earlier document. Each
//! entry is the first 16 hex digits of the SHA-256 of the bytes that the rule compares.
//!
//! An interface keeps the registry's rule, `intents_spec::check_minor_successor`, which `publish`
//! runs against the versions beside the new one. The registry holds no rule for an implementation,
//! so its rule is the policy of `DESIGN.md` 4.8: a changed recipe or a loosened postcondition is a
//! major.

use serde_json::Value;
use sha2::{Digest, Sha256};

use intents_spec::{CompatError, InputLayout, Interface, InterfaceLayout, Rank};

/// The layout of a head, by its kind.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Layout {
    Interface(InterfaceLock),
    Implementation(ImplementationLock),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterfaceLock {
    flags: u8,
    inputs: Vec<InputLock>,
    outputs: Vec<String>,
    measured_outputs: Vec<String>,
    post_conditions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputLock {
    entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rank: Option<RankLock>,
    optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RankLock {
    Higher,
    Lower,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImplementationLock {
    recipe: String,
    post_conditions: Vec<String>,
}

fn entries(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

fn digest(bytes: &[u8]) -> String {
    let hex = intents_client::json::hex(&Sha256::digest(bytes));

    hex.get(..16).unwrap_or(&hex).to_owned()
}

impl InterfaceLock {
    /// The layout of the compiled interface `bytes`, or `None` when they do not parse.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let layout = InterfaceLayout::of(&Interface::parse(bytes).ok()?).ok()?.map(|entry| digest(&entry));
        let rank = |rank: Option<Rank>| {
            rank.map(|rank| match rank {
                Rank::Higher => RankLock::Higher,
                Rank::Lower => RankLock::Lower,
            })
        };
        let inputs = layout.inputs.into_iter().map(|input| InputLock {
            entry: input.entry,
            rank: rank(input.rank),
            optional: input.optional,
        });

        Some(Self {
            flags: layout.flags,
            inputs: inputs.collect(),
            outputs: layout.outputs,
            measured_outputs: layout.measured_outputs,
            post_conditions: layout.post_conditions,
        })
    }

    fn layout(&self) -> InterfaceLayout<&str> {
        let rank = |rank: Option<RankLock>| {
            rank.map(|rank| match rank {
                RankLock::Higher => Rank::Higher,
                RankLock::Lower => Rank::Lower,
            })
        };
        let inputs = self.inputs.iter().map(|input| InputLayout {
            entry: input.entry.as_str(),
            rank: rank(input.rank),
            optional: input.optional,
        });

        InterfaceLayout {
            flags: self.flags,
            inputs: inputs.collect(),
            outputs: entries(&self.outputs),
            measured_outputs: entries(&self.measured_outputs),
            post_conditions: entries(&self.post_conditions),
        }
    }

    /// The registry's rule: `later` can share this head's major.
    pub fn minor_successor(&self, later: &Self) -> Result<(), CompatError> {
        self.layout().check_minor_successor(&later.layout())
    }
}

impl ImplementationLock {
    /// The layout of the implementation's snapshot `value`.
    pub fn of(value: &Value) -> Self {
        let post_conditions = value.get("postConditions").and_then(Value::as_array).into_iter().flatten();

        Self {
            recipe: digest(value.get("recipe").unwrap_or(&Value::Null).to_string().as_bytes()),
            post_conditions: post_conditions.map(|post| digest(post.to_string().as_bytes())).collect(),
        }
    }

    /// Whether `later` changes the recipe, or moves, changes or drops a postcondition of this head.
    /// It can add postconditions, which tighten it.
    pub fn needs_major(&self, later: &Self) -> bool {
        let kept = self.post_conditions.len() <= later.post_conditions.len()
            && self.post_conditions.iter().zip(&later.post_conditions).all(|(first, second)| first == second);

        self.recipe != later.recipe || !kept
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_implementation_that_adds_a_program_to_invokes_only_needs_a_major() {
        let invokes = |programs: &[&str]| json!({ "invokesOnly": programs });
        let recipe = json!({ "kind": "program" });
        let head = ImplementationLock::of(&json!({ "recipe": recipe, "postConditions": [invokes(&["A"])] }));
        let loosened = ImplementationLock::of(&json!({ "recipe": recipe, "postConditions": [invokes(&["A", "B"])] }));
        let tightened = ImplementationLock::of(&json!({
            "recipe": recipe,
            "postConditions": [invokes(&["A"]), json!({ "noOtherOutflows": { "from": "{inputs.owner}" } })],
        }));
        let rebuilt =
            ImplementationLock::of(&json!({ "recipe": { "kind": "static" }, "postConditions": [invokes(&["A"])] }));

        assert!(head.needs_major(&loosened));
        assert!(!head.needs_major(&tightened));
        assert!(head.needs_major(&rebuilt));
    }

    /// `guard.allowUnlistedTokens` 1.1.0, and the 1.2.0 that the registry refused: it dropped
    /// `maxRent` and added `wallet`, which is not optional.
    fn guard_interface(version: &str, inputs: Value, post_condition: Value) -> String {
        json!({
            "spec": "intents@1",
            "kind": "interface",
            "id": "solana.org/guard.allowUnlistedTokens",
            "version": version,
            "inputs": inputs,
            "outputs": [],
            "display": "Let every token without a spending cap leave under scope {inputs.scope}",
            "postConditions": [post_condition],
        })
        .to_string()
    }

    fn compiled_lock(text: &str) -> InterfaceLock {
        let publisher = intents_spec::Address([7; 32]);
        let mut catalog = intents_compiler::Catalog::default().with_publisher("solana.org", publisher);

        InterfaceLock::of(&catalog.compile_interface(text).unwrap().bytes).unwrap()
    }

    #[test]
    fn a_dropped_input_or_an_added_required_input_needs_a_major() {
        let authority = json!({ "name": "authority", "type": "address", "signer": true });
        let scope = json!({ "name": "scope", "type": "address" });
        let max_rent = json!({ "name": "maxRent", "type": "u64", "default": "5000000" });
        let wallet = json!({ "name": "wallet", "type": "address", "default": "{inputs.authority}" });
        let optional_wallet = json!({ "name": "wallet", "type": "address", "optional": true });
        let outflow = json!({ "outflow": {
            "from": "{inputs.authority}", "mint": "11111111111111111111111111111111", "max": "{inputs.maxRent}"
        } });
        let kept = json!({ "noOtherOutflows": { "from": "{inputs.authority}" } });

        let earlier = compiled_lock(&guard_interface("1.1.0", json!([authority, scope, max_rent]), outflow.clone()));
        let refused = compiled_lock(&guard_interface("1.2.0", json!([authority, scope, wallet]), kept));
        let added = json!([authority, scope, max_rent, optional_wallet]);
        let allowed = compiled_lock(&guard_interface("1.2.0", added, outflow));

        assert_eq!(earlier.minor_successor(&refused), Err(CompatError::Inputs));
        assert_eq!(earlier.minor_successor(&allowed), Ok(()));
    }

    #[test]
    fn a_layout_round_trips_through_the_lock() {
        let lock = ImplementationLock::of(&json!({ "recipe": {}, "postConditions": [] }));
        let text = serde_json::to_string(&Layout::Implementation(lock.clone())).unwrap();

        assert_eq!(serde_json::from_str::<Layout>(&text).unwrap(), Layout::Implementation(lock));
    }
}
