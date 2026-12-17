//! A read's `intent` output as JSON (`DESIGN.md`, 4.20): the stated intent's interface and
//! implementation by name and version, its inputs and options, and its interface's display. A
//! client takes it as an output intent, or shows the display as a title. A read proves nothing, so a vote
//! that takes it as an output intent still builds it and compares it with the stored instructions.
//!
//! One `getMultipleAccounts` reads the two documents and their organizations, and at most one more
//! reads the mints whose decimals the display takes.

use serde_json::Value;

use intents_chain::{CachedRpc, Freshness};
use intents_compiler::{decompile_intent, IntentDocumentBytes, Organizations};
use intents_planner::{stored_display, AccountMap, StoredDisplay};
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, Intent};

use crate::error::ServiceError;
use crate::registry::VersionChoice;

/// The display renders after at most this many reads of its mints.
const DISPLAY_ROUNDS: usize = 2;

/// The stated intent in `stated`, the document's bytes, as `{ "interface", "implementation", "inputs",
/// "options", "display" }`. `display` is null when it names an output.
pub(crate) async fn stated_intent_json(chain: &CachedRpc, stated: &[u8]) -> Result<Value, ServiceError> {
    let intent = Intent::parse(stated).map_err(ServiceError::bad_document)?;
    let interface = version_choice(DocumentKind::Interface, intent.interface());
    let implementation = version_choice(DocumentKind::Implementation, intent.implementation());
    let interface_publisher = intent.interface().publisher;
    let implementation_publisher = intent.implementation().publisher;
    let publishers = match interface_publisher == implementation_publisher {
        true => vec![interface_publisher],
        false => vec![interface_publisher, implementation_publisher],
    };

    let reads: Vec<Address> =
        [interface.address()?, implementation.address()?].into_iter().chain(publishers.clone()).collect();

    let mut accounts = chain.accounts(&reads, Freshness::Published).await?.into_iter();
    let interface = interface.document(accounts.next().flatten())?;
    let implementation = implementation.document(accounts.next().flatten())?;
    let organizations: Organizations = publishers
        .into_iter()
        .zip(accounts)
        .filter_map(|(publisher, account)| Some((publisher, crate::resources::organization_name(&account?.data)?)))
        .collect();

    let documents = IntentDocumentBytes { interface: &interface, implementation: &implementation };
    let mut json = decompile_intent(stated, documents, &organizations).map_err(ServiceError::bad_document)?;
    let display = stated_display(chain, documents, stated).await;

    if let Some(fields) = json.as_object_mut() {
        fields.insert("display".to_owned(), display.map_or(Value::Null, Value::from));
    }

    Ok(json)
}

/// The stated intent's interface display, with the decimals of its mints read in one call.
async fn stated_display(chain: &CachedRpc, documents: IntentDocumentBytes<'_>, stated: &[u8]) -> Option<String> {
    let mut accounts = AccountMap::default();

    for _ in 0..DISPLAY_ROUNDS {
        match stored_display(documents.interface, documents.implementation, stated, &accounts).ok()? {
            StoredDisplay::Rendered(display) => return Some(display),
            StoredDisplay::Fetch(mints) => {
                let fetched = chain.accounts(&mints, Freshness::Published).await.ok()?;
                accounts.insert_fetched(&mints, fetched);
            }
        }
    }

    None
}

fn version_choice(kind: DocumentKind, id: &DocumentIdV1) -> VersionChoice {
    VersionChoice { kind, organization: id.publisher, name_hash: id.name_hash, version: id.version }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use intents_compiler::Catalog;

    use super::*;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
    const ORGANIZATION: Address = Address([7; 32]);

    /// The read returns a stored intent as JSON, and a vote takes that JSON as its output intent. The
    /// output intent compiles to the bytes that the read decompiled.
    #[test]
    fn the_stated_intent_decompiles_to_the_output_intent_that_compiles_to_it() {
        let read = |path: &str| std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).unwrap();
        let mut catalog = Catalog::default().with_publisher("chewing.glass", ORGANIZATION);
        catalog.compile_interface(&read("interfaces/token/transfer")).unwrap();
        catalog.compile_implementation(&read("implementations/system/token/transfer")).unwrap();
        let transfer = json!({
            "spec": "intents@1", "kind": "intent",
            "interface": "chewing.glass/token.transfer@^1", "implementation": "chewing.glass/system.token.transfer@^1",
            "inputs": { "from": bs58::encode([3; 32]).into_string(), "to": bs58::encode([4; 32]).into_string(),
                        "mint": "11111111111111111111111111111111", "amount": "100000000", "memo": null },
        });
        let compiled = catalog.compile_intent(&transfer.to_string()).unwrap();
        let documents = IntentDocumentBytes {
            interface: &compiled.interface.bytes,
            implementation: &compiled.implementation.bytes,
        };
        let organizations = Organizations::from([(ORGANIZATION, "chewing.glass".to_owned())]);

        let mut output_intent = decompile_intent(&compiled.bytes, documents, &organizations).unwrap();
        output_intent["rentPayer"] = Value::from(bs58::encode([3; 32]).into_string());
        let recompiled = crate::nested::compile_output_intents(&catalog, &[output_intent]).unwrap();

        assert_eq!(
            recompiled.first().map(|output_intent| output_intent.intent.as_slice()),
            Some(compiled.bytes.as_slice())
        );
    }
}
