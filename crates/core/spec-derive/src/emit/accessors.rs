//! One accessor for each table, named for the table. A top-level table returns all its entries. A
//! child table returns the run that one parent entry names, and has no accessor for all of them.

use proc_macro2::TokenStream;
use quote::quote;

use super::marker;
use crate::model::{Document, TableField};

pub fn accessors(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let accessors = document.tables().map(|TableField { field, table }| {
        let (ident, entry, docs) = (&field.ident, &table.entry, &field.docs);

        match &table.owned_by {
            None => quote! {
                #(#docs)*
                #[inline]
                pub fn #ident(&self) -> Result<&'a [#entry], crate::SpecError> {
                    self.table(self.fixed().body.#ident)
                }
            },
            Some(owner) => {
                let (parent, parent_field) = (&owner.parent, &owner.field);
                let marker = marker(field, table);

                quote! {
                    #(#docs)*
                    #[inline]
                    pub fn #ident(&self, owner: &#parent) -> Result<&'a [#entry], crate::SpecError> {
                        let run: crate::Range<#marker> = owner.#parent_field;

                        self.resolve(run)
                    }
                }
            }
        }
    });

    quote! {
        impl<'a> crate::document::DocumentView<'a, #fixed> {
            #(#accessors)*
        }
    }
}
