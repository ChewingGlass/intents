//! The `TableOf` impl that finds each table by its marker. `crate::layout` declares the markers,
//! because an entry type that two kinds share names its table by one marker.

use proc_macro2::TokenStream;
use quote::quote;

use super::marker;
use crate::model::{Document, TableField};

pub fn markers(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let impls = document.tables().map(|TableField { field, table }| {
        let marker = marker(&field.ident);
        let (ident, entry) = (&field.ident, &table.entry);

        quote! {
            impl crate::TableOf<#fixed> for #marker {
                type Entry = #entry;

                fn table(fixed: &#fixed) -> crate::Table<#entry> {
                    fixed.body.#ident
                }
            }
        }
    });

    quote! { #(#impls)* }
}
