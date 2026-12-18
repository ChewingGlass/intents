use core::ops::Range;
use intents_spec::{Address, Index, ValueRef};

use intents_engine::{Chain, Recipe};

use intents_render::{base58, network_name, sol, Column, MessagePart, Values};

use crate::simulation::StagedBuild;
use crate::{AccountMeta, FrozenTransaction, Instruction, PlanError, RequiredSignature, SignerRole, Transaction};

/// The plan of one or more intents: what the signers read, and the transaction they sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Each intent's implementation, outcome, and checks, followed by the total fee and network.
    pub message: String,
    /// Each intent, in the order of its segment in the transaction.
    pub intents: Vec<PlannedIntent>,
    pub transaction: Transaction,
    pub signatures: Vec<RequiredSignature>,
    pub units_consumed: u64,
    /// The compute units of each instruction in the last simulation, which ran the whole
    /// transaction. A builtin program logs no units, so its entry is `None`.
    pub units_by_instruction: Vec<Option<u64>>,
    /// The provider's transaction, when the plan is one. A signer signs its message as it is.
    pub frozen: Option<FrozenTransaction>,
}

/// One intent of a plan, and where its segment is in the transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedIntent {
    /// The whole intent document. A private intent goes onchain with its private inputs blanked,
    /// so a signer's verifier reads its message from this.
    pub intent: Vec<u8>,
    /// The intent's canonical text without rent, as the registry's
    /// `begin_inner_intent` renders it.
    pub text: String,
    /// The amount mints and document publishers that the renderer reads.
    pub message_accounts: Vec<Address>,
    pub input_accounts: Vec<Address>,
    /// The interface's display, for people.
    pub display: String,
    /// The sentence of each postcondition, which the spec words from its check, the interface's
    /// first, in the order that verification checks them. A remote build then adds
    /// `intents_render::REMOTE_BUILD`.
    pub guarantees: Vec<String>,
    /// The SHA-256 of the interface and the implementation documents.
    pub digests: Digests,
    pub builder: Option<Address>,
    /// The interface's outputs, in order, in borsh.
    pub outputs: Vec<u8>,
    pub builder_simulations: usize,
    /// The position of the `execute` that holds the intent's step. Every intent of the plan shares it.
    pub verify: Option<usize>,
    /// The position of the `execute`, or of the built instructions when no `execute` holds them.
    pub span: Range<usize>,
    /// The instructions that the recipe built, which `execute` builds again and runs.
    pub built: Vec<Instruction>,
    /// The step of a `runs: direct` intent as a one-step `execute`, which the transaction does not
    /// hold. A Vector call reads the step's arguments and accounts from it.
    pub direct: Option<Instruction>,
    /// The signer's labels that the message prints, which `begin_inner_intent` takes as hints.
    pub labels: Option<crate::labels::PlannedLabels>,
    /// Each present signer input of the interface, in the interface's order.
    pub signer_inputs: Vec<SignerInput>,
    /// Each output that names a label kind, with its value, so a client can keep the account.
    pub kept_outputs: Vec<KeptOutput>,
}

/// An output that the interface gives a label kind, such as a new multisig, and its value as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptOutput {
    pub name: String,
    pub kind: String,
    pub value: String,
}

/// The outputs that name a label kind, read from the outputs that the recipe returned. An output
/// that does not read as JSON is left out, because nothing checks a kept output.
pub(crate) fn kept_outputs(interface: &intents_spec::Interface<'_>, outputs: &[u8]) -> Vec<KeptOutput> {
    let Ok(values) = crate::read_json::outputs_json(interface, outputs) else { return Vec::new() };
    let Ok(declared) = interface.outputs() else { return Vec::new() };

    declared
        .iter()
        .zip(0u8..)
        .filter_map(|(output, index)| {
            let kind = interface.output_kind(intents_spec::Index::new(index)).ok()??;
            let name = String::from_utf8_lossy(interface.text(output.name).ok()?).into_owned();
            let value = values.get(&name)?.as_str()?.to_owned();

            Some(KeptOutput { name, kind: kind.to_owned(), value })
        })
        .collect()
}

/// A signer input of an intent, by name. A program that signs for its PDA by seeds needs every
/// other signer input to sign the outer transaction (`DESIGN.md`, 4.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignerInput {
    pub name: String,
    pub address: Address,
    /// The account held lamports or data before the transaction.
    pub existed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digests {
    pub interface: [u8; 32],
    pub implementation: [u8; 32],
}

/// The builder program of a program recipe.
pub(crate) fn builder_program(recipe: &Recipe<'_>) -> Option<Address> {
    let implementation = recipe.implementation();
    let call = implementation.instructions().ok()?.first()?;

    (implementation.recipe().ok()? == intents_spec::RecipeKind::Program)
        .then(|| recipe.address(call.program).copied())
        .flatten()
}

/// The parts of the plan message that no intent holds.
pub(crate) struct MessageHeader<'h> {
    pub(crate) cluster: Option<&'h Address>,
    pub(crate) fee_lamports: u64,
}

/// Each intent starts with its implementation. The total fee and network follow the intent blocks,
/// after a blank line.
pub(crate) fn plan_message(header: &MessageHeader<'_>, parts: &[MessagePart]) -> String {
    let intents = parts.iter().map(MessagePart::text).collect::<Vec<_>>().join("\n\n");
    let cluster = header.cluster.map_or_else(
        || "Unknown".to_owned(),
        |cluster| {
            intents_spec::chain::cluster::name(cluster)
                .map_or_else(|| base58(cluster), |name| network_name(name).to_owned())
        },
    );
    let fee = sol(header.fee_lamports);
    let fee_payer = parts.iter().find_map(|part| part.payers.fee.as_ref());
    let from = fee_payer.map_or_else(String::new, |payer| format!(" from {payer}"));

    format!("{intents}\n\nFee: {fee} SOL{from}\nNetwork: {cluster}")
}

/// Return data holds at most 1,024 bytes. A builder under CPI returns a larger result as its hash.
const MAX_RETURN_DATA: usize = 1_024;

/// What the recipe built: the instructions, the new accounts a builder signs for, and the outputs.
pub(crate) struct Built {
    pub(crate) instructions: Vec<Instruction>,
    pub(crate) signers: Vec<Address>,
    pub(crate) outputs: Vec<u8>,
    /// The canonical bumps of a builder's program addresses, which `execute` passes back.
    pub(crate) builder_bumps: Vec<u8>,
    /// The build does not fit return data, so under `execute` the builder returns only its hash.
    pub(crate) hashed_under_cpi: bool,
    /// The provider's transaction of a remote recipe that returns one.
    pub(crate) frozen: Option<FrozenTransaction>,
    /// The output intent of each intent output, in order.
    pub(crate) output_intents: Vec<crate::output_intent::PlannedOutputIntent>,
}

impl Built {
    /// A static recipe binds each output to an account, and an address in borsh is its 32 bytes.
    pub(crate) fn from_static<C: Chain>(recipe: &Recipe<'_>, chain: &C) -> Result<Self, PlanError> {
        let instructions = recipe
            .instructions(chain)?
            .map(|built| built.and_then(|built| Instruction::built(&built)))
            .collect::<Result<Vec<_>, _>>()?;
        let outputs = (0u8..)
            .take(recipe.interface().outputs()?.len())
            .map(|output| recipe.output_address(intents_spec::Index::new(output)).map(|address| address.0))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            instructions,
            signers: Vec::new(),
            outputs: outputs.concat(),
            builder_bumps: Vec::new(),
            hashed_under_cpi: false,
            frozen: None,
            output_intents: Vec::new(),
        })
    }

    /// A builder's result. Each output that the implementation binds must be the address of its
    /// account. The rent payer's placeholder becomes the rent payer. A build names the fee payer as a
    /// signer only when it signs the intent ([`Recipe::signing_addresses`]).
    pub(crate) fn from_staged(recipe: &Recipe<'_>, built: StagedBuild) -> Result<Self, PlanError> {
        recipe.check_bound_outputs(&built.outputs)?;

        let payers = recipe.payers();
        let signer_inputs = crate::remote::signer_inputs(recipe)?;
        let fee_signs = recipe.signing_addresses(&signer_inputs).any(|signer| signer == payers.fee);
        let guarded = |address: &Address| address == payers.fee && !fee_signs;
        let metas = built.instructions.iter().flat_map(|instruction| &instruction.accounts);
        let signed_payer = metas.filter(|meta| meta.role.signer()).find(|meta| guarded(&meta.address));

        if let Some(meta) = signed_payer {
            return Err(PlanError::PayerSigner(meta.address));
        }

        let instructions = built
            .instructions
            .into_iter()
            .map(|instruction| Instruction {
                accounts: instruction
                    .accounts
                    .into_iter()
                    .map(|meta| AccountMeta { address: *payers.replace_placeholder(&meta.address), ..meta })
                    .collect(),
                ..instruction
            })
            .collect();

        Ok(Self {
            instructions,
            signers: Vec::new(),
            outputs: built.outputs,
            builder_bumps: built.stated,
            hashed_under_cpi: built.len > MAX_RETURN_DATA,
            frozen: None,
            output_intents: Vec::new(),
        })
    }
}

/// The name of the organization at `publisher`. The registry owns the account, and the account's
/// address derives from the name, so the name cannot belong to another organization.
pub(crate) fn organization<C: Chain>(chain: &C, publisher: &Address) -> Result<String, PlanError> {
    let account = chain.account(publisher).ok_or(PlanError::Unresolved)?;
    let not_organization = || PlanError::NotAnOrganization(*publisher);

    if *account.owner != intents_registry_client::REGISTRY_PROGRAM {
        return Err(not_organization());
    }

    let view = intents_registry_client::OrganizationView::parse(account.data).map_err(|_| not_organization())?;
    let name = view.name().map_err(|_| not_organization())?;

    match intents_registry_client::organization_address(name) {
        Ok(address) if address == *publisher => Ok(name.to_owned()),
        _ => Err(not_organization()),
    }
}

/// The intent's part of the plan message, with the publisher's name read from its account. A
/// built-only plan runs no onchain check, so its part says so in place of the registry's checks.
pub(crate) fn message_part<C: Chain>(
    values: &Values<'_, '_, C>,
    delivery: crate::Delivery,
) -> Result<MessagePart, PlanError> {
    let publisher = values.recipe.implementation().id().publisher;
    let part = values.transaction_part(&organization(values.chain, &publisher)?, Column::Message)?;

    Ok(match delivery {
        crate::Delivery::Registry => part,
        crate::Delivery::BuiltOnly => with_checked_line(part, "Checked: none (simulation only)"),
    })
}

/// A `runs: direct` intent runs outside `execute`, so only a check that its accounts store runs,
/// such as a Squads transaction's stored check.
pub(crate) fn checked_by_store(part: MessagePart) -> MessagePart {
    with_checked_line(part, "Checked: stored check only")
}

/// `part` with `checked` in place of the first line of its details.
fn with_checked_line(part: MessagePart, checked: &str) -> MessagePart {
    let details = match part.details.split_once('\n') {
        Some((_, builder)) => format!("{checked}\n{builder}"),
        None => checked.to_owned(),
    };

    MessagePart { details, ..part }
}

/// Each present signer input of the interface, in order, with the state of its account in `chain`
/// before the segment.
pub(crate) fn signer_inputs<C: Chain>(values: &Values<'_, '_, C>) -> Result<Vec<SignerInput>, PlanError> {
    let interface = values.recipe.interface();
    let inputs = interface.inputs()?;

    values
        .recipe
        .present_signers()?
        .map(|signer| {
            let signer = signer?;
            let input = inputs.get(usize::from(signer.index)).ok_or(PlanError::Unresolved)?;
            let account = values.chain.account(&signer.address);
            let existed = account.is_some_and(|account| account.holds_lamports_or_data());
            let name = String::from_utf8_lossy(interface.text(input.name)?).into_owned();

            Ok(SignerInput { name, address: signer.address, existed })
        })
        .collect()
}

/// Why each signer signs. A signer that is no payer, no signer input, and no builder account
/// has no reason to sign, so the plan refuses it.
pub(crate) fn signatures<C: Chain>(
    values: &Values<'_, '_, C>,
    transaction: &Transaction,
    built: &Built,
) -> Result<Vec<RequiredSignature>, PlanError> {
    let payers = values.recipe.payers();
    let inputs = values.recipe.interface().inputs()?;

    transaction
        .signers()
        .into_iter()
        .map(|address| {
            let input = (0u8..).zip(inputs).find(|(index, input)| {
                input.signer() && values.address(ValueRef::Input(Index::new(*index))).ok() == Some(address)
            });

            let role = match input {
                _ if address == *payers.fee => SignerRole::FeePayer,
                _ if address == *payers.rent => SignerRole::RentPayer,
                Some((_, input)) => {
                    SignerRole::Input(String::from_utf8_lossy(values.recipe.interface().text(input.name)?).into_owned())
                }
                None if built.signers.contains(&address) && built.frozen.is_some() => SignerRole::Provider,
                None if built.signers.contains(&address) => SignerRole::Builder,
                None => return Err(PlanError::UnknownSigner(address)),
            };

            Ok(RequiredSignature { address, role })
        })
        .collect()
}
