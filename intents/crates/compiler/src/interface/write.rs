use sdp_intents_spec::wire::{
    DocumentKind, InputKindV1, InterfaceDocV1, InterfaceExtensionV1, InterfaceIntentChecksV1, InterfaceKeywordsV1,
    InterfaceLandedV1, InterfaceSourcesV1, InterfaceSuggestionsV1, InterfaceWitnessesV1, LandedOutputV1, LiteralV1,
    OutputV1, PoolRefV1, ValueRefV1,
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
            pool: writer.pool(&self.pool),
            flags: document.flags,
            ..InterfaceDocV1::default()
        };

        write_extensions(&mut writer, &document, &landed, SuggestionTables { kinds, suggestions }, &keywords);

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

fn write_sources(writer: &mut Writer, sources: &super::sources::SourceTables) {
    let fixed = InterfaceSourcesV1 {
        reads: writer.table(&sources.reads),
        read_inputs: writer.table(&sources.read_inputs),
        input_sources: writer.table(&sources.input_sources),
    };

    writer.sources(&fixed);
}

fn write_extensions(
    writer: &mut Writer,
    document: &Document<'_>,
    landed: &[LandedOutputV1],
    suggestions: SuggestionTables,
    keywords: &[PoolRefV1],
) {
    // A reader of spec 1.13 expects every part of the extension, so an optional output writes each,
    // and so does a field of spec 1.14.
    let optional_outputs = document.outputs.iter().any(|output| output.shape.optional) || document.latest;
    let displays_outputs =
        !landed.is_empty() || document.output_mints.iter().any(|mint| *mint != ValueRefV1::default());
    let sourced = optional_outputs
        || document.guarantees
        || document.nested
        || !document.sources.is_empty()
        || document.inputs.iter().any(|input| !input.affects());
    let suggests = document.suggestions.is_some() || !document.input_kinds.is_empty() || sourced;

    if displays_outputs || suggests {
        let extension = InterfaceExtensionV1 { output_amount_mints: writer.table(document.output_mints) };
        writer.extension(&extension);
    }

    if !landed.is_empty() || suggests {
        let extension = InterfaceLandedV1 { landed_outputs: writer.table(landed) };
        writer.landed(&extension);
    }

    if suggests {
        let fixed = InterfaceSuggestionsV1 { input_kinds: writer.table(&suggestions.kinds), ..suggestions.suggestions };
        writer.suggestions(&fixed);
    }

    if sourced {
        write_sources(writer, document.sources);
    }

    if document.guarantees || optional_outputs {
        let keywords = writer.table(keywords);
        writer.keywords(&InterfaceKeywordsV1 { keywords });
    }

    if document.nested || optional_outputs {
        let witness_sources = writer.table(&document.sources.witness_sources);
        writer.witnesses(&InterfaceWitnessesV1 { witness_sources });
    }

    if !document.intent_checks.is_empty() || optional_outputs {
        let intent_checks = writer.table(document.intent_checks);
        writer.intent_checks(&InterfaceIntentChecksV1 { intent_checks });
    }

    if optional_outputs {
        writer.optional_outputs();
    }

    if document.latest {
        writer.raise_minor(sdp_intents_spec::wire::LITERAL_MINTS_MINOR.max(sdp_intents_spec::wire::INPUT_RANK_MINOR));
    }
}
