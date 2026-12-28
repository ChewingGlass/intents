//! The declaration that `#[document]` reads: the document's names and each field with its attributes.

use proc_macro2::{Span, TokenStream};
use quote::format_ident;
use syn::spanned::Spanned;
use syn::{Attribute, DeriveInput, Expr, Fields, GenericArgument, Ident, Path, PathArguments, Type};

/// `#[document(kind = ..)]` and the fields of the declaration, which is the fixed part. The
/// builder struct is `<Fixed>Builder`, which code names as `wire::Builder<Fixed>`.
pub struct Document {
    pub kind: Ident,
    /// `stored`: a program writes the kind after its checks, and changes it in place.
    pub stored: bool,
    pub fixed: Ident,
    pub builder: Ident,
    pub fields: Vec<Field>,
}

/// The fields that every fixed part holds, by name and type. The writer fills them.
const FRAME: [(&str, &str); 2] = [("header", "DocumentHeaderV1"), ("reserved", "Reserved")];

pub struct Field {
    pub ident: Ident,
    pub ty: Type,
    pub docs: Vec<Attribute>,
    pub hint: bool,
    pub kind: FieldKind,
}

pub enum FieldKind {
    /// A value that the fixed part holds, such as the document id.
    Value,
    /// `#[text(max = ..)]` on a `Text`.
    Text { max: Expr },
    /// `#[table(max = ..)]` on a `Table<Entry>`.
    Table(Box<Table>),
}

pub struct Table {
    pub entry: Type,
    pub max: Expr,
    /// Each parent field that names a run of this table, with the accessor that returns the run.
    pub owners: Vec<Owner>,
    /// `held`: the view finds the table when it reads the document.
    pub held: bool,
}

/// A field that holds a table, with the table's attributes.
pub struct TableField<'d> {
    pub field: &'d Field,
    pub table: &'d Table,
}

/// `Parent::field`, or `Parent::field = accessor`.
pub struct Owner {
    pub parent: Path,
    pub field: Ident,
    pub accessor: Option<Ident>,
}

/// The attribute values of one field, before the field's type decides its kind.
#[derive(Default)]
struct FieldAttributes {
    max: Option<Expr>,
    hint: bool,
    held: bool,
    owners: Vec<Owner>,
    /// `text` or `table`, whichever the field carries.
    form: Option<Ident>,
}

impl Document {
    pub fn parse(arguments: TokenStream, item: &DeriveInput) -> syn::Result<Self> {
        let syn::Data::Struct(data) = &item.data else {
            return Err(syn::Error::new(item.span(), "a document is a struct"));
        };

        let Fields::Named(named) = &data.fields else {
            return Err(syn::Error::new(item.span(), "a document has named fields"));
        };

        let (kind, stored) = parse_kind(arguments)?;
        let fields = named.named.iter().map(Field::parse).collect::<syn::Result<Vec<_>>>()?;

        check_frame(&fields, item)?;

        Ok(Self { fixed: item.ident.clone(), builder: format_ident!("{}Builder", item.ident), kind, stored, fields })
    }

    /// The declared fields that a writer fills from the document's values, not the frame.
    pub fn declared(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|field| !field.is_frame())
    }

    pub fn tables(&self) -> impl Iterator<Item = TableField<'_>> {
        self.fields.iter().filter_map(|field| match &field.kind {
            FieldKind::Table(table) => Some(TableField { field, table }),
            FieldKind::Value | FieldKind::Text { .. } => None,
        })
    }

    pub fn texts(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|field| matches!(field.kind, FieldKind::Text { .. }))
    }
}

/// `kind = Interface`, then `stored` for a kind that a program changes in place.
fn parse_kind(arguments: TokenStream) -> syn::Result<(Ident, bool)> {
    let mut kind = None;
    let mut stored = false;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("kind") {
            kind = Some(meta.value()?.parse::<Ident>()?);
            Ok(())
        } else if meta.path.is_ident("stored") {
            stored = true;
            Ok(())
        } else {
            Err(meta.error("expected `kind = ..` or `stored`"))
        }
    });
    syn::parse::Parser::parse2(parser, arguments)?;

    let kind = kind.ok_or_else(|| syn::Error::new(Span::call_site(), "`#[document(kind = ..)]` is missing"))?;

    Ok((kind, stored))
}

/// The attributes that only the declaration reads, which the emitted struct drops.
pub fn is_declaration_attribute(attribute: &Attribute) -> bool {
    ["text", "table", "hint"].iter().any(|name| attribute.path().is_ident(name))
}

/// The header comes first, and the reserved bytes come last.
fn check_frame(fields: &[Field], item: &DeriveInput) -> syn::Result<()> {
    let typed =
        |field: &Field, name: &str, ty: &str| field.ident == name && type_name(&field.ty).as_deref() == Some(ty);
    let [(header, header_ty), (reserved, reserved_ty)] = FRAME;
    let well_formed = fields.first().is_some_and(|field| typed(field, header, header_ty))
        && fields.last().is_some_and(|field| typed(field, reserved, reserved_ty));

    match well_formed {
        true => Ok(()),
        false => Err(syn::Error::new(
            item.span(),
            "a document starts with `header: DocumentHeaderV1` and ends with `reserved: Reserved<N>`",
        )),
    }
}

impl Field {
    /// The header or the reserved bytes.
    pub fn is_frame(&self) -> bool {
        FRAME.iter().any(|(name, _)| self.ident == name)
    }

    fn parse(field: &syn::Field) -> syn::Result<Self> {
        let ident = field.ident.clone().ok_or_else(|| syn::Error::new(field.span(), "a field has a name"))?;
        let docs = field.attrs.iter().filter(|attribute| attribute.path().is_ident("doc")).cloned().collect();
        let attributes = FieldAttributes::parse(&field.attrs)?;
        let hint = attributes.hint;
        let kind = attributes.into_kind(&field.ty)?;

        Ok(Self { ident, ty: field.ty.clone(), docs, hint, kind })
    }
}

impl FieldAttributes {
    fn parse(attributes: &[Attribute]) -> syn::Result<Self> {
        let mut parsed = Self::default();

        for attribute in attributes {
            let path = attribute.path();

            if path.is_ident("hint") {
                parsed.hint = true;
            } else if path.is_ident("text") || path.is_ident("table") {
                parsed.form = path.get_ident().cloned();
                attribute.parse_nested_meta(|meta| parsed.parse_value(meta))?;
            }
        }

        Ok(parsed)
    }

    fn parse_value(&mut self, meta: syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
        match meta.path.get_ident().map(Ident::to_string).as_deref() {
            Some("max") => self.max = Some(meta.value()?.parse()?),
            Some("hint") => self.hint = true,
            Some("held") => self.held = true,
            Some("owned_by") if meta.input.peek(syn::Token![=]) => {
                self.owners.push(Owner::parse(meta.value()?.parse()?, None)?);
            }
            Some("owned_by") => meta.parse_nested_meta(|owner| {
                let accessor = owner.input.peek(syn::Token![=]).then(|| owner.value()?.parse()).transpose()?;
                self.owners.push(Owner::parse(owner.path.clone(), accessor)?);

                Ok(())
            })?,
            _ => return Err(meta.error("expected `max`, `hint`, `held` or `owned_by`")),
        }

        Ok(())
    }

    fn into_kind(self, ty: &Type) -> syn::Result<FieldKind> {
        let form = self.form.as_ref().map(Ident::to_string);
        let max = |max: Option<Expr>| max.ok_or_else(|| syn::Error::new(ty.span(), "the field needs `max = ..`"));

        match (form.as_deref(), type_name(ty).as_deref()) {
            (None, Some("Table" | "Text")) => Err(syn::Error::new(ty.span(), "a table or a text needs its attribute")),
            (None, _) => Ok(FieldKind::Value),
            (Some("text"), Some("Text")) => Ok(FieldKind::Text { max: max(self.max)? }),
            (Some("table"), Some("Table")) => Ok(FieldKind::Table(Box::new(Table {
                entry: entry_type(ty)?,
                max: max(self.max)?,
                owners: self.owners,
                held: self.held,
            }))),
            _ => Err(syn::Error::new(ty.span(), "`#[text]` goes on a `Text`, and `#[table]` on a `Table<Entry>`")),
        }
    }
}

impl Owner {
    fn parse(path: Path, accessor: Option<Ident>) -> syn::Result<Self> {
        let field = path.segments.last().map(|segment| segment.ident.clone());
        let parent_len = path.segments.len().checked_sub(1).filter(|len| *len > 0);

        match (field, parent_len) {
            (Some(field), Some(len)) => {
                let segments = path.segments.into_iter().take(len).collect();
                Ok(Self { parent: Path { leading_colon: path.leading_colon, segments }, field, accessor })
            }
            _ => Err(syn::Error::new(path.span(), "`owned_by` names `Parent::field`")),
        }
    }
}

/// The last segment of a type's path, such as `Table` for `crate::Table<InputV1>`.
fn type_name(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else { return None };

    path.path.segments.last().map(|segment| segment.ident.to_string())
}

fn entry_type(ty: &Type) -> syn::Result<Type> {
    let error = || syn::Error::new(ty.span(), "a table's type is `Table<Entry>`");
    let Type::Path(path) = ty else { return Err(error()) };
    let arguments = &path.path.segments.last().ok_or_else(error)?.arguments;
    let PathArguments::AngleBracketed(arguments) = arguments else { return Err(error()) };

    match arguments.args.first() {
        Some(GenericArgument::Type(entry)) => Ok(entry.clone()),
        _ => Err(error()),
    }
}
