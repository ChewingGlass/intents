//! `#[wire_enum(payload = N)]`: a tagged union stored as a kind byte and an `N`-byte payload. Each
//! variant states its kind code as its discriminant, and its fields lie in the payload in order,
//! with zeros after them. The attribute emits the enum, the stored form `<Enum>V1`, the decoder, the
//! encoder, and an assert that each variant fits the payload.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Expr, Ident, LitInt, Type, Variant};

pub fn wire_enum(arguments: TokenStream, mut item: DeriveInput) -> syn::Result<TokenStream> {
    let payload = parse_payload(arguments)?;
    let Data::Enum(data) = &mut item.data else {
        return Err(syn::Error::new(item.span(), "a wire enum is an enum"));
    };

    let variants = data.variants.iter_mut().map(StoredVariant::take).collect::<syn::Result<Vec<_>>>()?;
    let (name, stored) = (&item.ident, format_ident!("{}V1", item.ident));
    let fits = variants.iter().map(|variant| {
        let types = variant.types();
        let message = format!("`{}` does not fit the payload", variant.ident);

        quote! { const _: () = assert!(0 #(+ <#types as crate::layout::WirePart>::LEN)* <= #payload, #message); }
    });
    let decodes = variants.iter().map(|variant| variant.decode(name));
    let encodes = variants.iter().map(|variant| variant.encode(name));
    let doc = format!("[`{name}`] as it is stored: its kind code, then its fields, then zeros.");

    Ok(quote! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #item

        #[doc = #doc]
        #[repr(C)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
        pub struct #stored {
            kind: u8,
            payload: [u8; #payload],
        }

        #(#fits)*

        impl #stored {
            /// The stored value, or `BadCode` for an unknown kind or a payload byte past the fields
            /// that is not zero.
            pub fn decode(&self) -> Result<#name, crate::SpecError> {
                let mut reader = crate::layout::PayloadReader::new(&self.payload);
                let decoded = match self.kind {
                    #(#decodes)*
                    _ => return Err(crate::SpecError::BadCode),
                };
                reader.finish()?;

                Ok(decoded)
            }
        }

        impl From<#name> for #stored {
            fn from(value: #name) -> Self {
                let mut payload = [0; #payload];
                let mut writer = crate::layout::PayloadWriter::new(&mut payload);
                let kind = match value {
                    #(#encodes)*
                };

                Self { kind, payload }
            }
        }
    })
}

fn parse_payload(arguments: TokenStream) -> syn::Result<LitInt> {
    let mut payload = None;
    let parser = syn::meta::parser(|meta| match meta.path.is_ident("payload") {
        true => {
            payload = Some(meta.value()?.parse::<LitInt>()?);
            Ok(())
        }
        false => Err(meta.error("expected `payload = ..`")),
    });
    syn::parse::Parser::parse2(parser, arguments)?;

    payload.ok_or_else(|| syn::Error::new(proc_macro2::Span::call_site(), "`#[wire_enum(payload = ..)]` is missing"))
}

/// One variant: its name, its kind code, and its fields in payload order.
struct StoredVariant {
    ident: Ident,
    code: Expr,
    fields: Vec<VariantField>,
}

/// A field's name, or `None` in a tuple variant, and its type.
struct VariantField {
    ident: Option<Ident>,
    ty: Type,
}

impl StoredVariant {
    /// Reads the variant and takes its discriminant, which the emitted enum does not keep.
    fn take(variant: &mut Variant) -> syn::Result<Self> {
        let code = variant.discriminant.take().map(|(_, code)| code);
        let code = code.ok_or_else(|| syn::Error::new(variant.span(), "a variant states its kind code"))?;
        let fields = variant
            .fields
            .iter()
            .map(|field| VariantField { ident: field.ident.clone(), ty: field.ty.clone() })
            .collect();

        Ok(Self { ident: variant.ident.clone(), code, fields })
    }

    fn types(&self) -> impl Iterator<Item = &Type> {
        self.fields.iter().map(|field| &field.ty)
    }

    fn names(&self) -> Vec<Ident> {
        (0..self.fields.len()).map(|position| format_ident!("field_{position}")).collect()
    }

    fn named(&self) -> bool {
        self.fields.iter().any(|field| field.ident.is_some())
    }

    fn decode(&self, name: &Ident) -> TokenStream {
        let (ident, code) = (&self.ident, &self.code);
        let parts = self.fields.iter().map(|_| quote! { reader.part()? });
        let idents = self.fields.iter().filter_map(|field| field.ident.as_ref());

        match (self.fields.is_empty(), self.named()) {
            (true, _) => quote! { #code => #name::#ident, },
            (false, true) => quote! { #code => #name::#ident { #(#idents: #parts),* }, },
            (false, false) => quote! { #code => #name::#ident(#(#parts),*), },
        }
    }

    fn encode(&self, name: &Ident) -> TokenStream {
        let (ident, code, bindings) = (&self.ident, &self.code, self.names());
        let pattern = match (self.fields.is_empty(), self.named()) {
            (true, _) => quote! { #name::#ident },
            (false, true) => {
                let idents = self.fields.iter().filter_map(|field| field.ident.as_ref());
                quote! { #name::#ident { #(#idents: #bindings),* } }
            }
            (false, false) => quote! { #name::#ident(#(#bindings),*) },
        };

        quote! {
            #pattern => {
                #(writer.part(#bindings);)*
                #code
            }
        }
    }
}
