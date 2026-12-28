use intents_spec::wire::Builder;
use intents_spec::wire::{DocumentIdV1, PodU64};
use intents_spec::{CountryCodeV1, ImplementationDoc, RestrictionsV1, SegmentV1, Statement};

use intents_spec::Text;

use super::recipe::Recipe;
use super::Build;
use crate::envelope::Envelope;
use crate::limits;
use crate::resolve::InterfaceMatch;
use crate::restrictions::Draft;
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
    terms_url: Text,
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
        let terms_url = self.restrictions_terms_url().to_owned();
        let terms_url = self.pool.add(terms_url.as_bytes());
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
            terms_url,
        };
        let bytes = crate::limits::written(self.build(&header, &recipe), self.sink)?;
        limits::check(self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        self.sink.is_empty().then_some(bytes)
    }

    fn build(&self, header: &Header, recipe: &Recipe) -> Result<Vec<u8>, Overflow> {
        let countries = self.restriction_countries();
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
            output_accounts: &self.output_accounts,
            implementation_literals: self.literals.entries(),
            names: &self.names,
            implementation_measured_outputs: &self.measurements,
            compute_nodes: &self.compute_nodes,
            computed_outputs: &self.computed_outputs,
            read_bindings: &self.read_bindings,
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
            restrictions: self.restrictions_fixed(),
            restrictions_terms_url: header.terms_url,
            prohibited_countries: &countries.prohibited,
            qualified_only_countries: &countries.qualified_only,
            pool: self.pool.bytes()?,
        };

        builder.build()
    }
}

/// The two country tables of the restrictions hint, in order.
struct Countries {
    prohibited: Vec<CountryCodeV1>,
    qualified_only: Vec<CountryCodeV1>,
}

impl Build<'_, '_> {
    fn restrictions_fixed(&self) -> RestrictionsV1 {
        let Draft::Stated(stated) = &self.restrictions else { return RestrictionsV1::default() };
        let flags = stated.flags;

        RestrictionsV1 {
            statement: Statement::Stated.into(),
            requires_kyc: flags.requires_kyc.into(),
            requires_kyb: flags.requires_kyb.into(),
            geographically_restricted: flags.geographically_restricted.into(),
            protocol_screens: flags.protocol_screens.into(),
            reviewed_at: stated.reviewed_at.into(),
        }
    }

    fn restrictions_terms_url(&self) -> &str {
        match &self.restrictions {
            Draft::Stated(stated) => stated.terms_url.as_deref().unwrap_or_default(),
            Draft::NotStated => "",
        }
    }

    fn restriction_countries(&self) -> Countries {
        match &self.restrictions {
            Draft::Stated(stated) => Countries {
                prohibited: stated.prohibited.iter().copied().collect(),
                qualified_only: stated.qualified_only.iter().copied().collect(),
            },
            Draft::NotStated => Countries { prohibited: Vec::new(), qualified_only: Vec::new() },
        }
    }
}
