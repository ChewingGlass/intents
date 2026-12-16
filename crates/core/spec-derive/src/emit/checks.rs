//! The layout check that `publish` runs, and the limit check of each table and text.

use proc_macro2::TokenStream;
use quote::quote;

use super::label;
use crate::model::{Document, FieldKind};

pub fn checks(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let tables = document.tables().map(|table_field| &table_field.field.ident);
    let texts = document.texts().map(|field| &field.ident);
    let bounds = document.fields.iter().filter_map(|field| {
        let ident = &field.ident;

        match &field.kind {
            FieldKind::Value => None,
            FieldKind::Text { max } => {
                let label = format!("bytes of the {}", label(ident));
                Some(quote! { crate::limits::Bound::text(#label, &fixed.body.#ident, #max) })
            }
            FieldKind::Table(table) => {
                let (label, max) = (label(ident), &table.max);
                Some(quote! { crate::limits::Bound::table(#label, fixed.body.#ident.count(), #max) })
            }
        }
    });

    quote! {
        impl<'a> crate::document::DocumentView<'a, #fixed> {
            /// Checks the canonical layout of `layout::canonical`, so that one document has one
            /// encoding.
            pub(crate) fn check_layout(&self) -> Result<(), crate::SpecError> {
                let fixed = self.fixed();
                let end = core::mem::size_of::<#fixed>();
                #(let end = crate::layout::follow(end, fixed.body.#tables)?;)*

                self.check_canonical_end(end, &[#(fixed.body.#texts),*], &fixed.reserved)
            }

            /// Checks each table and text against its limit (`DESIGN.md`, 4.9).
            pub fn check_limits(&self) -> Result<(), crate::limits::LimitError> {
                let fixed = self.fixed();
                #(#bounds.check()?;)*

                crate::limits::Bound::pool(&fixed.pool).check()
            }
        }
    }
}
