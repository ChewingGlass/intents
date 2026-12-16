use intents_spec::layout::Builder;
use intents_spec::wire::{InputKindV1, InterfaceDoc, LandedOutputV1, OutputV1};
use intents_spec::{Address, Interface, Text};

use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::Envelope;
use crate::limits;
use crate::writer::Overflow;

use super::{Build, Document, SuggestionTables};

/// The entries whose texts the pool holds. The pool is laid out once, so every text joins it
/// before the builder runs.
struct PooledEntries {
    name: Text,
    display: Text,
    outputs: Vec<OutputV1>,
    landed: Vec<LandedOutputV1>,
    suggestions: SuggestionTables,
    keywords: Vec<Text>,
}

impl Build {
    pub(super) fn write(&mut self, envelope: &Envelope, display: &[u8], document: Document<'_>) -> Option<Vec<u8>> {
        let pooled = self.pooled_entries(envelope, display, &document);
        let bytes = limits::written(self.build(envelope, &document, &pooled), &mut self.sink)?;
        limits::check(&mut self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        match Interface::parse(&bytes) {
            Ok(interface) => limits::check_spec(interface.check_limits(), &mut self.sink),
            Err(error) => self.sink.push(Diagnostic::new(
                Code::Internal,
                "",
                format!("the compiled interface does not parse: {error}"),
            )),
        }

        self.sink.is_empty().then_some(bytes)
    }

    fn build(&self, envelope: &Envelope, document: &Document<'_>, pooled: &PooledEntries) -> Result<Vec<u8>, Overflow> {
        let builder = Builder::<InterfaceDoc> {
            id: envelope.document_id,
            name: pooled.name,
            display: pooled.display,
            flags: document.flags,
            inputs: document.inputs,
            outputs: &pooled.outputs,
            post_conditions: document.post_conditions,
            addresses: self.addresses.entries()?,
            literals: &document.sources.literals,
            input_sources: &document.sources.input_sources,
            suggestions_owner: pooled.suggestions.owner,
            suggestions_name: pooled.suggestions.name,
            input_kinds: &pooled.suggestions.kinds,
            landed_outputs: &pooled.landed,
            reads: &document.sources.reads,
            read_inputs: &document.sources.read_inputs,
            keywords: &pooled.keywords,
            witness_sources: &document.sources.witness_sources,
            intent_checks: document.intent_checks,
            pool: self.pool.bytes()?,
        };

        builder.build()
    }

    fn pooled_entries(&mut self, envelope: &Envelope, display: &[u8], document: &Document<'_>) -> PooledEntries {
        let name = self.pool.add(envelope.id.name.as_bytes());
        let display = self.pool.add(display);
        let outputs: Vec<OutputV1> = document
            .outputs
            .iter()
            .zip(document.output_mints)
            .map(|(output, mint)| {
                let name = self.pool.add(output.name.as_bytes());

                OutputV1::new(name, output.shape.value_type, output.shape.optional, super::read::stated_display(*mint))
            })
            .collect();
        let landed: Vec<LandedOutputV1> = document
            .landed
            .iter()
            .zip(document.landed_mints)
            .map(|(output, mint)| LandedOutputV1 {
                name: self.pool.add(output.name.as_bytes()),
                value_type: output.shape.value_type.into(),
                display: super::read::stated_display(*mint).into(),
            })
            .collect();
        let suggestions = self.suggestion_tables(document);
        let keywords = document.keywords.iter().map(|keyword| self.pool.add(keyword.as_bytes())).collect();
        limits::check(&mut self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        PooledEntries { name, display, outputs, landed, suggestions, keywords }
    }

    fn suggestion_tables(&mut self, document: &Document<'_>) -> SuggestionTables {
        let kinds: Vec<InputKindV1> = document
            .input_kinds
            .iter()
            .map(|(input, kind)| InputKindV1 { input: *input, kind: self.pool.add(kind.as_bytes()) })
            .collect();
        let (owner, name) = match document.suggestions {
            Some(suggestion) => (Address(suggestion.owner), self.pool.add(suggestion.name.as_bytes())),
            None => (Address::default(), Text::default()),
        };

        SuggestionTables { kinds, owner, name }
    }
}
