//! `#[derive(Document)]`: a document kind's stored layout from one declaration.
//!
//! The declaration is the body of the fixed part. Each field is a value, a `Text` with
//! `#[text(max = ..)]`, or a `Table<Entry>` with `#[table(max = ..)]`. `hint` marks a client hint,
//! `owned_by = Parent::field` marks a child table, and `marker = ..` names a marker that another
//! kind shares. The derive emits the fixed part, its layout asserts, the table markers, the table
//! accessors, the layout and limit checks, the offchain builder and a layout descriptor.
//!
//! The generated code names items of `intents-spec` by `crate::`, so only that crate can use it.

mod emit;
mod model;

use proc_macro::TokenStream;
use syn::{parse_macro_input, DeriveInput};

#[proc_macro_derive(Document, attributes(document, text, table, hint))]
pub fn derive_document(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);

    match model::Document::parse(&input) {
        Ok(document) => emit::document(&document).into(),
        Err(error) => error.to_compile_error().into(),
    }
}
