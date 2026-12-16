//! The offchain builder. It has one field for each declared field, so a writer that leaves one out
//! does not compile. It lays out the tables in declaration order and the pool after them.

use proc_macro2::TokenStream;
use quote::quote;

use crate::model::{Document, FieldKind};

pub fn builder(document: &Document) -> TokenStream {
    let Document { kind, fixed, builder, .. } = document;
    let fields = document.declared().map(|field| {
        let (ident, ty, docs) = (&field.ident, &field.ty, &field.docs);

        match &field.kind {
            FieldKind::Table(table) => {
                let entry = &table.entry;
                quote! { #(#docs)* pub #ident: &'b [#entry], }
            }
            FieldKind::Value | FieldKind::Text { .. } => quote! { #(#docs)* pub #ident: #ty, },
        }
    });
    let fills = document.declared().map(|field| {
        let ident = &field.ident;
        let label = format!("the count of the {} table", super::label(ident));

        match &field.kind {
            FieldKind::Table(_) => quote! { #ident: writer.table(self.#ident, #label)?, },
            FieldKind::Value | FieldKind::Text { .. } => quote! { #ident: self.#ident, },
        }
    });

    let doc = format!("`layout::Builder<{fixed}>`: each declared field but the frame. Each `Text` names `pool`.");

    quote! {
        #[doc = #doc]
        #[cfg(not(target_os = "solana"))]
        pub struct #builder<'b> {
            #(#fields)*
            pub pool: &'b [u8],
        }

        #[cfg(not(target_os = "solana"))]
        impl #builder<'_> {
            /// The document's bytes, or the first value that does not fit its field.
            pub fn build(&self) -> Result<alloc::vec::Vec<u8>, crate::layout::Overflow> {
                let mut writer = crate::layout::Writer::new::<#fixed>();
                let header = crate::DocumentHeaderV1::default();
                let pool = crate::PoolRefV1::default();
                let fixed = #fixed { header, pool, reserved: crate::layout::Reserved::ZERO, #(#fills)* };
                let pool = writer.pool(self.pool)?;
                let header = writer.header(crate::DocumentKind::#kind)?;

                Ok(writer.finish(&#fixed { header, pool, ..fixed }))
            }
        }

        #[cfg(not(target_os = "solana"))]
        impl crate::layout::Buildable for #fixed {
            type Builder<'b> = #builder<'b>;
        }
    }
}
