//! Acts as a keypair through the interfaces of the definitions tree, over RPC (`DESIGN.md`, 4.13):
//! `apply --multisig` proposes, approves, and executes registry intents, and `multisig-create` creates
//! a multisig. An action names an interface, and the tree's index approves the one implementation
//! that runs it. Each input that the interface fills from a read takes that read's output, and each
//! stated signer the address that the implementation declares, so no command names a protocol.

use serde_json::{json, Map, Value};

use intents_client::json::{base58, from_base58};
use intents_client::{plan_request, set_stated_signers, Client, Keypair, Signer as _};
use intents_compiler::{decompile_implementation, decompile_interface, Catalog, IdRange, Organizations};
use intents_planner::{outputs_json, Funder, OutputIntent, ReadRequest};
use intents_spec::{Address, Interface};

use crate::lint::publisher;
use crate::settings::TreeSettings;

/// The interface of an action and the implementation that the tree approves for it, as exact ranges.
pub struct Action {
    pub interface: String,
    pub implementation: String,
}

/// The keypair that signs and pays, the tree that names the documents, and the RPC.
pub struct Actor<'a> {
    pub client: &'a Client,
    pub catalog: &'a Catalog,
    pub settings: &'a TreeSettings,
    pub keypair: &'a Keypair,
}

impl Actor<'_> {
    pub fn address(&self) -> Address {
        Address(self.keypair.pubkey().to_bytes())
    }

    /// The interface named `name`, such as `multisig.propose`, at its highest version, and the one
    /// implementation that its index approves.
    pub fn action(&self, name: &str) -> Result<Action, String> {
        let interface = self.catalog.interfaces().filter(|interface| interface.id.name == name).last();
        let interface = interface.ok_or_else(|| format!("the definitions hold no interface `{name}`"))?;
        let settings = self.settings.indexes.iter().find(|index| index.id == interface.id);
        let approved = settings.map(|settings| settings.approvals.as_slice()).unwrap_or_default();
        let [implementation] = approved else {
            return Err(format!(
                "`{}` approves {} implementations, and an action needs one",
                interface.id,
                approved.len()
            ));
        };
        let version = implementation.versions.iter().max().ok_or("the approval names no version")?;

        Ok(Action {
            interface: format!("{}@{}", interface.id, interface.version),
            implementation: format!("{}@{}", implementation.id, *version),
        })
    }

    /// The intent of `action` with `inputs`, and each input that the interface fills from a read.
    pub fn intent(&self, action: &Action, inputs: Map<String, Value>) -> Result<Value, String> {
        let described = self.described(action)?;
        let mut intent =
            json!({ "interface": action.interface, "implementation": action.implementation, "inputs": inputs });
        let declared = described.interface.get("inputs").and_then(Value::as_array).cloned().unwrap_or_default();

        for input in declared {
            let (Some(name), Some(from)) = (input.get("name").and_then(Value::as_str), input.get("from")) else {
                continue;
            };

            let value = self.read_output(&described, &intent, from.as_str().unwrap_or_default())?;
            if let Some(inputs) = intent.get_mut("inputs").and_then(Value::as_object_mut) {
                inputs.insert(name.to_owned(), value);
            }
        }

        Ok(intent)
    }

    /// The outputs of the read `name` with `inputs`, by name, through the implementation that the
    /// tree approves.
    pub fn read(&self, name: &str, inputs: Map<String, Value>) -> Result<Map<String, Value>, String> {
        let action = self.action(name)?;

        self.read_with(&action, inputs)
    }

    fn read_with(&self, action: &Action, inputs: Map<String, Value>) -> Result<Map<String, Value>, String> {
        let intent = json!({ "spec": "intents@1", "kind": "intent", "interface": action.interface,
                             "implementation": action.implementation, "inputs": inputs })
        .to_string();
        let compiled = self.catalog.compile_intent(&intent).map_err(|report| report.render("the read", &intent))?;
        let request = ReadRequest {
            interface: &compiled.interface.bytes,
            implementation: &compiled.implementation.bytes,
            intent: &compiled.bytes,
            funder: Some(Funder::Account(self.address())),
        };
        let result = self.client.read(request).map_err(|error| error.to_string())?;
        let interface = Interface::parse(&compiled.interface.bytes).map_err(|error| error.to_string())?;

        outputs_json(&interface, &result.outputs).map_err(|error| error.to_string())
    }

    /// Plans `intent` with its output intents, then signs it with the keypair and `new_keys` and sends it.
    pub fn send(&self, mut intent: Value, output_intents: &[Value], new_keys: &[&Keypair]) -> Result<Sent, String> {
        let payer = base58(&self.address());
        let mut request = json!({ "spec": "intents@1", "kind": "plan", "payers": { "fee": payer, "rent": payer }, "intents": [intent.take()] });
        set_stated_signers(self.catalog, &mut request)?;
        let text = request.to_string();
        let plan = self.catalog.compile_plan(&text).map_err(|report| report.render("the request", &text))?;
        let compiled = output_intents
            .iter()
            .map(|output_intent| self.compile_output_intent(output_intent))
            .collect::<Result<Vec<_>, _>>()?;
        let output_intents: Vec<OutputIntent<'_>> =
            compiled.iter().map(CompiledOutputIntent::as_output_intent).collect();
        let mut planner_request = plan_request(&plan);

        if let Some(first) = planner_request.intents.first_mut() {
            first.output_intents = &output_intents;
        }

        let prepared = self.client.prepare(&planner_request).map_err(|error| error.to_string())?;
        let message = prepared.compiled.ok_or("the plan holds no transaction")?.message;
        let signers: Vec<&Keypair> = [self.keypair].into_iter().chain(new_keys.iter().copied()).collect();
        let signature = self.client.send_message(message.bytes(), &signers).map_err(|error| error.to_string())?;

        let planned = prepared.plan.intents.first().ok_or("the plan holds no intent")?;
        let interface = plan.intents.first().map(|intent| intent.interface.bytes.as_slice()).unwrap_or_default();
        let interface = Interface::parse(interface).map_err(|error| error.to_string())?;
        let outputs = outputs_json(&interface, &planned.outputs).map_err(|error| error.to_string())?;

        Ok(Sent { signature: signature.to_string(), message: planned.text.clone(), outputs })
    }

    fn compile_output_intent(&self, output_intent: &Value) -> Result<CompiledOutputIntent, String> {
        let rent_payer = output_intent.get("rentPayer").and_then(Value::as_str).and_then(from_base58);
        let rent_payer = rent_payer.ok_or("an output intent names its `rentPayer`")?;
        let text = json!({ "spec": "intents@1", "kind": "intent", "interface": output_intent.get("interface"),
                           "implementation": output_intent.get("implementation"), "inputs": output_intent.get("inputs"),
                           "options": output_intent.get("options").cloned().unwrap_or_else(|| json!({})) })
        .to_string();
        let compiled =
            self.catalog.compile_intent(&text).map_err(|report| report.render("the output intent", &text))?;

        Ok(CompiledOutputIntent {
            interface: compiled.interface.bytes.clone(),
            implementation: compiled.implementation.bytes.clone(),
            intent: compiled.bytes,
            rent_payer,
        })
    }

    /// The action's interface and implementation as JSON, which name each read and its binding.
    fn described(&self, action: &Action) -> Result<Described, String> {
        let range = |text: &str| IdRange::parse(text);
        let interface = self.catalog.interface(&range(&action.interface)?).ok_or("the interface is not loaded")?;
        let implementation =
            self.catalog.implementation(&range(&action.implementation)?).ok_or("the implementation is not loaded")?;
        let organizations = self.organizations();

        Ok(Described {
            interface: decompile_interface(&interface.bytes, &organizations).map_err(|error| error.to_string())?,
            implementation: decompile_implementation(&implementation.bytes, &interface.bytes, &organizations)
                .map_err(|error| error.to_string())?,
        })
    }

    /// `{reads.next.outputs.transactionIndex}` of the described action, read with the bound inputs.
    fn read_output(&self, described: &Described, intent: &Value, from: &str) -> Result<Value, String> {
        let reference = from.strip_prefix("{reads.").and_then(|rest| rest.strip_suffix('}'));
        let (read_name, output) = reference.and_then(|rest| rest.split_once(".outputs.")).ok_or("not a read output")?;
        let reads = described.interface.get("reads").and_then(Value::as_array).into_iter().flatten();
        let read = reads.into_iter().find(|read| read.get("name").and_then(Value::as_str) == Some(read_name));
        let read = read.ok_or_else(|| format!("the interface names no read `{read_name}`"))?;
        let bound = described.implementation.pointer(&format!("/reads/{read_name}")).and_then(Value::as_str);
        let bound = bound.ok_or_else(|| format!("the implementation binds no implementation of `{read_name}`"))?;
        let interface = read.get("interface").and_then(Value::as_str).ok_or("the read names no interface")?;
        let inputs: Map<String, Value> = read
            .get("inputs")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, value)| {
                let input = value.as_str().and_then(|text| text.strip_prefix("{inputs.")?.strip_suffix('}'));
                let value = match input {
                    Some(input) => intent.pointer(&format!("/inputs/{input}")).cloned().unwrap_or(Value::Null),
                    None => value.clone(),
                };

                (name.clone(), value)
            })
            .collect();

        let action = Action { interface: interface.to_owned(), implementation: bound.to_owned() };
        let outputs = self.read_with(&action, inputs)?;

        outputs.get(output).cloned().ok_or_else(|| format!("the read returned no `{output}`"))
    }

    /// The name of each organization that the tree holds.
    fn organizations(&self) -> Organizations {
        let interfaces = self.catalog.interfaces().map(|interface| interface.id.organization.clone());
        let implementations =
            self.catalog.implementations().map(|implementation| implementation.id.organization.clone());

        interfaces.chain(implementations).map(|organization| (publisher(&organization), organization)).collect()
    }
}

/// A sent intent: its transaction's signature, the message that the keypair signed, and the
/// intent's outputs.
pub struct Sent {
    pub signature: String,
    pub message: String,
    pub outputs: Map<String, Value>,
}

/// The interface and the implementation of an action as JSON.
struct Described {
    interface: Value,
    implementation: Value,
}

/// An output intent compiled against the tree.
struct CompiledOutputIntent {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent: Vec<u8>,
    rent_payer: Address,
}

impl CompiledOutputIntent {
    fn as_output_intent(&self) -> OutputIntent<'_> {
        OutputIntent {
            interface: &self.interface,
            implementation: &self.implementation,
            intent: &self.intent,
            rent_payer: self.rent_payer,
        }
    }
}
