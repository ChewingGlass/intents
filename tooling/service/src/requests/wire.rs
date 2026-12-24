use intents_client::json::from_base58;
use intents_spec::Address;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instruction {
    pub program_address: String,
    pub accounts: Vec<AccountMeta>,
    pub data: String,
}

#[derive(Deserialize, Serialize)]
pub struct AccountMeta {
    pub address: String,
    pub role: u8,
}

/// A base58 address in a request, checked when the request parses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireAddress(pub Address);

impl<'de> Deserialize<'de> for WireAddress {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        from_base58(&text).map(Self).ok_or_else(|| serde::de::Error::custom("expected a base58 address"))
    }
}

#[cfg(test)]
mod tests {
    use intents_client::json::base58;

    use super::*;

    #[test]
    fn an_address_parses_only_from_base58_of_32_bytes() {
        let address = Address([7; 32]);
        let parse = |text: &str| serde_json::from_value::<WireAddress>(serde_json::json!(text)).ok();

        assert_eq!(parse(&base58(&address)), Some(WireAddress(address)));
        assert_eq!(parse("0OIl"), None);
        assert_eq!(parse("1111"), None);
        assert!(serde_json::from_value::<WireAddress>(serde_json::json!(7)).is_err());
    }
}
