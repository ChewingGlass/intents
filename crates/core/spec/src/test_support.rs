//! Writes documents for tests. An interface goes through its derived builder. The compiler crate is
//! the real writer of the other kinds. The spec crate cannot depend on it, so these fixtures lay out
//! the same bytes by hand.

use crate::Check;
use bytemuck::{bytes_of, cast_slice, Pod};

use crate::layout::{Index, Range};
use crate::wire::{
    EventFieldV1, EventTypeV1, EventV1, ImplementationInputKindV1, ReadBindingV1, ReadInputV1, SourcedInputV1,
};
use crate::{
    AccountSourceKind, AccountV1, Address, AppliesV1, DocumentHeaderV1, DocumentKind, Encoding, ImplementationDoc,
    InputV1, InstructionV1, IntentDocV1, LiteralV1, OutputBindingV1, OutputV1, PodU16, PoolRefV1, PostConditionV1,
    RecipeKind, SegmentSourceKind, SegmentV1, Table, Text, ValueRef,
};

const WRITABLE: u8 = 1;
const SIGNER: u8 = 2;
const INPUT: u8 = 1;

/// A byte pool that fixtures add text to.
#[derive(Default)]
pub(crate) struct Pool {
    bytes: Vec<u8>,
}

impl Pool {
    pub(crate) fn text(&mut self, bytes: &[u8]) -> Text {
        let reference = Text::new(narrow(self.bytes.len()), narrow(bytes.len()));
        self.bytes.extend_from_slice(bytes);

        reference
    }
}

pub(crate) struct Fixture {
    pub(crate) recipe: RecipeKind,
    pub(crate) name: Text,
    pub(crate) message: Text,
    pub(crate) url: Text,
    pub(crate) applies: Vec<AppliesV1>,
    pub(crate) post_conditions: Vec<PostConditionV1>,
    pub(crate) addresses: Vec<Address>,
    pub(crate) accounts: Vec<AccountV1>,
    pub(crate) seeds: Vec<SegmentV1>,
    pub(crate) instructions: Vec<InstructionV1>,
    pub(crate) instruction_accounts: Vec<u8>,
    pub(crate) segments: Vec<SegmentV1>,
    pub(crate) output_bindings: Vec<OutputBindingV1>,
    pub(crate) literals: Vec<LiteralV1>,
    pub(crate) events: Vec<EventV1>,
    pub(crate) event_fields: Vec<EventFieldV1>,
    pub(crate) event_types: Vec<EventTypeV1>,
    pub(crate) own_inputs: OwnInputs,
    pool: Pool,
}

/// An implementation's own inputs and its read bindings.
#[derive(Default)]
pub(crate) struct OwnInputs {
    pub(crate) read_bindings: Vec<ReadBindingV1>,
    pub(crate) inputs: Vec<InputV1>,
    pub(crate) kinds: Vec<ImplementationInputKindV1>,
    pub(crate) sources: Vec<crate::wire::ImplementationSourcedInputV1>,
    pub(crate) read_inputs: Vec<ReadInputV1>,
}

impl Fixture {
    /// The static implementation for a SOL transfer: `from` pays `amount` lamports to `to`.
    pub(crate) fn system_transfer() -> Self {
        let mut pool = Pool::default();
        let name = pool.text(b"system.token.transfer");
        let message = pool.text(b"transfer {i3} lamports from {i0} to {i1}");
        let accounts = vec![
            account(pool.text(b"from"), WRITABLE | SIGNER, AccountSourceKind::Value, [INPUT, 0, 0, 0, 0, 0]),
            account(pool.text(b"to"), WRITABLE, AccountSourceKind::Value, [INPUT, 1, 0, 0, 0, 0]),
            account(pool.text(b"systemProgram"), 0, AccountSourceKind::Static, [0; 6]),
        ];
        let discriminator = pool.text(&[2, 0, 0, 0]);
        let segments = vec![
            segment(SegmentSourceKind::Literal, 0, pool_payload(discriminator)),
            segment(SegmentSourceKind::Reference, Encoding::U64Le.into(), [INPUT, 3, 0, 0, 0, 0]),
        ];

        Self {
            recipe: RecipeKind::Static,
            name,
            message,
            url: Text::default(),
            applies: Vec::new(),
            post_conditions: Vec::new(),
            addresses: vec![Address::default()],
            accounts,
            seeds: Vec::new(),
            instructions: vec![InstructionV1 {
                program: Index::new(2),
                accounts: Range::new(0, 2),
                segments: Range::new(0, 2),
            }],
            instruction_accounts: vec![0, 1],
            segments,
            output_bindings: Vec::new(),
            literals: Vec::new(),
            events: Vec::new(),
            event_fields: Vec::new(),
            event_types: Vec::new(),
            own_inputs: OwnInputs::default(),
            pool,
        }
    }

    pub(crate) fn text(&mut self, bytes: &[u8]) -> Text {
        self.pool.text(bytes)
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let builder = crate::layout::Builder::<ImplementationDoc> {
            id: crate::DocumentIdV1::default(),
            implements: crate::DocumentIdV1::default(),
            cluster: Address::default(),
            recipe_kind: self.recipe.into(),
            name: self.name,
            message: self.message,
            url: self.url,
            applies: &self.applies,
            applies_messages: &[],
            implementation_post_conditions: &self.post_conditions,
            implementation_addresses: &self.addresses,
            accounts: &self.accounts,
            seeds: &self.seeds,
            instructions: &self.instructions,
            instruction_accounts: &self.instruction_accounts,
            segments: &self.segments,
            output_bindings: &self.output_bindings,
            implementation_literals: &self.literals,
            names: &[],
            events: &self.events,
            event_fields: &self.event_fields,
            event_types: &self.event_types,
            landed: &[],
            event_filters: &[],
            outcomes: &[],
            outcome_outputs: &[],
            compute_nodes: &[],
            computed_outputs: &[],
            read_bindings: &self.own_inputs.read_bindings,
            funder_slots: &[],
            account_kinds: &[],
            authorities: &[],
            stated_signers: crate::wire::StatedSignersV1::default(),
            implementation_inputs: &self.own_inputs.inputs,
            implementation_input_kinds: &self.own_inputs.kinds,
            implementation_input_sources: &self.own_inputs.sources,
            implementation_read_inputs: &self.own_inputs.read_inputs,
            steps: &[],
            step_inputs: &[],
            flow_max_tier: 0,
            shielded: crate::wire::ShieldedV1::default(),
            pool: &self.pool.bytes,
        };

        builder.build().unwrap()
    }
}

pub(crate) struct InterfaceFixture {
    pub(crate) inputs: Vec<InputV1>,
    pub(crate) outputs: Vec<OutputV1>,
    pub(crate) post_conditions: Vec<PostConditionV1>,
    pub(crate) input_sources: Vec<SourcedInputV1>,
    pub(crate) keywords: Vec<Text>,
    pub(crate) version: crate::wire::SemverV1,
    name: Text,
    pub(crate) display: Text,
    pool: Pool,
}

impl InterfaceFixture {
    /// `token.transfer`: `from`, `to`, `mint`, `amount` displayed in units of `mint`, and an
    /// optional `memo`.
    pub(crate) fn token_transfer() -> Self {
        let mut pool = Pool::default();
        let name = pool.text(b"token.transfer");
        let display = pool.text(b"Send {i3} {i2} to {i1}");
        let none = ValueRef::NONE;
        let inputs = vec![
            input(pool.text(b"from"), crate::BaseType::Address, 1, none),
            input(pool.text(b"to"), crate::BaseType::Address, 0, none),
            input(pool.text(b"mint"), crate::BaseType::Mint, 0, none),
            input(pool.text(b"amount"), crate::BaseType::U64, 0, ValueRef::Input(Index::new(2))),
            input(pool.text(b"memo"), crate::BaseType::String, 2, none),
        ];
        let post_conditions = vec![
            PostConditionV1::new(Check::Outflow {
                from: ValueRef::Input(Index::new(0)),
                mint: ValueRef::Input(Index::new(2)),
                max: ValueRef::Input(Index::new(3)),
            }),
            PostConditionV1::new(Check::NoOtherOutflows { from: ValueRef::Input(Index::new(0)) }),
        ];

        let version = crate::wire::SemverV1 { major: PodU16::new(1), ..crate::wire::SemverV1::default() };

        Self {
            inputs,
            outputs: Vec::new(),
            post_conditions,
            input_sources: Vec::new(),
            keywords: Vec::new(),
            version,
            name,
            display,
            pool,
        }
    }

    pub(crate) fn text(&mut self, bytes: &[u8]) -> Text {
        self.pool.text(bytes)
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let builder = crate::layout::Builder::<crate::InterfaceDoc> {
            id: crate::wire::DocumentIdV1 { version: self.version, ..crate::wire::DocumentIdV1::default() },
            name: self.name,
            display: self.display,
            flags: crate::InterfaceFlags::empty(),
            inputs: &self.inputs,
            outputs: &self.outputs,
            post_conditions: &self.post_conditions,
            addresses: &[],
            literals: &[],
            input_sources: &self.input_sources,
            suggestions_owner: Address::default(),
            suggestions_name: Text::default(),
            input_kinds: &[],
            landed_outputs: &[],
            reads: &[],
            read_inputs: &[],
            keywords: &self.keywords,
            witness_sources: &[],
            intent_checks: &[],
            pool: &self.pool.bytes,
        };

        builder.build().unwrap()
    }
}

pub(crate) struct IntentFixture {
    pub(crate) inputs: Vec<Text>,
    pub(crate) flags: u8,
    pool: Pool,
}

impl IntentFixture {
    /// 100,000,000 base units from `from` to `to`, with no memo.
    pub(crate) fn token_transfer() -> Self {
        let mut pool = Pool::default();
        let inputs = vec![
            pool.text(&[1; 32]),
            pool.text(&[2; 32]),
            pool.text(&[3; 32]),
            pool.text(&100_000_000u64.to_le_bytes()),
            pool.text(&[0]),
        ];

        Self { inputs, flags: 0, pool }
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let mut writer = Writer::new(core::mem::size_of::<IntentDocV1>());

        let fixed = IntentDocV1 {
            flags: self.flags,
            inputs: writer.table(&self.inputs),
            pool: writer.pool(&self.pool),
            ..IntentDocV1::default()
        };
        let header = writer.header(DocumentKind::Intent);

        writer.finish(&IntentDocV1 { header, ..fixed })
    }
}

/// Lays out a fixed part, then each table in the order that the fixture adds it, then the pool.
struct Writer {
    bytes: Vec<u8>,
    fixed_len: usize,
}

impl Writer {
    fn new(fixed_len: usize) -> Self {
        Self { bytes: vec![0; fixed_len], fixed_len }
    }

    fn table<T: bytemuck::NoUninit>(&mut self, entries: &[T]) -> Table<T> {
        let table = Table::new(narrow(self.bytes.len()), u8::try_from(entries.len()).unwrap());
        self.bytes.extend_from_slice(cast_slice(entries));

        table
    }

    fn pool(&mut self, pool: &Pool) -> PoolRefV1 {
        let range = PoolRefV1 { offset: pod_len(self.bytes.len()), len: pod_len(pool.bytes.len()) };
        self.bytes.extend_from_slice(&pool.bytes);

        range
    }

    fn header(&self, kind: DocumentKind) -> DocumentHeaderV1 {
        DocumentHeaderV1::new(kind, self.bytes.len()).unwrap()
    }

    fn finish<T: Pod>(mut self, fixed: &T) -> Vec<u8> {
        self.bytes[..self.fixed_len].copy_from_slice(bytes_of(fixed));

        self.bytes
    }
}

fn account(name: Text, flags: u8, source: AccountSourceKind, payload: [u8; 6]) -> AccountV1 {
    AccountV1 { name, flags, source: source.into(), payload }
}

fn segment(source: SegmentSourceKind, encoding: u8, payload: [u8; 6]) -> SegmentV1 {
    SegmentV1 { source: source.into(), encoding, payload }
}

fn input(name: Text, base: crate::BaseType, flags: u8, amount_mint: ValueRef) -> InputV1 {
    let display = match amount_mint.is_none() {
        true => crate::Display::PLAIN,
        false => crate::Display::Amount { mint: amount_mint },
    };

    InputV1 {
        name,
        value_type: crate::layout::Checked::new(crate::ValueType { base, array: false }),
        flags: crate::InputFlags::from_bits(flags),
        display: crate::layout::Checked::new(display),
    }
}

fn pool_payload(text: Text) -> [u8; 6] {
    let [a, b, c, d] = text.to_bytes();

    [a, b, c, d, 0, 0]
}

fn pod_len(len: usize) -> PodU16 {
    PodU16::new(narrow(len))
}

fn narrow(len: usize) -> u16 {
    u16::try_from(len).unwrap()
}
