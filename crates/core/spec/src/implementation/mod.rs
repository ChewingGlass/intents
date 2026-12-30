//! The implementation. [`ImplementationDoc`] is the spec of the stored form. `#[document]` lays out
//! the fixed part from it, with the tables after it in field order and the pool last, and
//! generates one accessor for each table. `wire` and the files beside it hold the entry types.
//!
//! `hint` marks a client hint. `publish` reads a hint table only as opaque bytes inside the document,
//! and `hints.rs` checks what it holds, off chain. `held` marks the table that the view finds when it
//! reads the document. `owned_by` marks a child table. Each entry of the parent names a run of the
//! child by a range, and the accessor of the child takes that entry.

mod account;
mod applies;
mod applies_messages;
mod compute;
mod declarations;
mod document_ref;
mod entries;
mod fits;
#[cfg(not(target_os = "solana"))]
mod hints;
mod inputs;
mod measured;
mod names;
mod read_bindings;
mod restrictions;
mod segment;
mod shielded;
mod stated_signers;
mod validate;
mod view;

pub use account::AddressSource;
pub(crate) use applies::input_is_checked;
pub use applies::{Applies, AppliesKind, AppliesV1, Discriminator};
#[cfg(not(target_os = "solana"))]
pub use compute::{BinaryNode, BinaryOp};
pub use compute::{ComputeNode, ComputeNodeV1};
pub use declarations::{
    key_fits_after_tag, kind_name_fits, AccountKindV1, AuthorityV1, KEY_BYTES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES,
    MAX_TAG_BYTES,
};
pub use document_ref::DocumentRefV1;
pub use entries::{
    AccountFlags, AccountV1, Encoding, InstructionCount, InstructionV1, OutputAccountV1, RecipeKind, RecipeParts, Runs,
    SegmentV1, Tier,
};
pub use fits::Fits;
pub use inputs::ImplementationInputKindV1;
pub use measured::{Measurement, MeasurementV1};
pub use names::{NameAddress, NameV1};
pub use read_bindings::ReadBindingV1;
#[cfg(not(target_os = "solana"))]
pub use restrictions::{is_https_url, Restrictions, StatedRestrictions};
pub use restrictions::{Answer, CountryCodeV1, RestrictionsV1, ReviewDayV1, Statement, COUNTRIES};
pub use segment::Segment;
pub use shielded::{ShieldedEntry, ShieldedProtocol, ShieldedV1};
pub use stated_signers::{StatedSigners, StatedSignersV1};
pub use view::Implementation;

use crate::limits::{
    ACCOUNTS, ACCOUNT_KINDS, ADDRESSES, APPLIES, AUTHORITIES, COMPUTE_NODES, IMPLEMENTATION_INPUTS, INSTRUCTIONS,
    INSTRUCTION_ACCOUNTS, LITERALS, MAX_DOCUMENT_NAME, NAMES, OUTPUTS, POST_CONDITIONS, READS, READ_INPUTS, SEEDS,
    SEGMENTS, TEMPLATE_BYTES,
};
use crate::wire::{Accounts, Checked, ComputeNodes, DocumentHeaderV1, DocumentIdV1, Index, PodU64, Reserved};
use crate::{document, Address, InputV1, LiteralV1, PostConditionV1, ReadInputV1, Table, Text};
pub use inputs::ImplementationSourcedInputV1;

/// An implementation: how a recipe builds the intent of an interface, and what it checks. This
/// struct is the fixed part as it is stored. `layout.txt` beside it lists each field's offset and
/// size, and a test keeps the two equal. A table of a part that the recipe does not use is empty.
/// An implementation table whose name an interface table also has takes the `implementation_`
/// prefix, so the two tables have different markers.
#[document(kind = Implementation)]
pub struct ImplementationDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The interface and the lowest version of it that this implementation implements.
    pub implements: DocumentIdV1,
    /// The genesis hash of the cluster whose programs the implementation names.
    pub cluster: Address,
    /// The kind of recipe. It fixes the trust tier and the tables that the document fills
    /// (`RecipeKind::parts`).
    pub recipe_kind: Checked<RecipeKind, 1>,
    /// The name of the implementation, such as `token2022.transfer`. The id holds only its hash.
    #[text(max = MAX_DOCUMENT_NAME)]
    pub name: Text,
    /// The template that the signer reads, such as `transfer {inputs.amount} {inputs.mint} to {inputs.to}`.
    #[text(max = TEMPLATE_BYTES)]
    pub message: Text,
    /// Empty unless the recipe is remote.
    #[text(max = TEMPLATE_BYTES)]
    pub url: Text,
    /// The checks on the inputs and the accounts of an intent that select this implementation. A client
    /// picks the implementation by them, and `prepare` and `execute` enforce each one (`DESIGN.md`, 4.2).
    #[table(max = APPLIES)]
    pub applies_checks: Table<AppliesV1>,
    /// The message that a client shows when an `applies_checks` check fails, one for each check.
    #[table(max = APPLIES, hint)]
    pub applies_messages: Table<Text>,
    /// The postconditions that the implementation adds to those of the interface. `verify` checks each
    /// one in the simulation.
    #[table(max = POST_CONDITIONS)]
    pub implementation_post_conditions: Table<PostConditionV1>,
    /// The addresses that the entries of the implementation name by index, such as a static account or
    /// the owner that an `applies` check names.
    #[table(max = ADDRESSES)]
    pub implementation_addresses: Table<Address>,
    /// The accounts of the recipe, each with its roles and the source of its address. An account names
    /// only the accounts before it, so a resolve in order never loops.
    #[table(max = ACCOUNTS, held)]
    pub accounts: Table<AccountV1>,
    /// The seeds of every PDA, as each `AddressSource::Pda` and the stated signers name a run.
    #[table(max = SEEDS)]
    pub seeds: Table<SegmentV1>,
    /// The instructions of the recipe, in order. A `Program` recipe holds one, the call of its builder.
    /// A shielded recipe holds its notes, deposits and withdrawals. A read or a remote recipe holds none.
    #[table(max = INSTRUCTIONS)]
    pub instructions: Table<InstructionV1>,
    /// The accounts of every instruction, as indexes into `accounts`. The `accounts` range of an
    /// instruction names its run.
    #[table(max = INSTRUCTION_ACCOUNTS, owned_by = InstructionV1::accounts)]
    pub instruction_accounts: Table<Index<Accounts>>,
    /// The data of every instruction, as segments. The `segments` range of an instruction names its run,
    /// and the data of the instruction is those segments in order.
    #[table(max = SEGMENTS, owned_by(InstructionV1::segments = instruction_segments))]
    pub segments: Table<SegmentV1>,
    /// Each entry says that an output of the interface is the address of an account of the recipe. A
    /// static recipe takes the value from it. For a program or a remote recipe, it checks the value
    /// that the builder or the endpoint returns.
    #[table(max = OUTPUTS)]
    pub output_accounts: Table<OutputAccountV1>,
    /// The literals that `ValueRef::ImplementationLiteral` names, such as the amount of a postcondition.
    #[table(max = LITERALS)]
    pub implementation_literals: Table<LiteralV1>,
    /// The labels that a message prints in place of an address that the implementation derives, such as
    /// `the multisig's vault 0`.
    #[table(max = NAMES)]
    pub names: Table<NameV1>,
    /// How to measure each measured output of the interface: the change of an owner's balance of a
    /// mint after the transaction lands (`DESIGN.md`, 4.1).
    #[table(max = OUTPUTS)]
    pub implementation_measured_outputs: Table<MeasurementV1>,
    /// The expression nodes of a read recipe, which `computed_outputs` names. A client evaluates them to
    /// quote a bound before it plans. Nothing onchain runs them.
    #[table(max = COMPUTE_NODES, hint)]
    pub compute_nodes: Table<ComputeNodeV1>,
    /// One node index for each output of the interface, in order. Empty unless the recipe is a read.
    #[table(max = OUTPUTS, hint)]
    pub computed_outputs: Table<Index<ComputeNodes>>,
    /// The read implementation that serves each read of the interface. A client runs the bound
    /// implementation, and nobody signs a binding (`DESIGN.md`, 4.21).
    #[table(max = READS, hint)]
    pub read_bindings: Table<ReadBindingV1>,
    /// The accounts of other programs whose authority fields rule 3 of `verify` keeps, as it keeps a
    /// mint's. The registry and the planner read them (`DESIGN.md`, 4.5, "Account kinds").
    #[table(max = ACCOUNT_KINDS)]
    pub account_kinds: Table<AccountKindV1>,
    /// The authority fields of every account kind. The `authorities` range of a kind names its run.
    #[table(max = AUTHORITIES, owned_by(AccountKindV1::authorities = kind_authorities))]
    pub authorities: Table<AuthorityV1>,
    /// How the addresses of the signer inputs of a stated intent derive, or zeros when the
    /// implementation declares none (`DESIGN.md`, 4.21, "Stated signers").
    pub stated_signers: StatedSignersV1,
    /// The inputs that the implementation declares. An intent holds them after the interface's.
    #[table(max = IMPLEMENTATION_INPUTS)]
    pub implementation_inputs: Table<InputV1>,
    /// The label kind of each implementation input that a person picks from a list, such as `pool`.
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_kinds: Table<ImplementationInputKindV1>,
    /// The output of a read binding that a client fills each implementation input from.
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_sources: Table<ImplementationSourcedInputV1>,
    /// The inputs of the read implementations that the read bindings bind. The `inputs` range of a
    /// binding names its run.
    #[table(max = READ_INPUTS, hint, owned_by(ReadBindingV1::inputs = read_inputs))]
    pub implementation_read_inputs: Table<ReadInputV1>,
    /// The protocol, the counts and the circuit of a shielded recipe. It is zero for any other recipe.
    pub shielded: ShieldedV1,
    /// Whether the implementation runs through `execute` or through `check_direct`.
    pub runs: Checked<Runs, 1>,
    /// The id as a signer reads it, `organization/name@major.minor.patch`. `publish` checks that it
    /// names the publishing organization, so a text prints it with no organization account.
    #[text(max = TEMPLATE_BYTES)]
    pub id_text: Text,
    /// The accounts whose bytes a segment of an instruction reads, one bit for each account.
    pub read_accounts: PodU64,
    /// The region and compliance restrictions that the publisher states (`restrictions.rs`).
    #[hint]
    pub restrictions: RestrictionsV1,
    /// The terms that the restrictions come from, or empty.
    #[text(max = TEMPLATE_BYTES, hint)]
    pub restrictions_terms_url: Text,
    /// Where a participant may not be located, resident or organized, in order.
    #[table(max = COUNTRIES, hint)]
    pub prohibited_countries: Table<CountryCodeV1>,
    /// Where only qualified, professional or accredited investors may take part, in order.
    #[table(max = COUNTRIES, hint)]
    pub qualified_only_countries: Table<CountryCodeV1>,
    pub reserved: Reserved<2>,
}

#[cfg(test)]
mod tests {
    use super::ImplementationDoc;
    use crate::wire::describe;

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/implementation/layout.txt");

    /// A change to the layout changes which documents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(ImplementationDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(ImplementationDoc::LAYOUT)).unwrap();
    }
}
