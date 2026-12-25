//! The fixed part's asserts: its fields lie in declaration order with no padding, and each table's
//! limit fits a `u8` count. And its `FixedPart` impl, which names the kind, where the pool starts,
//! and the table marked `held`.

use proc_macro2::TokenStream;
use quote::quote;

use crate::model::{Document, TableField};

pub fn fixed_part(document: &Document) -> TokenStream {
    let Document { fixed, kind, .. } = document;
    let pool_start = match document.tables().last() {
        Some(TableField { field, .. }) => {
            let ident = &field.ident;
            quote! { self.#ident.end() }
        }
        None => quote! { core::mem::size_of::<Self>() },
    };

    let mut marked = document.tables().filter(|TableField { table, .. }| table.held);
    let (Some(TableField { field, table }), None) = (marked.next(), marked.next()) else {
        return syn::Error::new(fixed.span(), "a document marks one table `held`").to_compile_error();
    };

    let (held, held_entry) = (&field.ident, &table.entry);
    let field_asserts = field_offsets(document);
    let max_asserts = document.tables().map(|TableField { field, table }| {
        let max = &table.max;
        let message = format!("the limit of `{}` does not fit a u8 count", field.ident);

        quote! { const _: () = assert!(#max <= 255, #message); }
    });

    quote! {
        const _: () = assert!(core::mem::align_of::<#fixed>() == 1);
        const _: () = assert!(size_of::<crate::wire::DocumentView<#fixed>>() == 7 * size_of::<usize>());
        #(#field_asserts)*
        #(#max_asserts)*

        impl crate::wire::document::FixedPart for #fixed {
            const KIND: crate::wire::DocumentKind = crate::wire::DocumentKind::#kind;
            type Held = #held_entry;

            fn pool_start(&self) -> usize {
                #pool_start
            }

            fn held_table(&self) -> crate::Table<#held_entry> {
                self.#held
            }
        }
    }
}

/// Each field starts where the field before it ends, and the last one ends the fixed part.
fn field_offsets(document: &Document) -> Vec<TokenStream> {
    let body = &document.fixed;
    let first = document.fields.first().map(|field| {
        let ident = &field.ident;
        quote! { const _: () = assert!(core::mem::offset_of!(#body, #ident) == 0); }
    });
    let next = document.fields.windows(2).filter_map(|pair| match pair {
        [before, field] => {
            let (before_ident, before_ty, ident) = (&before.ident, &before.ty, &field.ident);

            Some(quote! {
                const _: () = assert!(
                    core::mem::offset_of!(#body, #ident)
                        == core::mem::offset_of!(#body, #before_ident) + core::mem::size_of::<#before_ty>()
                );
            })
        }
        _ => None,
    });
    let last = document.fields.last().map(|field| {
        let (ident, ty) = (&field.ident, &field.ty);
        quote! {
            const _: () = assert!(
                core::mem::size_of::<#body>() == core::mem::offset_of!(#body, #ident) + core::mem::size_of::<#ty>()
            );
        }
    });

    first.into_iter().chain(next).chain(last).collect()
}
