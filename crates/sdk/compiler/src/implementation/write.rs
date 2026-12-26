use intents_spec::wire::Builder;
use intents_spec::wire::{DocumentIdV1, PodU64};
use intents_spec::{ImplementationDoc, SegmentV1};

use intents_spec::Text;

use super::recipe::Recipe;
use super::Build;
use crate::envelope::Envelope;
use crate::limits;
use crate::resolve::InterfaceMatch;
use crate::writer::Overflow;

/// The fixed part's values that are not tables.
struct Header {
    id: DocumentIdV1,
    implements: DocumentIdV1,
    cluster: intents_spec::Address,
    name: Text,
    message: Text,
    url: Text,
    id_text: Text,
}

impl Build<'_, '_> {
    pub(super) fn write(
        &mut self,
        envelope: &Envelope,
        implements: &InterfaceMatch<'_>,
        message: &[u8],
        recipe: Recipe,
        cluster: intents_spec::Address,
    ) -> Option<Vec<u8>> {
        let name = self.pool.add(envelope.id.name.as_bytes());
        let message = self.pool.add(message);
        let url = self.pool.add(&recipe.url);
        let id_text = intents_spec::wire::id_text(&envelope.id.organization, &envelope.id.name, &envelope.version);
        limits::check(self.sink, "", "bytes in the id text", id_text.len(), limits::TEMPLATE_BYTES);
        let id_text = self.pool.add(id_text.as_bytes());
        limits::check(self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let interface = implements.interface.document_id;
        let header = Header {
            id: envelope.document_id,
            implements: DocumentIdV1 { version: implements.lowest, ..interface },
            cluster,
            name,
            message,
            url,
            id_text,
        };
        let bytes = crate::limits::written(self.build(&header, &recipe), self.sink)?;
        limits::check(self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        self.sink.is_empty().then_some(bytes)
    }

    fn build(&self, header: &Header, recipe: &Recipe) -> Result<Vec<u8>, Overflow> {
        let builder = Builder::<ImplementationDoc> {
            id: header.id,
            implements: header.implements,
            cluster: header.cluster,
            recipe_kind: recipe.kind.into(),
            name: header.name,
            message: header.message,
            url: header.url,
            applies_checks: &self.applies,
            applies_messages: self.applies_messages(),
            implementation_post_conditions: &self.post_conditions,
            implementation_addresses: self.addresses.entries()?,
            accounts: &self.accounts,
            seeds: &self.seeds,
            instructions: &self.instructions,
            instruction_accounts: &self.instruction_accounts,
            segments: &self.segments,
            output_bindings: &self.output_bindings,
            implementation_literals: self.literals.entries(),
            names: &self.names,
            landed: &self.landed,
            compute_nodes: &self.compute_nodes,
            computed_outputs: &self.computed_outputs,
            read_bindings: &self.read_bindings,
            funder_slots: &self.funder_slots,
            account_kinds: &self.account_kinds,
            authorities: &self.authorities,
            stated_signers: self.stated_signers.unwrap_or_default(),
            implementation_inputs: &self.own_inputs,
            implementation_input_kinds: &self.own_input_kinds,
            implementation_input_sources: &self.own_input_sources,
            implementation_read_inputs: &self.read_inputs,
            shielded: recipe.shielded.unwrap_or_default(),
            runs: self.runs.into(),
            id_text: header.id_text,
            read_accounts: PodU64::new(
                SegmentV1::read_accounts(&self.segments).map_err(|_| Overflow("segments"))?.bits(),
            ),
            pool: self.pool.bytes()?,
        };

        builder.build()
    }
}
