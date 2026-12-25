//! The `TableOf` impl that finds each table by its marker: the table marked `held` from the view, any
//! other from the fixed part. `crate::wire` declares the markers, because an entry type that two kinds
//! share names its table by one marker.

use proc_macro2::TokenStream;
use quote::quote;

use super::marker;
use crate::model::{Document, TableField};

pub fn markers(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let impls = document.tables().map(|TableField { field, table }| {
        let marker = marker(&field.ident);
        let (ident, entry) = (&field.ident, &table.entry);
        let entries = match table.held {
            true => quote! { Ok(view.held()) },
            false => quote! { view.table(view.fixed().#ident) },
        };

        quote! {
            impl crate::TableOf<#fixed> for #marker {
                type Entry = #entry;

                #[inline]
                fn entries<'a>(view: &crate::wire::DocumentView<'a, #fixed>) -> Result<&'a [#entry], crate::SpecError> {
                    #entries
                }
            }
        }
    });

    quote! { #(#impls)* }
}
