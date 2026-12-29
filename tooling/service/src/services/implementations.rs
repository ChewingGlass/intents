//! `implementationsFor`: the implementations of an interface, each with whether its `applies` checks
//! hold for the inputs. It reads the interface index, then the implementation indexes, then the
//! documents and the organizations in one call, then the accounts that each recipe resolves.

use crate::registry::WalletAge;
use crate::ErrorCode;
use std::cmp::Ordering;

use futures_util::future;
use serde_json::{json, Value};

use intents_chain::{CachedRpc, Freshness};
use intents_client::json::{base58, from_base58};
use intents_compiler::IdRange;
use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_planner::{explained, AccountMap};
use intents_registry_client::{IndexView, OrganizationView, REGISTRY_PROGRAM};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, RecipeKind};

use crate::describe::recipe_name;
use crate::error::ServiceError;
use crate::listing::RegistryListing;
use crate::registry::{catalog, first_finding, pick, released, Document, IndexKey, Registry, VersionChoice};
use crate::unmet::Unmet;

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
    /// The newest published version, when it is not `choice`. A client applies the stricter of the
    /// restrictions of the two.
    pub(crate) newest: Option<VersionChoice>,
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

struct Evaluated {
    id: String,
    version: String,
    recipe: RecipeKind,
    approved: bool,
    fit: Fit,
    /// The deprecation as JSON, or `null`.
    deprecation: Value,
    restrictions: Value,
    /// `{ "version", "restrictions" }` of the newest published version, or `null` when it is `version`.
    newest_restrictions: Value,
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
            .ok_or_else(|| {
                ServiceError::not_found(ErrorCode::UnknownInterface, "the registry holds no such interface")
            })?;
        let interface_view = interface.view()?;
        let interface_choice =
            VersionChoice::of(&interface_view, &pick(&interface_view, &request.interface, WalletAge::NONE)?.entry)?;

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
        let newest = newest_restrictions(self.chain, &candidates).await?;

        let evaluations =
            candidates.iter().zip(documents).zip(organizations).map(|((candidate, document), organization)| {
                let documents = Documents { interface: &interface_document, nested: &nested };
                evaluate(self.chain, &request, documents, candidate, document, organization)
            });
        let mut evaluated = future::join_all(evaluations).await.into_iter().collect::<Result<Vec<_>, _>>()?;
        let replacements: Vec<Address> =
            candidates.iter().filter_map(|candidate| candidate.deprecation?.replaced_by).collect();
        let ids = crate::resources::index_ids(self.chain, &replacements).await?;
        evaluated.iter_mut().zip(&candidates).zip(newest).for_each(|((evaluated, candidate), newest)| {
            evaluated.deprecation = crate::resources::deprecation_json(candidate.deprecation, &ids);
            evaluated.newest_restrictions = newest;
        });
        evaluated.sort_by(rank);

        Ok(json!({
            "interface": { "id": request.interface.id.to_string(), "version": interface_choice.version.to_string() },
            "implementations": listed(&evaluated),
        }))
    }
}

impl ImplementationSearch<'_> {
    /// The documents of each intent that an input states, which the intent compiles with.
    async fn nested_documents(&self, inputs: &Value) -> Result<Vec<Document>, ServiceError> {
        let references = crate::nested::references(&json!({ "inputs": inputs }), 0)?;
        let documents = Registry { chain: self.chain }.intent_documents(&references, WalletAge::NONE).await?;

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
        let newest =
            view.versions().filter(|newer| !newer.removed).last().filter(|newer| newer.version != entry.version);

        Ok(Candidate {
            address,
            approved,
            choice: VersionChoice::of(&view, &entry)?,
            deprecation: view.deprecation(),
            newest: newest.map(|newer| VersionChoice::of(&view, &newer)).transpose()?,
        })
    })
}

/// For each candidate, `{ "version", "restrictions" }` of its newest published version, or `null`
/// when that is the version it plans. One read fetches every newest document.
async fn newest_restrictions(chain: &CachedRpc, candidates: &[Candidate]) -> Result<Vec<Value>, ServiceError> {
    let newest: Vec<&VersionChoice> = candidates.iter().filter_map(|candidate| candidate.newest.as_ref()).collect();
    let addresses = newest.iter().map(|choice| choice.address()).collect::<Result<Vec<_>, _>>()?;
    let mut documents = chain.accounts(&addresses, Freshness::Published).await?.into_iter().zip(newest);

    candidates
        .iter()
        .map(|candidate| {
            let Some(_) = candidate.newest else { return Ok(Value::Null) };
            let Some((account, choice)) = documents.next() else { return Ok(Value::Null) };
            let restrictions = restrictions_of(&choice.document(account)?)?;

            Ok(json!({ "version": choice.version.to_string(), "restrictions": restrictions }))
        })
        .collect()
}

fn restrictions_of(bytes: &[u8]) -> Result<Value, ServiceError> {
    intents_compiler::implementation_restrictions(bytes)
        .map_err(|error| ServiceError::refused(ErrorCode::WrongDocument, error.to_string()))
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
            ServiceError::refused(
                ErrorCode::WrongAccount,
                format!("{} has no organization", base58(&candidate.address)),
            )
        })?;
    let implementation =
        Document { organization, kind: DocumentKind::Implementation, bytes: candidate.choice.document(document)? };
    let view = Implementation::parse(&implementation.bytes)
        .map_err(|error| ServiceError::refused(ErrorCode::WrongDocument, error.to_string()))?;
    let id = format!("{}/{}", implementation.organization, String::from_utf8_lossy(view.name().unwrap_or_default()));
    let version = candidate.choice.version.to_string();
    let recipe = view.recipe().map_err(|error| ServiceError::refused(ErrorCode::WrongDocument, error.to_string()))?;
    let restrictions = restrictions_of(&implementation.bytes)?;
    let fit = fit(chain, request, documents, &implementation, &format!("{id}@{version}")).await;

    Ok(Evaluated {
        id,
        version,
        recipe,
        approved: candidate.approved,
        fit,
        deprecation: Value::Null,
        restrictions,
        newest_restrictions: Value::Null,
    })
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
        "spec": "intents@1",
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
            checks_held: recipe.implementation().applies_checks().map_or(0, <[_]>::len),
        }),
        Err(error) => Fit::Unknown(error.message),
    }
}

/// A failed `applies` check, or inputs that the recipe cannot read.
fn failed(interface: &Document, implementation: &Document, reference: &str, error: EngineError) -> Fit {
    match Unmet::of_error(&interface.bytes, &implementation.bytes, reference, &error) {
        Some(unmet) => Fit::DoesNotApply(unmet),
        None => Fit::InvalidInputs(explained(error.into(), &implementation.bytes).to_string()),
    }
}

/// The implementations that apply first, then those not decided yet, then those with invalid
/// inputs, then those that do not apply, the closest first. Within each, a static recipe, then a
/// builder or a shielded spend, then a remote endpoint.
fn rank(left: &Evaluated, right: &Evaluated) -> Ordering {
    let fit = |evaluated: &Evaluated| match evaluated.fit {
        Fit::Applies(_) => 0,
        Fit::Unknown(_) => 1,
        Fit::InvalidInputs(_) => 2,
        Fit::DoesNotApply(_) => 3,
    };
    let recipe = |evaluated: &Evaluated| match evaluated.recipe {
        RecipeKind::Static | RecipeKind::Read => 0,
        RecipeKind::Program | RecipeKind::Shielded => 1,
        RecipeKind::Remote | RecipeKind::RemoteOutputs => 2,
        RecipeKind::RemoteTransaction => 3,
    };

    // A deprecated implementation follows the ones that replace it, so a caller that pins the first
    // one moves to the replacement.
    let deprecated = |evaluated: &Evaluated| !evaluated.deprecation.is_null();

    fit(left)
        .cmp(&fit(right))
        .then(right.checks_held().cmp(&left.checks_held()))
        .then(deprecated(left).cmp(&deprecated(right)))
        .then(recipe(left).cmp(&recipe(right)))
        .then(left.id.cmp(&right.id))
}

/// The JSON of each implementation. `closest` marks the ones that do not apply and passed the most
/// checks, among those with the same approval, so a client shows no reason of an unrelated one.
fn listed(evaluated: &[Evaluated]) -> Vec<Value> {
    let most_held = |approved: bool| {
        evaluated.iter().filter(|other| other.approved == approved).filter_map(Evaluated::checks_held).max()
    };
    let (approved, unapproved) = (most_held(true), most_held(false));

    evaluated
        .iter()
        .map(|one| {
            let most_held = if one.approved { approved } else { unapproved };

            one.json(one.checks_held().is_some() && one.checks_held() == most_held)
        })
        .collect()
}

impl Evaluated {
    /// The count of checks that hold, for an implementation that does not apply.
    fn checks_held(&self) -> Option<usize> {
        match &self.fit {
            Fit::DoesNotApply(unmet) => Some(unmet.checks_held),
            Fit::Applies(_) | Fit::InvalidInputs(_) | Fit::Unknown(_) => None,
        }
    }

    fn json(&self, closest: bool) -> Value {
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
            "restrictions": self.restrictions,
            "newestRestrictions": self.newest_restrictions,
            "status": status,
            "reason": reason,
            "closest": closest,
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

#[cfg(test)]
mod tests {
    use super::*;
    use intents_compiler::Catalog;

    const OWNER: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const ORE: &str = "oreoU2P8bN6jkk3jbaiVxYnG1dCXcYxwhwyK9jSybcp";

    macro_rules! ore {
        ($path:literal) => {
            include_str!(concat!("../../../../definitions/ore.com/compiled/", $path))
        };
    }

    /// The fit of an implementation of `miner.claim` for `mint`, on a chain that holds no account.
    fn miner_claim(name: &str, definition: &str, mint: &str) -> Evaluated {
        let mut catalog = Catalog::default().with_publisher("ore.com", Address([7; 32]));
        let document = |kind, bytes| Document { organization: "ore.com".to_owned(), kind, bytes };
        let interface = catalog.compile_interface(ore!("interfaces/miner/claim.json")).unwrap().bytes.clone();
        let interface = document(DocumentKind::Interface, interface);
        let implementation = catalog.compile_implementation(definition).unwrap().bytes.clone();
        let implementation = document(DocumentKind::Implementation, implementation);
        let intent = json!({
            "spec": "intents@1",
            "kind": "intent",
            "interface": "ore.com/miner.claim@^1",
            "implementation": format!("ore.com/{name}@^1"),
            "inputs": { "owner": OWNER, "mint": mint, "minAmount": "1" },
        });
        let intent = catalog.compile_intent(&intent.to_string()).unwrap().bytes;
        let nobody = Address::default();
        let payers = Payers { fee: &nobody, rent: &nobody };

        let error = Recipe::parse(&interface.bytes, &implementation.bytes, &intent, payers)
            .and_then(|mut recipe| {
                let mut accounts = AccountMap::default();
                while let Resolution::Missing(missing) = recipe.resolve(&accounts)? {
                    let missing: Vec<Address> = missing.addresses().copied().collect();
                    accounts.insert_fetched(&missing, vec![None; missing.len()]);
                }

                Ok(())
            })
            .unwrap_err();

        Evaluated {
            id: format!("ore.com/{name}"),
            version: "1.0.0".to_owned(),
            recipe: RecipeKind::Static,
            approved: true,
            fit: failed(&interface, &implementation, &format!("ore.com/{name}@1.0.0"), error),
            deprecation: Value::Null,
            restrictions: restrictions_of(&implementation.bytes).unwrap(),
            newest_restrictions: Value::Null,
        }
    }

    fn miner_claims(mint: &str) -> Vec<Value> {
        let mut evaluated = [
            miner_claim("ore.miner.claim.sol", ore!("implementations/ore/miner/claim/sol.json"), mint),
            miner_claim("ore.miner.claim.ore", ore!("implementations/ore/miner/claim/ore.json"), mint),
        ];
        evaluated.sort_by(rank);

        listed(&evaluated)
    }

    #[test]
    fn the_implementation_that_passes_the_most_checks_is_first_and_closest() {
        let listed = miner_claims(ORE);
        let [ore, sol] = listed.as_slice() else { panic!("{listed:?}") };

        assert_eq!(ore["id"], "ore.com/ore.miner.claim.ore");
        assert_eq!(ore["closest"], true);
        assert_eq!(ore["failed"], json!({ "input": "owner", "message": "the owner has no ORE miner" }));
        assert_eq!(sol["closest"], false);
        assert_eq!(sol["failed"], json!({ "input": "mint", "message": "the mint is not SOL" }));
    }

    /// Each candidate carries its restrictions, and the newest version's only when that is another version.
    #[test]
    fn each_candidate_states_its_restrictions() {
        let listed = miner_claims(ORE);

        assert!(listed.iter().all(|one| one["restrictions"] == "notStated" && one["newestRestrictions"].is_null()));
    }

    #[test]
    fn a_candidate_reads_stated_restrictions_from_the_bytes() {
        let mut catalog = Catalog::default().with_publisher("ore.com", Address([7; 32]));
        catalog.compile_interface(ore!("interfaces/miner/claim.json")).unwrap();
        let stated = r#""restrictions": { "prohibited": ["US"], "geographicallyRestricted": true }"#;
        let definition =
            ore!("implementations/ore/miner/claim/ore.json").replace(r#""restrictions": "notStated""#, stated);
        let bytes = catalog.compile_implementation(&definition).unwrap().bytes.clone();

        assert_eq!(
            restrictions_of(&bytes).unwrap(),
            json!({
                "prohibited": ["US"],
                "qualifiedOnly": [],
                "requiresKyc": null,
                "requiresKyb": null,
                "geographicallyRestricted": true,
                "protocolScreens": null,
            })
        );
    }

    #[test]
    fn implementations_that_fail_equally_early_are_all_closest() {
        let listed = miner_claims(OWNER);

        assert!(listed.iter().all(|one| one["closest"] == true), "{listed:?}");
    }
}
