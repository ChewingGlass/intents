//! The builder. It has one field for each declared field, so a writer that leaves one out does not
//! compile. It lays out the tables in declaration order and the pool after them. `write_head`
//! writes in place, so a program can build a document without an allocation.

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

    let entry_lens = document.tables().map(|table_field| {
        let (ident, entry) = (&table_field.field.ident, &table_field.table.entry);
        quote! { .saturating_add(core::mem::size_of_val::<[#entry]>(self.#ident)) }
    });

    let doc = format!("`layout::Builder<{fixed}>`: each declared field but the frame. Each `Text` names `pool`.");

    quote! {
        #[doc = #doc]
        pub struct #builder<'b> {
            #(#fields)*
            pub pool: &'b [u8],
        }

        impl #builder<'_> {
            /// The length of the fixed part and the tables, where the pool starts.
            pub fn head_len(&self) -> usize {
                core::mem::size_of::<#fixed>() #(#entry_lens)*
            }

            /// Writes the fixed part and the tables into `head`, which holds [`Self::head_len`]
            /// bytes. The pool follows `head` in the document, and no allocation occurs.
            pub fn write_head(&self, head: &mut [u8]) -> Result<(), crate::layout::Overflow> {
                let mut writer = crate::layout::Writer::new::<#fixed>(head);
                let header = crate::DocumentHeaderV1::default();
                let pool = crate::PoolRefV1::default();
                let fixed = #fixed { header, pool, reserved: crate::layout::Reserved::ZERO, #(#fills)* };
                let pool = writer.pool(self.pool.len())?;
                let header = writer.header(crate::DocumentKind::#kind, self.pool.len())?;

                writer.finish(&#fixed { header, pool, ..fixed })
            }

            /// The document's bytes, or the first value that does not fit its field.
            #[cfg(not(target_os = "solana"))]
            pub fn build(&self) -> Result<alloc::vec::Vec<u8>, crate::layout::Overflow> {
                let mut bytes = alloc::vec![0; self.head_len()];
                self.write_head(&mut bytes)?;
                bytes.extend_from_slice(self.pool);

                Ok(bytes)
            }
        }

        impl crate::layout::Buildable for #fixed {
            type Builder<'b> = #builder<'b>;
        }
    }
}
