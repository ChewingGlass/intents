//! For a `stored` kind: its `StoredPart` impl, and `parts`, which splits a `DocumentMut` into the fixed
//! part and each table. The tables keep their counts, so a program changes entries in place, and
//! several at once, with no copy.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use crate::model::{Document, TableField};

pub fn parts(document: &Document) -> TokenStream {
    if !document.stored {
        return TokenStream::new();
    }

    let fixed = &document.fixed;
    let parts = format_ident!("{}Parts", fixed);
    let fields = document.tables().map(|TableField { field, table }| {
        let (ident, entry, docs) = (&field.ident, &table.entry, &field.docs);
        quote! { #(#docs)* pub #ident: &'p mut [#entry], }
    });
    let splits = document.tables().map(|TableField { field, .. }| {
        let ident = &field.ident;
        quote! {
            let crate::wire::SplitTable { entries: #ident, rest, next: at } =
                crate::wire::split_table(rest, at, fixed.#ident)?;
        }
    });
    let names = document.tables().map(|TableField { field, .. }| &field.ident);
    let doc = format!("The fixed part and each table of a `DocumentMut<{fixed}>`, borrowed at once.");

    quote! {
        impl crate::wire::StoredPart for #fixed {}

        #[doc = #doc]
        pub struct #parts<'p> {
            pub fixed: &'p mut #fixed,
            #(#fields)*
        }

        impl<'a> crate::wire::DocumentMut<'a, #fixed> {
            /// The fixed part and each table, which must lie in their canonical order.
            #[inline]
            pub fn parts(&mut self) -> Result<#parts<'_>, crate::SpecError> {
                let (fixed, rest) = self.split()?;
                let at = core::mem::size_of::<#fixed>();
                #(#splits)*
                let _ = (rest, at);

                Ok(#parts { fixed, #(#names),* })
            }
        }
    }
}
