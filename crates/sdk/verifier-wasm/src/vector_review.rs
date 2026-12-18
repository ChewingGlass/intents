//! The review of a Vector wallet's text before its owner signs it. The review renders the text from
//! the prepared transaction and the signer's own account reads, with the renderer of the verifier
//! programs. Then it requires the service's text byte for byte.
//!
//! The chain gives the wallet, its key, its nonce, its scope and the clock. The request gives the
//! intent, the fee payer, the relay choice and the network. The service chooses the validity window
//! inside the wallet's lifetime and the relay fee. The text shows both, and the answer lists them.

use base64::Engine as _;
use intents_check_call::vector::{VectorPrograms, VectorWallet};
use intents_compiler::Catalog;
use intents_engine::{Payers, Recipe};
use intents_planner::{
    json::{base58, from_base58},
    render_review_call, AccountMap, LandedCall, LandedCallStep, Transaction,
};
use intents_registry_client::labels_address;
use intents_render::{bundle_text, printed_text, RelayLine, RentLine, StepText};
use intents_spec::chain::cluster::Cluster;
use intents_spec::{registry::scope::Scope, Address, Intent, Interface, REGISTRY_PROGRAM};
use intents_vector_text::{vector_message_suffix, MessageAge, MessageWindow};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview};
use crate::relay::reviewed_commitment;
use crate::request_documents::{error, match_compiled, nested_request, Documents, VersionAddresses};
use crate::review::{address, text, Review};
use crate::vector_transaction::{VectorLayout, VectorOperation};
use crate::verification::Decoded;
use crate::Input;

const CLOCK: &str = "SysvarC1ock11111111111111111111111111111111";
const SYSVAR_OWNER: &str = "Sysvar1111111111111111111111111111111111111";

pub(crate) fn review(input: &Input, decoded: &Decoded, request: &Value) -> Result<Review, String> {
    let expected = Expected::read(request)?;
    let programs = VectorPrograms::for_cluster(expected.cluster);
    let missing = input.missing([expected.wallet, sysvar(CLOCK)?]);
    if !missing.is_empty() {
        return Ok(Review::Fetch(missing));
    }

    let account = input.account(&expected.wallet).flatten().ok_or("the Vector wallet does not exist")?;
    let wallet = VectorWallet::read(programs, expected.wallet, account.owner, &account.data)?;
    if key_text(wallet.key) != expected.signer {
        return Err("the Vector wallet belongs to another signer".to_owned());
    }

    let policy = match ScopePolicy::read(input, &wallet)? {
        Ready::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
        Ready::Value(policy) => policy,
    };
    let signature_writer = match expected.relay {
        true => expected.signature_writer,
        false => Some(decoded.transaction.fee_payer),
    };
    let layout = VectorLayout { core: programs.core, wallet: &wallet, signature_writer };
    let operation = layout.read(&decoded.transaction)?;
    let review = VectorReview { input, expected, transaction: &decoded.transaction, wallet, policy, operation };

    review.run()
}

enum Ready<T> {
    Fetch(Vec<Address>),
    Value(T),
}

/// What the signer asked for. Only `service_text` comes from the service.
struct Expected<'r> {
    wallet: Address,
    signer: &'r str,
    cluster: Cluster,
    relay: bool,
    fee_payer: Option<Address>,
    /// The payer of the page, which writes the signature buffer of a relayed text.
    signature_writer: Option<Address>,
    rent_payer: Option<Address>,
    intents: Vec<&'r Value>,
    service_text: &'r str,
}

impl<'r> Expected<'r> {
    fn read(request: &'r Value) -> Result<Self, String> {
        let plan = request.get("plan").ok_or("the review has no plan")?;
        let intents: Vec<&Value> =
            plan.get("intents").and_then(Value::as_array).map_or_else(Vec::new, |list| list.iter().collect());
        if intents.is_empty() {
            return Err("the plan has no intent".to_owned());
        }

        let payer = |key: &str| match plan.pointer(&format!("/payers/{key}")) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => plan.get("payers").map(|payers| address(payers, key)).transpose(),
        };

        Ok(Self {
            wallet: address(request, "wallet")?,
            signer: text(request, "signer")?,
            cluster: Cluster::from_name(text(request, "cluster")?)
                .ok_or("the review names a cluster without a Vector build")?,
            relay: request.get("relay").and_then(Value::as_bool).ok_or("the review has no relay choice")?,
            fee_payer: payer("fee")?,
            signature_writer: request
                .get("signatureWriter")
                .filter(|value| !value.is_null())
                .map(|_| address(request, "signatureWriter"))
                .transpose()?,
            rent_payer: payer("rent")?,
            intents,
            service_text: text(request, "text")?,
        })
    }
}

/// The scope that governs the wallet: its own scope, or the scope that its own scope follows.
struct ScopePolicy {
    maximum_age: MessageAge,
}

impl ScopePolicy {
    fn read(input: &Input, wallet: &VectorWallet<'_>) -> Result<Ready<Self>, String> {
        let own = wallet.scope_address()?;
        let missing = input.missing([own]);
        if !missing.is_empty() {
            return Ok(Ready::Fetch(missing));
        }

        let follows = Scope::parse(&input.owned(&own, &REGISTRY_PROGRAM)?.data).map_err(error)?.header.follows();
        let governing = follows.unwrap_or(own);
        let missing = input.missing([governing]);
        if !missing.is_empty() {
            return Ok(Ready::Fetch(missing));
        }

        let account = input.owned(&governing, &REGISTRY_PROGRAM)?;
        let parsed = Scope::parse(&account.data).map_err(error)?;
        let maximum_age = MessageAge::try_from(parsed.header.maximum_age.get()).map_err(error)?;

        Ok(Ready::Value(Self { maximum_age }))
    }
}

struct VectorReview<'a> {
    input: &'a Input,
    expected: Expected<'a>,
    transaction: &'a Transaction,
    wallet: VectorWallet<'a>,
    policy: ScopePolicy,
    operation: VectorOperation<'a>,
}

/// A step of the transaction as the review renders it.
struct ReviewedStep {
    /// The intent's part, before its rent line and the window.
    part: String,
    rent_cap: u64,
    display: String,
    guarantees: Vec<String>,
    co_signers: Vec<Address>,
}

impl VectorReview<'_> {
    fn run(&self) -> Result<Review, String> {
        if self.expected.intents.len() != self.operation.steps.len() {
            return Err("the plan has another number of intents than the transaction has steps".to_owned());
        }

        let rent = self.rent_payer()?;
        let mut reviewed = Vec::new();
        for (intent, step) in self.expected.intents.iter().zip(&self.operation.steps) {
            match self.step(intent, step, rent)? {
                Ready::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
                Ready::Value(done) => reviewed.push(done),
            }
        }

        if let Ready::Fetch(addresses) = self.check_signers(&reviewed)? {
            return Ok(Review::Fetch(addresses));
        }

        self.finish(&reviewed)
    }

    fn step(&self, intent: &Value, step: &LandedCall<'_>, rent: Address) -> Result<Ready<ReviewedStep>, String> {
        let payers = Payers { fee: &self.transaction.fee_payer, rent: &rent };
        let documents = match self.documents(step)? {
            Ready::Fetch(addresses) => return Ok(Ready::Fetch(addresses)),
            Ready::Value(versions) => versions,
        };
        let documents = documents.documents(self.input)?;

        if let Ready::Fetch(addresses) = self.bind_request(intent, &documents, step, payers)? {
            return Ok(Ready::Fetch(addresses));
        }

        let co_signers = match self.signer_inputs(&documents, step, payers)? {
            Ready::Fetch(addresses) => return Ok(Ready::Fetch(addresses)),
            Ready::Value(co_signers) => co_signers,
        };

        self.render(step, co_signers)
    }

    /// The version accounts of the documents that `step` names, once the input holds them.
    fn documents(&self, step: &LandedCall<'_>) -> Result<Ready<VersionAddresses>, String> {
        let versions = VersionAddresses::for_intent(&Intent::parse(step.intent()).map_err(error)?)?;
        let missing = self.input.missing(versions.all());

        Ok(match missing.is_empty() {
            true => Ready::Value(versions),
            false => Ready::Fetch(missing),
        })
    }

    /// The fee payer that the request names, unless a relay pays. The system wallet pays the rent of
    /// an intent. A direct op takes its signing address as both payers.
    fn rent_payer(&self) -> Result<Address, String> {
        let fee = self.transaction.fee_payer;
        let expected = &self.expected;
        let operation = &self.operation;
        match (expected.relay, expected.fee_payer) {
            (true, None) => {}
            (true | false, Some(requested)) if requested == fee => {}
            (true | false, Some(_)) | (false, None) => {
                return Err("the transaction has another fee payer than the request".to_owned())
            }
        }

        if expected.relay != operation.relay_lamports.is_some() {
            return Err("the transaction adds or drops the relay payment".to_owned());
        }

        let wallet_pays =
            operation.rent_payer == self.wallet.addresses.system || operation.rent_payer == operation.authority;
        if !wallet_pays || expected.rent_payer.is_some_and(|requested| requested != operation.rent_payer) {
            return Err("the transaction has another rent payer than the wallet's".to_owned());
        }

        Ok(operation.rent_payer)
    }

    fn bind_request(
        &self,
        requested: &Value,
        documents: &Documents<'_>,
        call: &LandedCall<'_>,
        payers: Payers<'_>,
    ) -> Result<Ready<()>, String> {
        let intent = Intent::parse(call.intent()).map_err(error)?;
        let interface = Interface::parse(documents.interface).map_err(error)?;
        let nested = nested_request(&interface, &intent, requested)?;
        if let Some(nested) = &nested {
            let missing = self.input.missing(nested.versions.all());
            if !missing.is_empty() {
                return Ok(Ready::Fetch(missing));
            }
        }

        let catalog = documents.bind_request(Catalog::default(), &intent, requested)?;
        let catalog = match nested {
            Some(nested) => {
                nested.versions.documents(self.input)?.bind_request(catalog, &nested.intent, nested.expected)?
            }
            None => catalog,
        };
        let requested = match base_unit_request(self.input, &catalog, requested, payers)? {
            AmountReview::Fetch(addresses) => return Ok(Ready::Fetch(addresses)),
            AmountReview::Request(requested) => requested,
        };

        match_compiled(&catalog, requested, call.intent())?;

        Ok(Ready::Value(()))
    }

    /// The new accounts that the intent names as signer inputs, which sign the transaction.
    fn signer_inputs(
        &self,
        documents: &Documents<'_>,
        call: &LandedCall<'_>,
        payers: Payers<'_>,
    ) -> Result<Ready<Vec<Address>>, String> {
        let recipe =
            Recipe::parse(documents.interface, documents.implementation, call.intent(), payers).map_err(error)?;
        let co_signers = recipe
            .present_signer_inputs()
            .map_err(error)?
            .filter_map(|signer| match signer {
                Ok(address) if address == *payers.rent || address == self.operation.authority => None,
                result => Some(result.map_err(error)),
            })
            .collect::<Result<Vec<Address>, String>>()?;
        let missing = self.input.missing(co_signers.iter().copied());
        if !missing.is_empty() {
            return Ok(Ready::Fetch(missing));
        }

        Ok(Ready::Value(co_signers))
    }

    /// Only the fee payer and new accounts that the intents name as signer inputs sign the transaction.
    fn check_signers(&self, steps: &[ReviewedStep]) -> Result<Ready<()>, String> {
        let co_signers: Vec<Address> = steps.iter().flat_map(|step| step.co_signers.iter().copied()).collect();
        let actual = self.transaction.signers();
        let new_account = |address: &Address| {
            self.input.account(address).flatten().is_none_or(|account| account.lamports == 0 && account.data.is_empty())
        };
        if actual.len() != co_signers.len().saturating_add(1)
            || co_signers.iter().any(|address| !actual.contains(address) || !new_account(address))
        {
            return Err("only the fee payer and new signer inputs of the requested intents may sign".to_owned());
        }

        Ok(Ready::Value(()))
    }

    fn render(&self, call: &LandedCall<'_>, co_signers: Vec<Address>) -> Result<Ready<ReviewedStep>, String> {
        let system = self.wallet.addresses.system;
        let book = labels_address(&system, "").map_err(error)?;
        if call.book().is_some_and(|used| used != book) {
            return Err("the check uses another label book than the wallet's".to_owned());
        }

        let rendered = match render_review_call(&call.without_rent(), &self.accounts(), self.operation.authority) {
            Ok(LandedCallStep::Fetch(addresses)) => return Ok(Ready::Fetch(self.input.missing(addresses))),
            Ok(LandedCallStep::Done(rendered)) => rendered,
            Err(failure) => return Err(error(failure)),
        };

        Ok(Ready::Value(ReviewedStep {
            part: rendered.text,
            rent_cap: call.rent_cap(),
            display: rendered.display,
            guarantees: rendered.guarantees,
            co_signers,
        }))
    }

    fn accounts(&self) -> AccountMap {
        let mut accounts = AccountMap::default();
        for (address, account) in &self.input.accounts {
            accounts.insert_fetched(&[*address], vec![account.clone()]);
        }

        accounts
    }

    /// The text that the registry renders from the steps, which `Verify` must hold, with the
    /// wallet's suffix after it.
    fn finish(&self, steps: &[ReviewedStep]) -> Result<Review, String> {
        let system = self.wallet.addresses.system;
        let operation = &self.operation;
        let window =
            MessageWindow::new(operation.issued_at, operation.expires_at, self.now()?, self.policy.maximum_age)
                .map_err(|_| "the validity window is outside the wallet's message lifetime".to_owned())?;
        let label = operation.steps.first().and_then(|step| step.hinted_label(&self.accounts(), &system));
        let rent_payer = (operation.rent_payer == system)
            .then(|| label.map_or_else(|| base58(&system), |label| printed_text(&label)));
        let texts: Vec<StepText<'_>> = steps
            .iter()
            .map(|step| StepText {
                part: &step.part,
                rent: rent_payer
                    .as_deref()
                    .filter(|_| step.rent_cap > 0)
                    .map(|payer| RentLine { lamports: step.rent_cap, payer }),
            })
            .collect();
        let fee_payer = self.transaction.fee_payer;
        let relay = operation.relay_lamports.map(|fee| RelayLine { lamports: fee.get(), recipient: &fee_payer });
        let registry = bundle_text(&operation.authority, &texts, relay, &window.text()).map_err(error)?;
        if registry != operation.text {
            return Err("the Verify holds another text than the review renders".to_owned());
        }

        let text = [registry.as_str(), &vector_message_suffix(self.expected.cluster, &self.wallet.nonce)].concat();
        if text != self.expected.service_text {
            return Err("the service's text differs from the text that the review renders".to_owned());
        }

        let display = steps.iter().map(|step| step.display.as_str()).collect::<Vec<_>>().join("; ");
        let guarantees: Vec<&String> = steps.iter().flat_map(|step| &step.guarantees).collect();

        Ok(Review::Done(json!({
            "text": text,
            "display": display,
            "guarantees": guarantees,
            "systemWallet": base58(&system),
            "feePayer": base58(&fee_payer),
            "commitment": reviewed_commitment(self.transaction)?,
            "serviceChosen": {
                "issuedAt": operation.issued_at,
                "expiresAt": operation.expires_at,
                "relayLamports": operation.relay_lamports.map(|amount| amount.get().to_string()),
            },
        })))
    }

    fn now(&self) -> Result<u64, String> {
        let clock = self.input.owned(&sysvar(CLOCK)?, &sysvar(SYSVAR_OWNER)?)?;
        let timestamp =
            clock.data.get(32..).and_then(|bytes| bytes.first_chunk::<8>()).ok_or("the Clock is invalid")?;

        u64::try_from(i64::from_le_bytes(*timestamp)).map_err(|_| "the Clock time is invalid".to_owned())
    }
}

/// The owner key as the service's `signer` field writes it: Base58 for Ed25519, else Base64.
fn key_text(key: &[u8]) -> String {
    match <[u8; 32]>::try_from(key) {
        Ok(key) => base58(&Address(key)),
        Err(_) => base64::engine::general_purpose::STANDARD.encode(key),
    }
}

fn sysvar(value: &str) -> Result<Address, String> {
    from_base58(value).ok_or_else(|| format!("the sysvar address {value} is invalid"))
}
