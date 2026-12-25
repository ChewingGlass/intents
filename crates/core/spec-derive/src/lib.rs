//! `#[document(kind = ..)]`: a document kind's stored layout from one declaration.
//!
//! The declaration is the body of the fixed part. Each field is a value, a `Text` with
//! `#[text(max = ..)]`, or a `Table<Entry>` with `#[table(max = ..)]`. `hint` marks a client hint,
//! `held` marks the one table that the view finds when it reads the document, and `owned_by` names
//! the parent fields whose ranges point into a child table. The attribute
//! emits the body as a `repr(C)` Pod struct, the fixed part `<Kind>DocV1`, its layout asserts, the
//! table accessors, the layout and limit checks, the offchain builder `<Kind>Builder`, and a layout
//! descriptor.
//!
//! A table's marker is `crate::wire::<Table>`, by the table's name, so a kind that holds a table
//! of the same name shares the marker. The generated code names items of `intents-spec` by
//! `crate::`, so only that crate can use it.

mod emit;
mod entry;
mod model;

use proc_macro::TokenStream;
use syn::{parse_macro_input, DeriveInput};

#[proc_macro_attribute]
pub fn document(arguments: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as DeriveInput);

    match model::Document::parse(arguments.into(), &item) {
        Ok(document) => emit::document(&document, item).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_derive(Entry, attributes(text))]
pub fn derive_entry(item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as DeriveInput);

    entry::entry(&item).unwrap_or_else(syn::Error::into_compile_error).into()
}
