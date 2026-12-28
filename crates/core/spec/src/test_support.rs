//! Writes documents for tests through the derived builders. The compiler crate is the real writer.
//! The spec crate cannot depend on it, so these fixtures state the values by hand.

use crate::Check;

use crate::wire::{Index, PodU16, Range};
use crate::{
    AccountRole, AccountV1, Address, AddressSource, AppliesV1, Encoding, ImplementationDoc, ImplementationInputKindV1,
    InputV1, InstructionV1, LiteralV1, OutputAccountV1, OutputV1, PostConditionV1, ReadBindingV1, ReadInputV1,
    RecipeKind, Runs, Segment, SegmentV1, SourcedInputV1, Text, ValueRef,
};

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
    pub(crate) instruction_accounts: Vec<Index<crate::wire::Accounts>>,
    pub(crate) segments: Vec<SegmentV1>,
    pub(crate) output_accounts: Vec<OutputAccountV1>,
    pub(crate) literals: Vec<LiteralV1>,
    pub(crate) own_inputs: OwnInputs,
    pub(crate) runs: Runs,
    pub(crate) implements: crate::wire::DocumentIdV1,
    pub(crate) id_text: Text,
    pub(crate) restrictions: FixtureRestrictions,
    pool: Pool,
}

/// The restrictions hint of a fixture, which is not stated by default.
#[derive(Default)]
pub(crate) struct FixtureRestrictions {
    pub(crate) fixed: crate::RestrictionsV1,
    pub(crate) terms_url: Text,
    pub(crate) prohibited: Vec<crate::CountryCodeV1>,
    pub(crate) qualified_only: Vec<crate::CountryCodeV1>,
}

/// An implementation's own inputs and its read bindings.
#[derive(Default)]
pub(crate) struct OwnInputs {
    pub(crate) read_bindings: Vec<ReadBindingV1>,
    pub(crate) inputs: Vec<InputV1>,
    pub(crate) kinds: Vec<ImplementationInputKindV1>,
    pub(crate) sources: Vec<crate::ImplementationSourcedInputV1>,
    pub(crate) read_inputs: Vec<ReadInputV1>,
}

impl Fixture {
    /// The static implementation for a SOL transfer: `from` pays `amount` lamports to `to`.
    pub(crate) fn system_transfer() -> Self {
        let mut pool = Pool::default();
        let name = pool.text(b"system.token.transfer");
        let id_text = pool.text(b"chewing.glass/system.token.transfer@0.0.0");
        let message = pool.text(b"transfer {i3} lamports from {i0} to {i1}");
        let accounts = vec![
            AccountV1::new(pool.text(b"from"), AccountRole::WritableSigner, AddressSource::value(input_ref(0))),
            AccountV1::new(pool.text(b"to"), AccountRole::Writable, AddressSource::value(input_ref(1))),
            AccountV1::new(
                pool.text(b"systemProgram"),
                AccountRole::Readonly,
                AddressSource::static_address(Index::new(0)),
            ),
        ];
        let discriminator = pool.text(&[2, 0, 0, 0]);
        let segments = vec![
            SegmentV1::new(Segment::literal(discriminator)),
            SegmentV1::new(Segment::reference(input_ref(3), Encoding::U64Le)),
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
            instruction_accounts: vec![Index::new(0), Index::new(1)],
            segments,
            output_accounts: Vec::new(),
            literals: Vec::new(),
            own_inputs: OwnInputs::default(),
            runs: Runs::Execute,
            implements: InterfaceFixture::token_transfer().id(),
            id_text,
            restrictions: FixtureRestrictions::default(),
            pool,
        }
    }

    pub(crate) fn text(&mut self, bytes: &[u8]) -> Text {
        self.pool.text(bytes)
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let builder = crate::wire::Builder::<ImplementationDoc> {
            id: crate::wire::DocumentIdV1::default(),
            implements: self.implements,
            cluster: Address::default(),
            recipe_kind: self.recipe.into(),
            name: self.name,
            message: self.message,
            url: self.url,
            applies_checks: &self.applies,
            applies_messages: &[],
            implementation_post_conditions: &self.post_conditions,
            implementation_addresses: &self.addresses,
            accounts: &self.accounts,
            seeds: &self.seeds,
            instructions: &self.instructions,
            instruction_accounts: &self.instruction_accounts,
            segments: &self.segments,
            output_accounts: &self.output_accounts,
            implementation_literals: &self.literals,
            names: &[],
            implementation_measured_outputs: &[],
            compute_nodes: &[],
            computed_outputs: &[],
            read_bindings: &self.own_inputs.read_bindings,
            account_kinds: &[],
            authorities: &[],
            stated_signers: crate::StatedSignersV1::default(),
            implementation_inputs: &self.own_inputs.inputs,
            implementation_input_kinds: &self.own_inputs.kinds,
            implementation_input_sources: &self.own_inputs.sources,
            implementation_read_inputs: &self.own_inputs.read_inputs,
            shielded: crate::ShieldedV1::default(),
            runs: self.runs.into(),
            id_text: self.id_text,
            read_accounts: crate::wire::PodU64::new(SegmentV1::read_accounts(&self.segments).unwrap().bits()),
            restrictions: self.restrictions.fixed,
            restrictions_terms_url: self.restrictions.terms_url,
            prohibited_countries: &self.restrictions.prohibited,
            qualified_only_countries: &self.restrictions.qualified_only,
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
    pub(crate) measured_outputs: Vec<crate::MeasuredOutputV1>,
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
            measured_outputs: Vec::new(),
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

    pub(crate) fn id(&self) -> crate::wire::DocumentIdV1 {
        crate::wire::DocumentIdV1 { version: self.version, ..crate::wire::DocumentIdV1::default() }
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let builder = crate::wire::Builder::<crate::InterfaceDoc> {
            id: self.id(),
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
            measured_outputs: &self.measured_outputs,
            reads: &[],
            read_inputs: &[],
            keywords: &self.keywords,
            output_intent_sources: &[],
            pool: &self.pool.bytes,
        };

        builder.build().unwrap()
    }
}

pub(crate) struct IntentFixture {
    pub(crate) intent_inputs: Vec<Text>,
    pub(crate) flags: u8,
    pool: Pool,
}

impl IntentFixture {
    /// 100,000,000 base units from `from` to `to`, with no memo.
    pub(crate) fn token_transfer() -> Self {
        let mut pool = Pool::default();
        let intent_inputs = vec![
            pool.text(&[1; 32]),
            pool.text(&[2; 32]),
            pool.text(&[3; 32]),
            pool.text(&100_000_000u64.to_le_bytes()),
            pool.text(&[0]),
        ];

        Self { intent_inputs, flags: 0, pool }
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let builder = crate::wire::Builder::<crate::IntentDoc> {
            flags: bytemuck::cast([self.flags]),
            intent_inputs: &self.intent_inputs,
            pool: &self.pool.bytes,
        };

        builder.build().unwrap()
    }
}

fn input_ref(index: u8) -> ValueRef {
    ValueRef::Input(Index::new(index))
}

fn input(name: Text, base: crate::BaseType, flags: u8, amount_mint: ValueRef) -> InputV1 {
    let display = match amount_mint.is_none() {
        true => crate::Display::PLAIN,
        false => crate::Display::Amount { mint: amount_mint },
    };

    InputV1 {
        name,
        value_type: crate::wire::Checked::new(crate::ValueType { base, array: false }),
        flags: crate::InputFlags::from_bits(flags),
        display: crate::wire::Checked::new(display),
    }
}

fn narrow(len: usize) -> u16 {
    u16::try_from(len).unwrap()
}
