//! The instructions of one stated intent, or of each step of a stated flow (`flow.rs`). A program
//! recipe's build comes from the planner (`program.rs`). The registry checks the planner's build,
//! the outputs of a static recipe included.

use alloc::boxed::Box;
use alloc::vec::Vec;

use sdp_intents_engine::{index_address, Payers, Recipe, Resolution};
use sdp_intents_guards::{guarded_addresses, Meta};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, RecipeKind};

use sdp_intents_spec::builder::StatedBuild;

use super::chain::ViewChain;
use super::program::{extra_accounts, instructions};
use super::refusal::{Refusal, Stop};
use super::segment::{BuiltInstruction, CheckedSegment};

/// What a resolve of the stated intent found: its segments, or the accounts of the next round.
pub enum Resolved {
    Built(Vec<CheckedSegment>),
    MoreAccounts(Vec<Address>),
}

/// What every stated intent of one build shares. `payer` pays both the fees and the rent of each
/// intent, such as a Squads vault. `builder` is the program that states the intents, which a
/// stated intent's check cannot call again.
#[derive(Clone, Copy)]
pub struct Stating<'s, 'a> {
    pub chain: &'s ViewChain<'a>,
    pub payer: &'s Address,
    pub builder: &'s Address,
}

/// The documents of one intent, and the registry's version accounts that hold them.
#[derive(Clone, Copy)]
pub struct Versions<'d> {
    pub documents: [&'d [u8]; 2],
    pub addresses: [Address; 2],
}

/// Builds the stated intent from the planner's build of it
/// (`sdp_intents_spec::builder::StatedBuild`). A stated flow builds each step (`flow.rs`).
pub fn build_stated(
    stating: Stating<'_, '_>,
    versions: Versions<'_>,
    intent: &[u8],
    stated_build: &[u8],
) -> Result<Resolved, Stop> {
    let [_, implementation] = versions.documents;
    let kind = sdp_intents_spec::Implementation::parse_without_hints(implementation).and_then(|parsed| parsed.recipe());

    match kind.map_err(|_| Refusal::BadIntent)? {
        RecipeKind::Flow => super::flow::build_flow(stating, versions.documents, intent, stated_build),
        RecipeKind::Static
        | RecipeKind::Program
        | RecipeKind::Remote
        | RecipeKind::RemoteTransaction
        | RecipeKind::Shielded
        | RecipeKind::Read
        | RecipeKind::RemoteOutputs => {
            let build = StatedBuild::read(stated_build).map_err(|_| Refusal::BadBuild)?;

            Ok(match build_one(stating, versions, intent, &build)? {
                Built::Segment(segment) => Resolved::Built(alloc::vec![*segment]),
                Built::MoreAccounts(addresses) => Resolved::MoreAccounts(addresses),
            })
        }
    }
}

/// One intent's segment, or the accounts of the next round.
pub enum Built<T = CheckedSegment> {
    Segment(Box<T>),
    MoreAccounts(Vec<Address>),
}

/// Builds one stated intent, or a step of a stated flow. A static recipe builds here.
pub fn build_one(
    stating: Stating<'_, '_>,
    versions: Versions<'_>,
    intent: &[u8],
    build: &StatedBuild<'_>,
) -> Result<Built, Stop> {
    let Stating { chain, payer, .. } = stating;
    let [interface, implementation] = versions.documents;
    let payers = Payers { fee: payer, rent: payer };
    let mut recipe =
        Recipe::parse_published(interface, implementation, intent, payers).map_err(|_| Refusal::BadIntent)?;

    if let Resolution::Missing(missing) = recipe.resolve(chain).map_err(|_| Refusal::BadIntent)? {
        return Ok(Built::MoreAccounts(missing.addresses().copied().collect()));
    }

    let parts = match recipe.implementation().recipe().map_err(|_| Refusal::BadIntent)? {
        RecipeKind::Static => static_parts(&recipe, chain)?,
        RecipeKind::Program => match program_parts(&mut recipe, stating, build)? {
            Built::Segment(parts) => parts,
            Built::MoreAccounts(addresses) => return Ok(Built::MoreAccounts(addresses)),
        },
        RecipeKind::Remote
        | RecipeKind::RemoteTransaction
        | RecipeKind::Shielded
        | RecipeKind::Flow
        | RecipeKind::Read
        | RecipeKind::RemoteOutputs => return Err(Refusal::NotBuildable.into()),
    };

    // The registry renders the intent's part of the text, which reads these accounts.
    let values =
        sdp_intents_render::Values { outputs: &parts.outputs, ..sdp_intents_render::Values::new(&recipe, chain) };
    let message_accounts = values.message_accounts().map_err(|_| Refusal::BadIntent)?;

    Ok(Built::Segment(parts.segment(&recipe, intent, versions.addresses, payer, message_accounts)?))
}

// The recipe nearly fills a 4 KB frame, so each kind's parts build in a frame of their own.
#[inline(never)]
fn static_parts(recipe: &Recipe<'_>, chain: &ViewChain<'_>) -> Result<Box<SegmentParts>, Refusal> {
    Ok(Box::new(SegmentParts {
        instructions: static_instructions(recipe, chain)?,
        outputs: static_outputs(recipe)?,
        builder_bumps: Vec::new(),
        chain: recipe.resolved_addresses().copied().collect(),
        builder: None,
    }))
}

#[inline(never)]
fn program_parts(
    recipe: &mut Recipe<'_>,
    stating: Stating<'_, '_>,
    build: &StatedBuild<'_>,
) -> Result<Built<SegmentParts>, Stop> {
    let Stating { chain, payer, builder } = stating;
    recipe.state_builder_bumps(build.bumps).map_err(|_| Refusal::BadBuild)?;

    let extra = extra_accounts(build);
    let call = recipe.builder_call(chain, &extra).map_err(|_| Refusal::BadIntent)?;

    if call.program == builder {
        return Err(Refusal::ReentersBuilder.into());
    }

    let named = call.accounts().map(|account| account.map(|account| *account.address));
    let named = named.collect::<Result<Vec<_>, _>>().map_err(|_| Refusal::BadIntent)?;
    // The registry calls the stated intent's builder, so the transaction must hold its accounts.
    let needed: Vec<Address> = named.iter().chain([call.program]).filter(|address| chain.view(address).is_none()).fold(
        Vec::new(),
        |mut needed, address| {
            if !needed.contains(address) {
                needed.push(*address);
            }

            needed
        },
    );

    if !needed.is_empty() {
        return Ok(Built::MoreAccounts(needed));
    }

    Ok(Built::Segment(Box::new(SegmentParts {
        instructions: instructions(build, recipe, &named, payer)?,
        outputs: build.outputs.to_vec(),
        builder_bumps: build.bumps.to_vec(),
        chain: recipe.resolved_addresses().copied().chain(extra.iter().copied()).collect(),
        builder: Some(*call.program),
    })))
}

/// What a recipe kind gives a segment.
struct SegmentParts {
    instructions: Vec<BuiltInstruction>,
    outputs: Vec<u8>,
    builder_bumps: Vec<u8>,
    chain: Vec<Address>,
    builder: Option<Address>,
}

impl SegmentParts {
    /// The segment, with the guarded accounts that `begin_inner_intent` derives when the intent keeps its
    /// assertions on.
    #[inline(never)]
    #[allow(
        clippy::boxed_local,
        reason = "unboxed, the parts overflow the caller's 4 KB frame, which holds the recipe"
    )]
    fn segment(
        self: Box<Self>,
        recipe: &Recipe<'_>,
        intent: &[u8],
        versions: [Address; 2],
        payer: &Address,
        message_accounts: Vec<Address>,
    ) -> Result<Box<CheckedSegment>, Refusal> {
        let named = self.instructions.iter().flat_map(|instruction| &instruction.accounts);
        let options = recipe.intent().options().map_err(|_| Refusal::BadIntent)?;
        let guarded = match options.assertions {
            true => guarded_addresses(named.map(|(address, role)| Meta { address: *address, role: *role }), payer),
            false => Vec::new(),
        };
        let index = |kind, id| index_address(kind, id).ok_or(Refusal::BadIntent);
        let ids = recipe.intent();
        let [interface_version, implementation_version] = versions;

        let signer_inputs = recipe.present_signer_inputs().map_err(|_| Refusal::BadIntent)?;
        let signer_inputs = signer_inputs.collect::<Result<Vec<_>, _>>().map_err(|_| Refusal::BadIntent)?;

        Ok(Box::new(CheckedSegment {
            new_accounts: signer_inputs.into_iter().filter(|signer| signer != payer).collect(),
            intent: intent.to_vec(),
            outputs: self.outputs,
            bumps: recipe.bumps().map_err(|_| Refusal::BadIntent)?.as_slice().to_vec(),
            builder_bumps: self.builder_bumps,
            indexes_and_versions: [
                index(DocumentKind::Interface, ids.interface())?,
                index(DocumentKind::Implementation, ids.implementation())?,
                interface_version,
                implementation_version,
            ],
            chain: self.chain,
            guarded,
            asserted: options.assertions,
            builder: self.builder,
            instructions: self.instructions,
            message_accounts,
        }))
    }
}

/// The output addresses that a static implementation binds, in borsh, as the registry derives them.
fn static_outputs(recipe: &Recipe<'_>) -> Result<Vec<u8>, Refusal> {
    let count = recipe.interface().outputs().map_err(|_| Refusal::BadIntent)?.len();

    (0u8..)
        .take(count)
        .map(|output| recipe.output_address(output).map(|address| address.0).map_err(|_| Refusal::BadIntent))
        .collect::<Result<Vec<_>, _>>()
        .map(|addresses| addresses.concat())
}

fn static_instructions(recipe: &Recipe<'_>, chain: &ViewChain<'_>) -> Result<Vec<BuiltInstruction>, Refusal> {
    let built = recipe.instructions(chain).map_err(|_| Refusal::BadIntent)?;

    built
        .map(|instruction| {
            let instruction = instruction.map_err(|_| Refusal::BadIntent)?;
            let accounts = instruction
                .accounts()
                .map(|account| account.map(|account| (*account.address, account.role)))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| Refusal::BadIntent)?;
            let data = instruction.data().try_fold(Vec::new(), |mut data, segment| {
                data.extend_from_slice(segment.map_err(|_| Refusal::BadIntent)?.as_slice());

                Ok::<Vec<u8>, Refusal>(data)
            })?;

            Ok(BuiltInstruction { program: *instruction.program, accounts, data })
        })
        .collect()
}
