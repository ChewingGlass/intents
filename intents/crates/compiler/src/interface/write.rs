use sdp_intents_spec::wire::{
    DocumentKind, InputKindV1, InterfaceDocV1, InterfaceSuggestionsV1, LandedOutputV1, LiteralV1, OutputV1, PoolRefV1,
};

use sdp_intents_spec::{Address, Interface};

use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::Envelope;
use crate::limits;
use crate::writer::Writer;

use super::{Build, Document, SuggestionTables};
impl Build {
    pub(super) fn write(&mut self, envelope: &Envelope, display: &[u8], document: Document<'_>) -> Option<Vec<u8>> {
        let name = self.pool.add(envelope.id.name.as_bytes());
        let display = self.pool.add(display);
        let outputs: Vec<OutputV1> = document
            .outputs
            .iter()
            .map(|output| {
                OutputV1::new(self.pool.add(output.name.as_bytes()), output.shape.value_type, output.shape.optional)
            })
            .collect();
        limits::check(&mut self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let landed: Vec<LandedOutputV1> = document
            .landed
            .iter()
            .zip(document.landed_mints)
            .map(|(output, mint)| LandedOutputV1 {
                name: self.pool.add(output.name.as_bytes()),
                value_type: output.shape.value_type.into(),
                amount_mint: *mint,
            })
            .collect();
        limits::check(&mut self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let SuggestionTables { kinds, suggestions } = self.suggestion_tables(&document);
        let keywords: Vec<PoolRefV1> =
            document.keywords.iter().map(|keyword| self.pool.add(keyword.as_bytes())).collect();
        limits::check(&mut self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let mut writer = Writer::new::<InterfaceDocV1>();
        let fixed = InterfaceDocV1 {
            id: envelope.document_id,
            name,
            display,
            inputs: writer.table(document.inputs),
            outputs: writer.table(&outputs),
            post_conditions: writer.table(document.post_conditions),
            addresses: writer.addresses(&self.addresses),
            literals: writer.table::<LiteralV1>(&document.sources.literals),
            output_amount_mints: writer.table(document.output_mints),
            landed_outputs: writer.table(&landed),
            suggestions: InterfaceSuggestionsV1 { input_kinds: writer.table(&kinds), ..suggestions },
            reads: writer.table(&document.sources.reads),
            read_inputs: writer.table(&document.sources.read_inputs),
            input_sources: writer.table(&document.sources.input_sources),
            keywords: writer.table(&keywords),
            witness_sources: writer.table(&document.sources.witness_sources),
            intent_checks: writer.table(document.intent_checks),
            flags: document.flags,
            ..InterfaceDocV1::default()
        };
        let fixed = InterfaceDocV1 { pool: writer.pool(&self.pool), ..fixed };

        let header = writer.header(DocumentKind::Interface);
        let bytes = limits::written(writer.finish(&InterfaceDocV1 { header, ..fixed }), &mut self.sink)?;
        limits::check(&mut self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        match Interface::parse(&bytes) {
            Ok(interface) => limits::check_spec(sdp_intents_spec::limits::check_interface(&interface), &mut self.sink),
            Err(error) => self.sink.push(Diagnostic::new(
                Code::Internal,
                "",
                format!("the compiled interface does not parse: {error}"),
            )),
        }

        self.sink.is_empty().then_some(bytes)
    }

    pub(super) fn suggestion_tables(&mut self, document: &Document<'_>) -> SuggestionTables {
        // The pool is laid out once, so the suggestions' texts join it before the writer starts.
        let kinds: Vec<InputKindV1> = document
            .input_kinds
            .iter()
            .map(|(input, kind)| InputKindV1 { input: *input, kind: self.pool.add(kind.as_bytes()) })
            .collect();
        let suggestions = match document.suggestions {
            Some(suggestion) => InterfaceSuggestionsV1 {
                owner: Address(suggestion.owner),
                name: self.pool.add(suggestion.name.as_bytes()),
                ..InterfaceSuggestionsV1::default()
            },
            None => InterfaceSuggestionsV1::default(),
        };
        limits::check(&mut self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        SuggestionTables { kinds, suggestions }
    }
}
