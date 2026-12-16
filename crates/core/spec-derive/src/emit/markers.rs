//! A marker for each table that declares none, and the `TableOf` impl that finds each table.

use proc_macro2::TokenStream;
use quote::quote;

use super::{marker, marker_name};
use crate::model::{Document, TableField};

pub fn markers(document: &Document) -> TokenStream {
    let fixed = &document.fixed;
    let declared = document.tables().filter(|table_field| table_field.table.shared_marker.is_none()).map(
        |TableField { field, .. }| {
            let name = marker_name(&field.ident);
            let doc = format!("The marker of the table `{}`.", field.ident);

            quote! {
                #[doc = #doc]
                #[repr(C)]
                #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
                pub struct #name;
            }
        },
    );
    let impls = document.tables().map(|TableField { field, table }| {
        let marker = marker(field, table);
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

    quote! {
        /// The markers of the tables of this kind. A `Range` or an `Index` names its table by one.
        pub mod table {
            #(#declared)*
        }

        #(#impls)*
    }
}
