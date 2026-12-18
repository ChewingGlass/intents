//! The review of a Vector wallet's text before its owner signs it. The review renders the text from
//! the prepared transaction and the signer's own account reads, with the renderer of the verifier
//! programs. Then it requires the service's text byte for byte.
//!
//! The chain gives the wallet, its key, its nonce, its scope and the clock. The request gives the
//! intent, the fee payer, the relay choice and the network. The service chooses the validity window
//! inside the wallet's lifetime and the relay fee. The text shows both, and the answer lists them.

use base64::Engine as _;
use intents_check_call::vector::{flow_text, step_text_hash, GuardAccounts, VectorPrograms, VectorWallet};
use intents_compiler::Catalog;
use intents_engine::{Payers, Recipe};
use intents_planner::{
    json::{base58, from_base58},
    render_review_call, AccountMap, LandedCall, LandedCallStep, Transaction,
};
use intents_registry_client::{instruction_discriminator, labels_address};
use intents_spec::chain::cluster::Cluster;
use intents_spec::invocation::{document_id, VersionIds};
use intents_spec::{registry::scope::Scope, Address, Intent, Interface, REGISTRY_PROGRAM};
use intents_vector_text::{vector_message_suffix, vector_relay_message, vector_rent_block, MessageAge, MessageWindow};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview};
use crate::relay::reviewed_commitment;
use crate::request_documents::{error, match_compiled, nested_request, Documents, VersionAddresses};
use crate::review::{address, text, Review};
use crate::vector_transaction::{VectorLayout, VectorOperation, VectorStep};
use crate::verification::Decoded;
use crate::Input;

const CLOCK: &str = "SysvarC1ock11111111111111111111111111111111";
const SYSVAR_OWNER: &str = "Sysvar1111111111111111111111111111111111111";
const INTERFACE_ACCOUNT: usize = 4;
const IMPLEMENTATION_ACCOUNT: usize = 5;
const RENT_ACCOUNT: usize = 1;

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
    let layout = VectorLayout {
        core: programs.core,
        wallet: &wallet,
        scope: policy.scope,
        guard: policy.guard,
        signature_writer,
    };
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

struct ScopePolicy {
    scope: Address,
    maximum_age: MessageAge,
    guard: Option<GuardAccounts>,
}

impl ScopePolicy {
    fn read(input: &Input, wallet: &VectorWallet<'_>) -> Result<Ready<Self>, String> {
        let scope = wallet.scope_address()?;
        let missing = input.missing([scope]);
        if !missing.is_empty() {
            return Ok(Ready::Fetch(missing));
        }

        let account = input.owned(&scope, &REGISTRY_PROGRAM)?;
        let parsed = Scope::parse(&account.data).map_err(error)?;
        let maximum_age = MessageAge::try_from(parsed.header.maximum_age.get()).map_err(error)?;
        let guard = parsed
            .header
            .guards()
            .map_err(error)?
            .first()
            .map(|target| GuardAccounts::derive(*target, &scope, &wallet.addresses.system))
            .transpose()?;

        Ok(Ready::Value(Self { scope, maximum_age, guard }))
    }
}

struct VectorReview<'a> {
    input: &'a Input,
    expected: Expected<'a>,
    transaction: &'a Transaction,
    wallet: VectorWallet<'a>,
    policy: ScopePolicy,
    operation: VectorOperation,
}

/// A step of the transaction as the review renders it.
struct ReviewedStep {
    /// The step's text with its rent block and validity window, before any flow or relay wrapper.
    text: String,
    display: String,
    guarantees: Vec<String>,
    expires_at: u64,
    co_signers: Vec<Address>,
}

impl VectorReview<'_> {
    fn run(&self) -> Result<Review, String> {
        if self.expected.intents.len() != self.operation.steps.len() {
            return Err("the plan has another number of intents than the transaction has steps".to_owned());
        }

        let mut reviewed = Vec::new();
        for (intent, step) in self.expected.intents.iter().zip(&self.operation.steps) {
            match self.step(intent, step)? {
                Ready::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
                Ready::Value(done) => reviewed.push(done),
            }
        }

        if let Ready::Fetch(addresses) = self.check_signers(&reviewed)? {
            return Ok(Review::Fetch(addresses));
        }

        self.finish(&reviewed)
    }

    fn step(&self, intent: &Value, step: &VectorStep) -> Result<Ready<ReviewedStep>, String> {
        let rent = self.rent_payer(step)?;
        let payers = Payers { fee: &self.transaction.fee_payer, rent: &rent };
        let versions = VersionAddresses {
            interface: step_account(step, INTERFACE_ACCOUNT)?,
            implementation: step_account(step, IMPLEMENTATION_ACCOUNT)?,
        };
        let missing = self.input.missing(versions.all());
        if !missing.is_empty() {
            return Ok(Ready::Fetch(missing));
        }

        let documents = versions.documents(self.input)?;
        let ids = VersionIds {
            interface: document_id(documents.interface).map_err(error)?,
            implementation: document_id(documents.implementation).map_err(error)?,
        };
        let discriminator = instruction_discriminator("begin_inner_intent");
        let passed = step.invocation.passed_span().map_err(error)?;
        let check = passed.expand(ids, &discriminator, &step.span).map_err(error)?;
        let call = LandedCall::from_check(&check, &step.check_accounts).map_err(error)?;

        if let Ready::Fetch(addresses) = self.bind_request(intent, &documents, &call, payers)? {
            return Ok(Ready::Fetch(addresses));
        }

        let co_signers = match self.signer_inputs(&documents, &call, payers)? {
            Ready::Fetch(addresses) => return Ok(Ready::Fetch(addresses)),
            Ready::Value(co_signers) => co_signers,
        };

        self.render(&call, step, co_signers)
    }

    /// The fee payer that the request names, unless a relay pays. The wallet's system wallet pays the
    /// rent. A span that the Vector account signs, such as a Migrate, takes the external fee payer.
    fn rent_payer(&self, step: &VectorStep) -> Result<Address, String> {
        let fee = self.transaction.fee_payer;
        let expected = &self.expected;
        let vector_signs = self.operation.authority == self.wallet.addresses.vector;
        let rent = match (vector_signs, expected.relay) {
            (false, _) => self.wallet.addresses.system,
            (true, false) => fee,
            (true, true) => return Err("a span that the Vector account signs needs an external fee payer".to_owned()),
        };

        match (expected.relay, expected.fee_payer) {
            (true, None) => {}
            (true | false, Some(requested)) if requested == fee => {}
            (true | false, Some(_)) | (false, None) => {
                return Err("the transaction has another fee payer than the request".to_owned())
            }
        }

        if expected.rent_payer.is_some_and(|requested| requested != rent) {
            return Err("the request names another rent payer than the wallet's".to_owned());
        }

        if expected.relay != self.operation.relay_lamports.is_some() {
            return Err("the transaction adds or drops the relay payment".to_owned());
        }

        if step_account(step, RENT_ACCOUNT)? != rent {
            return Err("the transaction has another rent payer than the wallet's".to_owned());
        }

        Ok(rent)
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

    fn render(
        &self,
        call: &LandedCall<'_>,
        step: &VectorStep,
        co_signers: Vec<Address>,
    ) -> Result<Ready<ReviewedStep>, String> {
        let system = self.wallet.addresses.system;
        let book = labels_address(&system, "").map_err(error)?;
        if call.book().is_some_and(|used| used != book) {
            return Err("the check uses another label book than the wallet's".to_owned());
        }

        let mut accounts = AccountMap::default();
        for (address, account) in &self.input.accounts {
            accounts.insert_fetched(&[*address], vec![account.clone()]);
        }

        let rendered = match render_review_call(call, &accounts, self.operation.authority).map_err(error)? {
            LandedCallStep::Fetch(addresses) => return Ok(Ready::Fetch(self.input.missing(addresses))),
            LandedCallStep::Done(rendered) => rendered,
        };
        let window =
            MessageWindow::new(self.operation.issued_at, call.expires_at(), self.now()?, self.policy.maximum_age)
                .map_err(|_| "the validity window is outside the wallet's message lifetime".to_owned())?;
        let rent = match call.rent_payer() == Some(system) {
            true => vector_rent_block(call.check_rent_cap(), &system, call.hinted_label(&accounts, &system).as_deref()),
            false => String::new(),
        };
        let text = format!("{}\n\n{rent}{}", rendered.text, window.text());
        if step.text_hash.is_some_and(|hash| hash != step_text_hash(&text)) {
            return Err("a BeginFlowStep holds the hash of another text than the review renders".to_owned());
        }

        Ok(Ready::Value(ReviewedStep {
            text,
            display: rendered.display,
            guarantees: rendered.guarantees,
            expires_at: call.expires_at(),
            co_signers,
        }))
    }

    /// The signed text: the one step or the steps as an atomic flow, with the relay fee if the last step pays one.
    fn finish(&self, steps: &[ReviewedStep]) -> Result<Review, String> {
        let system = self.wallet.addresses.system;
        let cluster = self.expected.cluster;
        let nonce = &self.wallet.nonce;
        let parts: Vec<&str> = steps.iter().map(|step| step.text.as_str()).collect();
        let unpaid_text = match parts.as_slice() {
            [part] => (*part).to_owned(),
            _ => flow_text(&self.operation.authority, &parts)?,
        };
        let text = match self.operation.relay_lamports {
            Some(amount) => vector_relay_message(&unpaid_text, cluster, nonce, amount, self.transaction.fee_payer)
                .ok_or("the text has no validity window")?,
            None => format!("{unpaid_text}{}", vector_message_suffix(cluster, nonce)),
        };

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
            "feePayer": base58(&self.transaction.fee_payer),
            "commitment": reviewed_commitment(self.transaction)?,
            "serviceChosen": {
                "issuedAt": self.operation.issued_at,
                "expiresAt": steps.first().map(|step| step.expires_at),
                "relayLamports": self.operation.relay_lamports.map(|amount| amount.get().to_string()),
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

fn step_account(step: &VectorStep, position: usize) -> Result<Address, String> {
    step.check_accounts.get(position).copied().ok_or_else(|| "the check has too few accounts".to_owned())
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
