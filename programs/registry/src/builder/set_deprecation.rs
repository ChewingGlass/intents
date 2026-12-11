//! `chewing.glass/sdp.registry.deprecate` and `chewing.glass/sdp.registry.undeprecate`: the update authority marks
//! a document deprecated, with an optional replacement and end of life, or clears the mark. A
//! deprecated document still plans, and readers warn its callers. The replacement is a document of
//! the same kind, and for an implementation, of the same interface.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;
use sdp_intents_render::utc_time;

use crate::builder::accounts::{index_address, organization_address, push_instruction, Located};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::Stop;
use crate::builder::text::kind_text;
use crate::{DeprecationChangeV1, IndexUpdate, SetDeprecationArgs};

pub fn set_deprecation(
    build: &mut Build<'_>,
    authority: &Address,
    change: &DeprecationChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.document)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };

    let replacement = change
        .replacement
        .filter(|_| change.deprecated)
        .map(|text| replacement_index(build, &located, text))
        .transpose()?;

    build.output_bytes(kind_text(located.kind).as_bytes())?;

    if change.deprecated {
        let end_of_life = change.end_of_life.filter(|seconds| *seconds != 0).map(utc_time);
        build.output_bytes(end_of_life.as_deref().unwrap_or("none").as_bytes())?;
    }

    let accounts = crate::accounts::UpdateIndex {
        authority: *authority,
        organization: *located.organization.address(),
        index: *located.index.address(),
        replacement,
    };
    let deprecation =
        SetDeprecationArgs { deprecated: change.deprecated, end_of_life: change.end_of_life.unwrap_or(0) };

    let update = IndexUpdate::SetDeprecation(deprecation);

    push_instruction(build, &accounts, &crate::instruction::UpdateIndex { update }.data())
}

/// The replacement's index, of the located document's kind. `update_index` checks its kind and its
/// interface.
fn replacement_index(build: &mut Build<'_>, located: &Located<'_>, text: &[u8]) -> core::result::Result<Address, Stop> {
    let id = DocumentId::unversioned(text)?;
    let organization = organization_address(build, id.organization)?;

    index_address(build, located.kind, &organization, &id.name_hash())
}
