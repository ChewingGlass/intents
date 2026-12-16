//! The layout descriptor: the name, offset, size and form of each field of the fixed part. The
//! layout snapshot test prints it.

use proc_macro2::TokenStream;
use quote::quote;

use crate::model::{Document, FieldKind};

pub fn descriptor(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let fields = document.fields.iter().map(|field| {
        let (ident, ty, hint) = (&field.ident, &field.ty, field.hint);
        let name = ident.to_string();
        let form = match &field.kind {
            FieldKind::Value => quote! { crate::layout::Form::Value },
            FieldKind::Text { max } => quote! { crate::layout::Form::Text { max: #max } },
            FieldKind::Table(table) => {
                let entry = &table.entry;
                let entry_name = quote!(#entry).to_string();
                let max = &table.max;
                let owners: Vec<String> = table
                    .owners
                    .iter()
                    .map(|owner| {
                        let (parent, parent_field) = (&owner.parent, &owner.field);
                        format!("{}::{}", quote!(#parent), parent_field).replace(' ', "")
                    })
                    .collect();
                let owned_by = match owners.is_empty() {
                    true => quote! { None },
                    false => {
                        let text = owners.join(", ");
                        quote! { Some(#text) }
                    }
                };

                quote! {
                    crate::layout::Form::Table {
                        entry: #entry_name,
                        entry_size: core::mem::size_of::<#entry>(),
                        max: #max,
                        owned_by: #owned_by,
                    }
                }
            }
        };

        quote! {
            crate::layout::FieldLayout {
                name: #name,
                offset: core::mem::offset_of!(#fixed, body.#ident),
                size: core::mem::size_of::<#ty>(),
                form: #form,
                hint: #hint,
            },
        }
    });

    quote! {
        impl #fixed {
            /// The stored layout of the fixed part, one entry for each field, in order.
            pub const LAYOUT: &'static [crate::layout::FieldLayout] = &[
                crate::layout::FieldLayout::value("header", 0, crate::DocumentHeaderV1::LEN),
                #(#fields)*
                crate::layout::FieldLayout::value(
                    "pool",
                    core::mem::offset_of!(#fixed, pool),
                    core::mem::size_of::<crate::PoolRefV1>(),
                ),
                crate::layout::FieldLayout::value("reserved", core::mem::offset_of!(#fixed, reserved), 8),
            ];
        }
    }
}
