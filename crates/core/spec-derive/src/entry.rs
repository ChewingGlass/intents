//! `#[derive(Entry)]`: the name, offset, size and type of each field of a stored struct, such as a
//! table's entry or an account's header, so a layout snapshot lists every stored byte. Consts assert
//! that the fields cover the struct and that its alignment is 1, so a cast of any bytes reads it.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{DeriveInput, Fields, Index, Member};

pub fn entry(item: &DeriveInput) -> syn::Result<TokenStream> {
    let syn::Data::Struct(data) = &item.data else {
        return Err(syn::Error::new(item.span(), "an entry is a struct"));
    };

    let ty = &item.ident;
    let members: Vec<(Member, &syn::Type)> = match &data.fields {
        Fields::Named(named) => named
            .named
            .iter()
            .filter_map(|field| field.ident.clone().map(|ident| (Member::Named(ident), &field.ty)))
            .collect(),
        Fields::Unnamed(unnamed) => (0u32..)
            .zip(&unnamed.unnamed)
            .map(|(index, field)| (Member::Unnamed(Index { index, span: field.span() }), &field.ty))
            .collect(),
        Fields::Unit => Vec::new(),
    };

    let fields = members.iter().map(|(member, field_ty)| {
        let name = quote!(#member).to_string();
        let type_name = quote!(#field_ty).to_string().replace(' ', "").replace(',', ", ").replace(';', "; ");

        quote! {
            crate::wire::EntryField {
                name: #name,
                offset: core::mem::offset_of!(#ty, #member),
                size: core::mem::size_of::<#field_ty>(),
                ty: #type_name,
            },
        }
    });
    let sizes = members.iter().map(|(_, field_ty)| quote! { core::mem::size_of::<#field_ty>() });

    Ok(quote! {
        impl crate::wire::Entry for #ty {
            const FIELDS: &'static [crate::wire::EntryField] = &[#(#fields)*];
        }

        const _: () = assert!(0 #(+ #sizes)* == core::mem::size_of::<#ty>(), "the fields do not cover the entry");
        const _: () = assert!(core::mem::align_of::<#ty>() == 1, "a stored struct has alignment 1");
    })
}
