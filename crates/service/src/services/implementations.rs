//! `implementationsFor`: the implementations of an interface, each with whether its `applies` checks
//! hold for the inputs. It reads the interface index, then the implementation indexes, then the
//! documents and the organizations in one call, then the accounts that each recipe resolves.

use std::cmp::Ordering;

use futures_util::future;
use serde_json::{json, Value};

use intents_chain::{CachedRpc, Freshness};
use intents_client::json::{base58, from_base58};
use intents_compiler::IdRange;
use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_planner::AccountMap;
use intents_registry_client::{IndexView, OrganizationView, REGISTRY_PROGRAM};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, Interface, RecipeKind};

use crate::describe::{applies_text, recipe_name, short_name, unmet_text, Names};
use crate::error::ServiceError;
use crate::listing::RegistryListing;
use crate::registry::{catalog, first_finding, pick, released, Document, IndexKey, Registry, VersionChoice};

/// An implementation has at most 4 `read` address levels, and the hints can need one more read.
const MAX_RESOLVE_ROUNDS: usize = 6;

struct Request {
    interface_text: String,
    interface: IdRange,
    inputs: Value,
    fee_payer: Address,
    rent_payer: Address,
    all: bool,
}

/// An implementation index and the version of it to evaluate.
pub(crate) struct Candidate {
    pub(crate) address: Address,
    pub(crate) approved: bool,
    pub(crate) choice: VersionChoice,
    pub(crate) deprecation: Option<intents_registry_client::Deprecation>,
}

/// Whether an implementation applies to the inputs. `DoesNotApply` is a failed `applies` check of the
/// implementation, and `InvalidInputs` is inputs that do not compile or that the recipe cannot read.
/// `Applies` holds the inputs with each amount in base units, as this implementation reads them.
enum Fit {
    Applies(Value),
    DoesNotApply(Unmet),
    InvalidInputs(String),
    /// A read failed, or the documents do not load.
    Unknown(String),
}

/// A failed `applies` check: its sentence, the input that it reads, and the implementation's message
/// for it, which a client shows on that input.
struct Unmet {
    reason: String,
    input: Option<String>,
    message: Option<String>,
}

struct Evaluated {
    id: String,
    version: String,
    recipe: RecipeKind,
    approved: bool,
    fit: Fit,
    /// The deprecation as JSON, or `null`.
    deprecation: Value,
}

/// A body of `{ "interface", "inputs", "payers": { "fee", "rent" }, "all" }`. `all` adds the
/// implementations that the interface does not approve.
pub(crate) struct ImplementationSearch<'a> {
    pub chain: &'a CachedRpc,
    pub listing: &'a RegistryListing,
}

impl ImplementationSearch<'_> {
    pub async fn matching(
        &self,
        interface: &str,
        body: &crate::requests::planning::MatchesRequest,
    ) -> Result<Value, ServiceError> {
        let request = Request::parse(interface, body)?;
        let interface = Registry { chain: self.chain }
            .indexes(vec![IndexKey::interface(&request.interface.id)])
            .await?
            .pop()
            .ok_or_else(|| ServiceError::not_found("unknownInterface", "the registry holds no such interface"))?;
        let interface_view = interface.view()?;
        let interface_choice = VersionChoice::of(&interface_view, &pick(&interface_view, &request.interface)?)?;

        let candidates = candidates(self.chain, self.listing, &interface.address, &interface_view, request.all).await?;
        let addresses = [interface_choice.address()?]
            .into_iter()
            .chain(candidates.iter().map(|candidate| candidate.choice.address()).collect::<Result<Vec<_>, _>>()?)
            .chain(candidates.iter().map(|candidate| candidate.choice.organization))
            .collect::<Vec<_>>();
        let mut accounts = self.chain.accounts(&addresses, Freshness::Published).await?.into_iter();

        let interface_document = Document {
            organization: request.interface.id.organization.clone(),
            kind: DocumentKind::Interface,
            bytes: interface_choice.document(accounts.next().flatten())?,
        };
        let documents: Vec<_> = accounts.by_ref().take(candidates.len()).collect();
        let organizations: Vec<_> = accounts.collect();
        let nested = self.nested_documents(&request.inputs).await?;

        let evaluations =
            candidates.iter().zip(documents).zip(organizations).map(|((candidate, document), organization)| {
                let documents = Documents { interface: &interface_document, nested: &nested };
                evaluate(self.chain, &request, documents, candidate, document, organization)
            });
        let mut evaluated = future::join_all(evaluations).await.into_iter().collect::<Result<Vec<_>, _>>()?;
        let replacements: Vec<Address> =
            candidates.iter().filter_map(|candidate| candidate.deprecation?.replaced_by).collect();
        let ids = crate::resources::index_ids(self.chain, &replacements).await?;
        evaluated.iter_mut().zip(&candidates).for_each(|(evaluated, candidate)| {
            evaluated.deprecation = crate::resources::deprecation_json(candidate.deprecation, &ids);
        });
        evaluated.sort_by(rank);

        Ok(json!({
            "interface": { "id": request.interface.id.to_string(), "version": interface_choice.version.to_string() },
            "implementations": evaluated.iter().map(Evaluated::json).collect::<Vec<_>>(),
        }))
    }
}

impl ImplementationSearch<'_> {
    /// The documents of each intent that an input states, which the intent compiles with.
    async fn nested_documents(&self, inputs: &Value) -> Result<Vec<Document>, ServiceError> {
        let references = crate::nested::references(&json!({ "inputs": inputs }), 0)?;
        let documents = Registry { chain: self.chain }.intent_documents(&references).await?;

        Ok(documents.into_iter().flat_map(|documents| [documents.interface, documents.implementation]).collect())
    }
}

/// The interface, and the documents of the intents that its inputs state.
#[derive(Clone, Copy)]
struct Documents<'d> {
    interface: &'d Document,
    nested: &'d [Document],
}

impl Request {
    fn parse(interface_text: &str, body: &crate::requests::planning::MatchesRequest) -> Result<Self, ServiceError> {
        let interface = IdRange::parse(interface_text).map_err(ServiceError::invalid_request)?;
        let payers = body.payers.as_ref();
        let fee_payer = address(payers.and_then(|payers| payers.fee.as_deref()))?.unwrap_or_default();
        let rent_payer = address(payers.and_then(|payers| payers.rent.as_deref()))?.unwrap_or(fee_payer);

        Ok(Self {
            interface_text: interface_text.to_owned(),
            interface,
            inputs: Value::Object(body.inputs.clone()),
            fee_payer,
            rent_payer,
            all: body.all,
        })
    }
}

/// The implementation indexes to evaluate, each at its highest released version. Without `all`,
/// only the versions that the interface approves. With it, every index that the registry listing
/// holds, read through the cache.
async fn candidates(
    chain: &CachedRpc,
    listing: &RegistryListing,
    interface: &Address,
    interface_view: &IndexView<'_>,
    all: bool,
) -> Result<Vec<Candidate>, ServiceError> {
    let addresses = match all {
        true => listing.get()?.indexes.clone(),
        false => interface_view.approved().to_vec(),
    };
    let accounts = chain.accounts(&addresses, Freshness::Live).await?;
    let indexes: Vec<(Address, Vec<u8>)> = addresses
        .into_iter()
        .zip(accounts)
        .filter_map(|(address, account)| {
            account.filter(|account| account.owner == REGISTRY_PROGRAM).map(|account| (address, account.data))
        })
        .collect();

    indexes.iter().filter_map(|(address, data)| candidate(interface, interface_view, *address, data, all)).collect()
}

/// The released version of the implementation index at `address`, when it implements the interface
/// and, without `all`, the interface approves it.
pub(crate) fn candidate(
    interface: &Address,
    interface_view: &IndexView<'_>,
    address: Address,
    data: &[u8],
    all: bool,
) -> Option<Result<Candidate, ServiceError>> {
    let view = IndexView::parse(data).ok()?;
    let implements = view.kind() == Ok(DocumentKind::Implementation) && view.interface() == interface;
    let entry = released(&view).filter(|_| implements && !view.paused())?;
    let approved = interface_view.approves(&address) && entry.approved;

    (all || approved).then(|| {
        Ok(Candidate { address, approved, choice: VersionChoice::of(&view, &entry)?, deprecation: view.deprecation() })
    })
}

async fn evaluate(
    chain: &CachedRpc,
    request: &Request,
    documents: Documents<'_>,
    candidate: &Candidate,
    document: Option<intents_planner::Account>,
    organization: Option<intents_planner::Account>,
) -> Result<Evaluated, ServiceError> {
    let organization = organization
        .as_ref()
        .and_then(|account| OrganizationView::parse(&account.data).ok()?.name().ok().map(str::to_owned))
        .ok_or_else(|| {
            ServiceError::refused("wrongAccount", format!("{} has no organization", base58(&candidate.address)))
        })?;
    let implementation =
        Document { organization, kind: DocumentKind::Implementation, bytes: candidate.choice.document(document)? };
    let view = Implementation::parse(&implementation.bytes)
        .map_err(|error| ServiceError::refused("wrongDocument", error.to_string()))?;
    let id = format!("{}/{}", implementation.organization, String::from_utf8_lossy(view.name().unwrap_or_default()));
    let version = candidate.choice.version.to_string();
    let recipe = view.recipe().map_err(|error| ServiceError::refused("wrongDocument", error.to_string()))?;
    let fit = fit(chain, request, documents, &implementation, &format!("{id}@{version}")).await;

    Ok(Evaluated { id, version, recipe, approved: candidate.approved, fit, deprecation: Value::Null })
}

/// Compiles the intent against the implementation, then resolves its accounts until every
/// `applies` check is decided.
async fn fit(
    chain: &CachedRpc,
    request: &Request,
    documents: Documents<'_>,
    implementation: &Document,
    reference: &str,
) -> Fit {
    let interface = documents.interface;
    let catalog = match catalog([interface, implementation].into_iter().chain(documents.nested)) {
        Ok(catalog) => catalog,
        Err(error) => return Fit::Unknown(error.message),
    };
    let intent = json!({
        "spec": "sdp-intents@2",
        "kind": "intent",
        "interface": request.interface_text,
        "implementation": reference,
        "inputs": request.inputs,
    });
    let payers = Payers { fee: &request.fee_payer, rent: &request.rent_payer };
    let converted = match crate::amounts::in_base_units(chain, &catalog, &intent, Some(payers)).await {
        Ok(intent) => intent,
        Err(error) => return Fit::InvalidInputs(error.message),
    };
    let intent = converted.to_string();
    let compiled = match catalog.compile_intent(&intent) {
        Ok(compiled) => compiled,
        Err(report) => return Fit::InvalidInputs(first_finding(&report)),
    };
    let mut recipe = match Recipe::parse(&interface.bytes, &implementation.bytes, &compiled.bytes, payers) {
        Ok(recipe) => recipe,
        Err(error) => return failed(interface, implementation, reference, error),
    };
    let mut accounts = AccountMap::default();

    for _ in 0..MAX_RESOLVE_ROUNDS {
        let missing: Vec<Address> = match recipe.resolve(&accounts) {
            Ok(Resolution::Complete) => return spendable(chain, &recipe, request, &converted).await,
            Ok(Resolution::Missing(missing)) => missing.addresses().copied().collect(),
            Err(error) => return failed(interface, implementation, reference, error),
        };

        match chain.accounts(&missing, Freshness::Live).await {
            Ok(fetched) => accounts.insert_fetched(&missing, fetched),
            Err(error) => return Fit::Unknown(error.to_string()),
        }
    }

    Fit::Unknown(format!("the recipe needs more than {MAX_RESOLVE_ROUNDS} reads"))
}

/// The inputs of an implementation that applies, unless an intent pays a destination that cannot
/// spend, which fails as a check on the input that names it.
async fn spendable(chain: &CachedRpc, recipe: &Recipe<'_>, request: &Request, converted: &Value) -> Fit {
    match crate::destinations::refusal(chain, recipe).await {
        Ok(None) => Fit::Applies(converted.get("inputs").cloned().unwrap_or(Value::Null)),
        Ok(Some(refusal)) => Fit::DoesNotApply(Unmet {
            reason: refusal.message.clone(),
            input: crate::destinations::input_named(&request.inputs, &refusal.address),
            message: Some(refusal.message),
        }),
        Err(error) => Fit::Unknown(error.message),
    }
}

/// A failed `applies` check as its sentence, with the implementation's message for it, or a
/// sentence for a person when it states none. Any other error is inputs that the recipe cannot
/// read, with its message.
fn failed(interface: &Document, implementation: &Document, reference: &str, error: EngineError) -> Fit {
    let EngineError::AppliesFailed { applies } = error else {
        return Fit::InvalidInputs(error.to_string());
    };

    let documents = Interface::parse(&interface.bytes).ok().zip(Implementation::parse(&implementation.bytes).ok());
    let unmet = documents.and_then(|(interface, implementation)| {
        let names = Names::of_interface(&interface).ok()?.with_accounts(&implementation).ok()?;
        let check = implementation.applies().ok()?.get(usize::from(applies))?;
        let sentence = applies_text(&implementation, check, &names).ok()?;
        let value = intents_spec::ValueRef::try_from(check.value).ok()?;
        let schema = intents_spec::InputSchema::new(interface, implementation);
        let input = schema.field(value).ok().map(|field| String::from_utf8_lossy(field.name).into_owned());
        let kind = intents_spec::AppliesKind::try_from(check.kind).ok()?;
        let stated =
            implementation.applies_message(applies).ok()?.map(|text| String::from_utf8_lossy(text).into_owned());
        let message = stated.or_else(|| Some(unmet_text(kind, input.as_deref()?, short_name(reference))));

        Some(Unmet { reason: format!("the check \"{sentence}\" does not hold"), input, message })
    });

    Fit::DoesNotApply(unmet.unwrap_or(Unmet { reason: error.to_string(), input: None, message: None }))
}

/// The implementations that apply first, then those not decided yet, then those with invalid
/// inputs, then those that do not apply. Within each, a static recipe, then a builder or a
/// shielded spend, then a remote endpoint.
fn rank(left: &Evaluated, right: &Evaluated) -> Ordering {
    let fit = |evaluated: &Evaluated| match evaluated.fit {
        Fit::Applies(_) => 0,
        Fit::Unknown(_) => 1,
        Fit::InvalidInputs(_) => 2,
        Fit::DoesNotApply(_) => 3,
    };
    let recipe = |evaluated: &Evaluated| match evaluated.recipe {
        RecipeKind::Static | RecipeKind::Read => 0,
        RecipeKind::Program | RecipeKind::Shielded | RecipeKind::Flow => 1,
        RecipeKind::Remote | RecipeKind::RemoteOutputs => 2,
        RecipeKind::RemoteTransaction => 3,
    };

    // A deprecated implementation follows the ones that replace it, so a caller that pins the first
    // one moves to the replacement.
    let deprecated = |evaluated: &Evaluated| !evaluated.deprecation.is_null();

    fit(left)
        .cmp(&fit(right))
        .then(deprecated(left).cmp(&deprecated(right)))
        .then(recipe(left).cmp(&recipe(right)))
        .then(left.id.cmp(&right.id))
}

impl Evaluated {
    fn json(&self) -> Value {
        let (status, reason) = match &self.fit {
            Fit::Applies(_) => ("applies", None),
            Fit::DoesNotApply(unmet) => ("doesNotApply", Some(&unmet.reason)),
            Fit::InvalidInputs(reason) => ("invalidInputs", Some(reason)),
            Fit::Unknown(reason) => ("unknown", Some(reason)),
        };
        let failed = match &self.fit {
            Fit::DoesNotApply(Unmet { input, message, .. }) => json!({ "input": input, "message": message }),
            Fit::Applies(_) | Fit::InvalidInputs(_) | Fit::Unknown(_) => Value::Null,
        };

        json!({
            "id": self.id,
            "version": self.version,
            "recipe": recipe_name(self.recipe),
            "approved": self.approved,
            "deprecation": self.deprecation,
            "status": status,
            "reason": reason,
            "failed": failed,
            "inputs": match &self.fit {
                Fit::Applies(inputs) => inputs.clone(),
                Fit::DoesNotApply(_) | Fit::InvalidInputs(_) | Fit::Unknown(_) => Value::Null,
            },
        })
    }
}

fn address(value: Option<&str>) -> Result<Option<Address>, ServiceError> {
    value
        .map(|text| from_base58(text).ok_or_else(|| ServiceError::invalid_request("a payer is not a base58 address")))
        .transpose()
}
