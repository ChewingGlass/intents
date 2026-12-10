use base64::Engine as _;
use sdp_intents_compiler::{decompile_interface, IdRange, Organizations};
use sdp_intents_planner::json::{base58, from_base58};
use sdp_intents_registry_client::{organization_address, INTERFACE_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET};
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind};
use sdp_intents_spec::{Address, Interface, REGISTRY_PROGRAM};
use serde_json::{json, Value};

pub(crate) fn registry_interface_json(bytes: &[u8]) -> Value {
    match registry_interface(bytes) {
        Ok(answer) => answer,
        Err(message) => json!({ "error": { "code": "registryInterface", "message": message } }),
    }
}

fn registry_interface(bytes: &[u8]) -> Result<Value, String> {
    let request: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let reference = request.get("reference").and_then(Value::as_str).ok_or("the request has no interface reference")?;
    let range = IdRange::parse(reference)?;
    if !range.exact || format!("{}@{}", range.id, range.lowest) != reference {
        return Err("the interface reference must name an exact version".to_owned());
    }

    let publisher = organization_address(&range.id.organization).map_err(|error| error.to_string())?;
    let id = range.id.document_id(publisher, range.lowest);
    let address = sdp_intents_engine::version_address(DocumentKind::Interface, &id)
        .ok_or("the interface version has no registry address")?;
    let Some(account) = request.get("account") else {
        return Ok(json!({ "address": base58(&address) }));
    };

    let organizations = organization_names(request.get("organizations"), publisher, &range.id.organization)?;
    let account = decode_account(account, address)?;
    let interface = decode_interface(&account, &id, &organizations)?;

    Ok(json!({ "interface": interface }))
}

fn organization_names(names: Option<&Value>, publisher: Address, organization: &str) -> Result<Organizations, String> {
    let Some(names) = names.and_then(Value::as_array) else {
        return Err("the request has no organization names".to_owned());
    };

    let mut organizations = names
        .iter()
        .map(|name| {
            let name = name.as_str().ok_or("an organization name is invalid")?;
            if !sdp_intents_spec::is_id_part(name.as_bytes()) {
                return Err("an organization name is invalid".to_owned());
            }

            let address = organization_address(name).map_err(|error| error.to_string())?;
            Ok((address, name.to_owned()))
        })
        .collect::<Result<Organizations, String>>()?;
    organizations.insert(publisher, organization.to_owned());

    Ok(organizations)
}

fn decode_account(account: &Value, address: Address) -> Result<Vec<u8>, String> {
    let key = |name| account.get(name).and_then(Value::as_str).and_then(from_base58);
    if key("owner") != Some(REGISTRY_PROGRAM) || key("address") != Some(address) {
        return Err("the RPC returned a different registry interface account".to_owned());
    }

    let data = account.get("data").and_then(Value::as_str).ok_or("the registry interface account has no data")?;
    base64::engine::general_purpose::STANDARD.decode(data).map_err(|error| error.to_string())
}

fn decode_interface(bytes: &[u8], id: &DocumentIdV1, organizations: &Organizations) -> Result<Value, String> {
    if !bytes.starts_with(&INTERFACE_DISCRIMINATOR) {
        return Err("the registry account has a different discriminator".to_owned());
    }

    let document = bytes.get(VERSION_DOCUMENT_OFFSET..).ok_or("the registry interface account has no document")?;
    let interface = Interface::parse(document).map_err(|error| error.to_string())?;
    if interface.id() != id {
        return Err("the registry account contains a different interface version".to_owned());
    }

    decompile_interface(document, organizations).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_compiler::Catalog;

    const INTERFACE: &str = include_str!("../../../definitions/chewing.glass/interfaces/token/transfer.json");
    const REFERENCE: &str = "chewing.glass/token.transfer@1.1.0";

    #[test]
    fn loads_the_interface_from_its_registry_account() {
        let publisher = organization_address("chewing.glass").unwrap();
        let mut catalog = Catalog::default().with_publisher("chewing.glass", publisher);
        let document = catalog.compile_interface(INTERFACE).unwrap();
        let version = Interface::parse(&document.bytes).unwrap();
        let id = version.id();
        let address = sdp_intents_engine::version_address(DocumentKind::Interface, id).unwrap();
        let reference = format!("chewing.glass/token.transfer@{}", id.version);

        let fetched = registry_interface_json(json!({ "reference": reference }).to_string().as_bytes());
        assert_eq!(fetched["address"], base58(&address));

        let bytes = [&INTERFACE_DISCRIMINATOR[..], &[0; VERSION_DOCUMENT_OFFSET - 8], &document.bytes].concat();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let mut request = json!({
            "reference": reference,
            "organizations": [],
            "account": { "address": base58(&address), "owner": base58(&REGISTRY_PROGRAM), "data": data },
        });
        let answer = registry_interface_json(request.to_string().as_bytes());
        let source: Value = serde_json::from_str(INTERFACE).unwrap();
        assert_eq!(answer["interface"]["display"], source["display"]);
        assert_eq!(answer["interface"]["version"], id.version.to_string());

        request["account"]["owner"] = json!(base58(&Address([2; 32])));
        let rejected = registry_interface_json(request.to_string().as_bytes());
        assert_eq!(rejected["error"]["code"], "registryInterface");

        request["account"]["owner"] = json!(base58(&REGISTRY_PROGRAM));
        let other = "chewing.glass/token.close@1.2.0";
        let fetched = registry_interface_json(json!({ "reference": other }).to_string().as_bytes());
        request["reference"] = json!(other);
        request["account"]["address"] = fetched["address"].clone();
        let rejected = registry_interface_json(request.to_string().as_bytes());
        assert_eq!(rejected["error"]["message"], "the registry account contains a different interface version");
    }

    #[test]
    fn refuses_a_range_or_an_account_that_does_not_exist() {
        for request in [
            json!({ "reference": "chewing.glass/token.transfer@^1" }),
            json!({ "reference": REFERENCE, "organizations": [], "account": null }),
        ] {
            let rejected = registry_interface_json(request.to_string().as_bytes());
            assert_eq!(rejected["error"]["code"], "registryInterface");
        }
    }
}
