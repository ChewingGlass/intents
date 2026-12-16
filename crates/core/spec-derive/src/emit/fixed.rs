//! The fixed part: the header, the declared body, the pool, and the reserved bytes. The asserts pin
//! the body's fields in declaration order with no padding, and each table's limit to a `u8` count.

use proc_macro2::TokenStream;
use quote::quote;

use crate::model::{Document, TableField};

pub fn fixed_part(document: &Document) -> TokenStream {
    let Document { body, fixed, kind, .. } = document;
    let field_asserts = field_offsets(document);
    let max_asserts = document.tables().map(|TableField { field, table }| {
        let max = &table.max;
        let message = format!("the limit of `{}` does not fit a u8 count", field.ident);

        quote! { const _: () = assert!(#max <= 255, #message); }
    });

    quote! {
        /// The fixed part as it is stored: the header, the body that the declaration states, the
        /// pool, and 8 reserved bytes that the parser requires to be zero.
        #[repr(C)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
        pub struct #fixed {
            pub header: crate::DocumentHeaderV1,
            pub body: #body,
            pub pool: crate::PoolRefV1,
            pub reserved: [u8; 8],
        }

        const _: () = assert!(core::mem::align_of::<#fixed>() == 1);
        const _: () = assert!(core::mem::align_of::<#body>() == 1);
        const _: () = assert!(core::mem::offset_of!(#fixed, body) == crate::DocumentHeaderV1::LEN);
        const _: () = assert!(
            core::mem::offset_of!(#fixed, pool) == crate::DocumentHeaderV1::LEN + core::mem::size_of::<#body>()
        );
        const _: () = assert!(
            core::mem::offset_of!(#fixed, reserved)
                == core::mem::offset_of!(#fixed, pool) + core::mem::size_of::<crate::PoolRefV1>()
        );
        const _: () = assert!(core::mem::size_of::<#fixed>() == core::mem::offset_of!(#fixed, reserved) + 8);
        #(#field_asserts)*
        #(#max_asserts)*

        impl crate::document::FixedPart for #fixed {
            const KIND: crate::DocumentKind = crate::DocumentKind::#kind;

            fn pool(&self) -> crate::PoolRefV1 {
                self.pool
            }
        }
    }
}

/// Each field starts where the field before it ends, and the last one ends the body.
fn field_offsets(document: &Document) -> Vec<TokenStream> {
    let body = &document.body;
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
