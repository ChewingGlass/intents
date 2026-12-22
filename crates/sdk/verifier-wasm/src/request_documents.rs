use intents_compiler::{Catalog, IdRange};
use intents_registry_client::{
    organization_address, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET,
};
use intents_spec::{
    wire::{DocumentIdV1, DocumentKind},
    Address, BaseType, Intent, Interface, REGISTRY_PROGRAM,
};
use serde_json::{json, Value};

use crate::review::text;
use crate::Input;

#[derive(Clone, Copy)]
pub(crate) struct VersionAddresses {
    pub(crate) interface: Address,
    pub(crate) implementation: Address,
}

impl VersionAddresses {
    pub(crate) fn for_intent(intent: &Intent<'_>) -> Result<Self, String> {
        let version = |kind, id| intents_engine::version_address(kind, id).ok_or("the version address is invalid");

        Ok(Self {
            interface: version(DocumentKind::Interface, intent.interface())?,
            implementation: version(DocumentKind::Implementation, intent.implementation())?,
        })
    }

    pub(crate) fn all(self) -> [Address; 2] {
        [self.interface, self.implementation]
    }

    pub(crate) fn documents<'a>(self, input: &'a Input) -> Result<Documents<'a>, String> {
        let version = |address, discriminator: &[u8]| {
            let account = input.owned(&address, &REGISTRY_PROGRAM)?;
            if !account.data.starts_with(discriminator) {
                return Err("the registry account has another document kind".to_owned());
            }

            account.data.get(VERSION_DOCUMENT_OFFSET..).ok_or_else(|| "the version has no document".to_owned())
        };

        Ok(Documents {
            interface: version(self.interface, &INTERFACE_DISCRIMINATOR)?,
            implementation: version(self.implementation, &IMPLEMENTATION_DISCRIMINATOR)?,
        })
    }
}

pub(crate) struct Documents<'a> {
    pub(crate) interface: &'a [u8],
    pub(crate) implementation: &'a [u8],
}

impl Documents<'_> {
    pub(crate) fn bind_request(
        &self,
        catalog: Catalog,
        intent: &Intent<'_>,
        request: &Value,
    ) -> Result<Catalog, String> {
        let interface = bind(intent.interface(), text(request, "interface")?)?;
        let implementation = bind(intent.implementation(), text(request, "implementation")?)?;
        let mut catalog = catalog
            .with_publisher(&interface, intent.interface().publisher)
            .with_publisher(&implementation, intent.implementation().publisher);
        catalog.insert_interface(&interface, self.interface.to_vec()).map_err(error)?;
        catalog.insert_implementation(&implementation, self.implementation.to_vec()).map_err(error)?;

        Ok(catalog)
    }
}

fn bind(id: &DocumentIdV1, reference: &str) -> Result<String, String> {
    let range = IdRange::parse(reference)?;
    let address = organization_address(&range.id.organization).map_err(error)?;
    if address != id.publisher || range.id.name_hash() != id.name_hash || !range.covers(id.version) {
        return Err(format!("the authorization names another document than {reference}"));
    }

    Ok(range.id.organization)
}

pub(crate) struct NestedRequest<'a> {
    pub(crate) expected: &'a Value,
    pub(crate) intent: Intent<'a>,
    pub(crate) versions: VersionAddresses,
}

pub(crate) fn nested_request<'a>(
    interface: &Interface<'_>,
    intent: &Intent<'a>,
    expected: &'a Value,
) -> Result<Option<NestedRequest<'a>>, String> {
    let inputs = interface.inputs().map_err(error)?;
    let input = inputs
        .iter()
        .zip(0u8..)
        .find(|(input, _)| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));
    let Some((input, index)) = input else { return Ok(None) };
    let name = std::str::from_utf8(interface.text(input.name).map_err(error)?).map_err(error)?;
    let expected =
        expected.get("inputs").and_then(|inputs| inputs.get(name)).ok_or("the request has no stated intent")?;
    let bytes = intent.input(intents_spec::Index::<intents_spec::wire::Inputs>::new(index).into()).map_err(error)?;
    let (length, document) = bytes.split_first_chunk::<4>().ok_or("the stated intent has no length")?;
    if usize::try_from(u32::from_le_bytes(*length)).ok() != Some(document.len()) {
        return Err("the stated intent length is invalid".to_owned());
    }

    let intent = Intent::parse(document).map_err(error)?;
    let versions = VersionAddresses::for_intent(&intent)?;

    Ok(Some(NestedRequest { expected, intent, versions }))
}

pub(crate) fn intent_source(expected: &Value) -> Result<Value, String> {
    let mut command = expected.as_object().cloned().ok_or("the request has no intent")?;
    command.insert("spec".to_owned(), json!("intents@1"));
    command.insert("kind".to_owned(), json!("intent"));
    command.remove("storedExecutes");

    Ok(Value::Object(command))
}

pub(crate) fn match_compiled(catalog: &Catalog, expected: Value, bytes: &[u8]) -> Result<(), String> {
    if compile_requested(catalog, expected)? != bytes {
        return Err("the transaction changes the requested intent's inputs or options".to_owned());
    }

    Ok(())
}

pub(crate) fn compile_requested(catalog: &Catalog, expected: Value) -> Result<Vec<u8>, String> {
    let mut plan = json!({ "intents": [expected] });
    intents_check_call::set_stated_signers(catalog, &mut plan)?;
    let source = intent_source(plan.pointer("/intents/0").ok_or("the request has no intent")?)?.to_string();
    let compiled = catalog.compile_intent(&source).map_err(|report| report.render("the requested command", &source))?;

    Ok(compiled.bytes)
}

pub(crate) fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}
