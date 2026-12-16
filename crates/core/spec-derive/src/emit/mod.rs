//! The code that the derive emits, one file for each part.

mod accessors;
mod builder;
mod checks;
mod descriptor;
mod fixed;
mod markers;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use crate::model::{Document, Field, Table};

pub fn document(document: &Document) -> TokenStream {
    let parts = [
        fixed::fixed_part(document),
        markers::markers(document),
        accessors::accessors(document),
        checks::checks(document),
        builder::builder(document),
        descriptor::descriptor(document),
    ];

    quote! { #(#parts)* }
}

/// The marker of a table: the shared one that it names, or the one in the derived `table` module.
fn marker(field: &Field, table: &Table) -> TokenStream {
    match &table.shared_marker {
        Some(path) => quote! { #path },
        None => {
            let marker = marker_name(&field.ident);
            quote! { table::#marker }
        }
    }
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
