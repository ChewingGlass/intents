//! `#[document(kind = ..)]`: a document kind's stored layout from one declaration.
//!
//! The declaration is the body of the fixed part. Each field is a value, a `Text` with
//! `#[text(max = ..)]`, or a `Table<Entry>` with `#[table(max = ..)]`. `hint` marks a client hint,
//! and `owned_by` names the parent fields whose ranges point into a child table. The attribute
//! emits the body as a `repr(C)` Pod struct, the fixed part `<Kind>DocV1`, its layout asserts, the
//! table accessors, the layout and limit checks, the offchain builder `<Kind>Builder`, and a layout
//! descriptor.
//!
//! A table's marker is `crate::layout::<Table>`, by the table's name, so a kind that holds a table
//! of the same name shares the marker. The generated code names items of `intents-spec` by
//! `crate::`, so only that crate can use it.

mod emit;
mod model;
mod wire_enum;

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

/// `#[wire_enum(payload = N)]` on an enum whose variants state their kind codes. See `wire_enum.rs`.
#[proc_macro_attribute]
pub fn wire_enum(arguments: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as DeriveInput);

    wire_enum::wire_enum(arguments.into(), item).unwrap_or_else(|error| error.to_compile_error()).into()
}
