//! The answer of a review and the fields that a review request reads.

use intents_planner::json::from_base58;
use intents_spec::Address;
use serde_json::Value;

pub(crate) enum Review {
    Fetch(Vec<Address>),
    Done(Value),
}

pub(crate) fn address(request: &Value, key: &str) -> Result<Address, String> {
    from_base58(text(request, key)?).ok_or_else(|| format!("{key} is not an address"))
}

pub(crate) fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request.get(key).and_then(Value::as_str).ok_or_else(|| format!("the review has no {key}"))
}
