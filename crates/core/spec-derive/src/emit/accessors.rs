//! One accessor for each table, named for what it returns. A top-level table returns all its
//! entries. A child table returns the run that one parent entry names, one accessor for each parent
//! field, and has no accessor for all its entries.

use proc_macro2::TokenStream;
use quote::quote;

use super::marker;
use crate::model::{Document, Field, Owner, Table, TableField};

pub fn accessors(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let accessors = document.tables().flat_map(|TableField { field, table }| match table.owners.is_empty() {
        true => vec![whole_table(fixed, field, table)],
        false => table.owners.iter().map(|owner| owned_run(field, table, owner)).collect(),
    });

    quote! {
        impl<'a> crate::wire::document::DocumentView<'a, #fixed> {
            #(#accessors)*
        }
    }
}

fn whole_table(fixed: &syn::Ident, field: &Field, table: &Table) -> TokenStream {
    let (ident, entry, docs, marker) = (&field.ident, &table.entry, &field.docs, marker(&field.ident));

    quote! {
        #(#docs)*
        #[inline]
        pub fn #ident(&self) -> Result<&'a [#entry], crate::SpecError> {
            <#marker as crate::TableOf<#fixed>>::entries(self)
        }
    }
}

fn owned_run(field: &Field, table: &Table, owner: &Owner) -> TokenStream {
    let (entry, docs, marker) = (&table.entry, &field.docs, marker(&field.ident));
    let (parent, parent_field) = (&owner.parent, &owner.field);
    let accessor = owner.accessor.as_ref().unwrap_or(&field.ident);

    quote! {
        #(#docs)*
        #[inline]
        pub fn #accessor(&self, owner: &#parent) -> Result<&'a [#entry], crate::SpecError> {
            let run: crate::Range<#marker> = owner.#parent_field;

            self.resolve(run)
        }
    }
}
