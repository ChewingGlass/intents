//! The code that `#[document]` emits, one file for each part.

mod accessors;
mod builder;
mod checks;
mod descriptor;
mod fixed;
mod markers;
mod parts;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use crate::model::{is_declaration_attribute, Document};

pub fn document(document: &Document, item: syn::DeriveInput) -> TokenStream {
    let parts = [
        body(item),
        fixed::fixed_part(document),
        markers::markers(document),
        accessors::accessors(document),
        checks::checks(document),
        builder::builder(document),
        descriptor::descriptor(document),
        parts::parts(document),
    ];

    quote! { #(#parts)* }
}

/// The declared struct as the `repr(C)` Pod fixed part, without the attributes that only the
/// declaration reads.
fn body(mut item: syn::DeriveInput) -> TokenStream {
    if let syn::Data::Struct(data) = &mut item.data {
        data.fields.iter_mut().for_each(|field| field.attrs.retain(|attribute| !is_declaration_attribute(attribute)));
    }

    quote! {
        #[repr(C)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
        #item
    }
}

/// The marker of a table, `crate::wire::ReadInputs` for the table `read_inputs`.
fn marker(table: &Ident) -> TokenStream {
    let marker = marker_name(table);

    quote! { crate::wire::#marker }
}

/// `ReadInputs` for the field `read_inputs`.
fn marker_name(field: &Ident) -> Ident {
    let camel: String = field
        .to_string()
        .split('_')
        .flat_map(|word| {
            let mut letters = word.chars();
            letters.next().map(|first| first.to_ascii_uppercase()).into_iter().chain(letters)
        })
        .collect();

    format_ident!("{camel}")
}

/// `read inputs` for the field `read_inputs`, as a limit names the counted things.
fn label(field: &Ident) -> String {
    field.to_string().replace('_', " ")
}
