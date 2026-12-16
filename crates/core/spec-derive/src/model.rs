//! The declaration that the derive reads: the document's names and each field with its attributes.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, GenericArgument, Ident, Path, PathArguments, Type};

/// `#[document(kind = .., fixed = .., builder = ..)]` and the fields of the declaration.
pub struct Document {
    pub body: Ident,
    pub kind: Ident,
    pub fixed: Ident,
    pub builder: Ident,
    pub fields: Vec<Field>,
}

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
    /// `marker = ..`: a marker that another kind shares. Without it, the derive declares one.
    pub shared_marker: Option<Path>,
    /// `owned_by = Parent::field`: each parent entry names a run of this table.
    pub owned_by: Option<Owner>,
}

/// A field that holds a table, with the table's attributes.
pub struct TableField<'d> {
    pub field: &'d Field,
    pub table: &'d Table,
}

pub struct Owner {
    pub parent: Path,
    pub field: Ident,
}

/// The attribute values of one field, before the field's type decides its kind.
#[derive(Default)]
struct FieldAttributes {
    max: Option<Expr>,
    hint: bool,
    shared_marker: Option<Path>,
    owned_by: Option<Owner>,
    /// `text` or `table`, whichever the field carries.
    form: Option<Ident>,
}

impl Document {
    pub fn parse(input: &DeriveInput) -> syn::Result<Self> {
        let Data::Struct(data) = &input.data else {
            return Err(syn::Error::new(input.span(), "a document is a struct"));
        };

        let Fields::Named(named) = &data.fields else {
            return Err(syn::Error::new(input.span(), "a document has named fields"));
        };

        let names = DocumentNames::parse(&input.attrs, input.span())?;
        let fields = named.named.iter().map(Field::parse).collect::<syn::Result<Vec<_>>>()?;

        Ok(Self { body: input.ident.clone(), kind: names.kind, fixed: names.fixed, builder: names.builder, fields })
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

struct DocumentNames {
    kind: Ident,
    fixed: Ident,
    builder: Ident,
}

impl DocumentNames {
    fn parse(attributes: &[Attribute], span: Span) -> syn::Result<Self> {
        let mut kind = None;
        let mut fixed = None;
        let mut builder = None;

        for attribute in attributes.iter().filter(|attribute| attribute.path().is_ident("document")) {
            attribute.parse_nested_meta(|meta| {
                let slot = match meta.path.get_ident().map(Ident::to_string).as_deref() {
                    Some("kind") => &mut kind,
                    Some("fixed") => &mut fixed,
                    Some("builder") => &mut builder,
                    _ => return Err(meta.error("expected `kind`, `fixed` or `builder`")),
                };
                *slot = Some(meta.value()?.parse::<Ident>()?);

                Ok(())
            })?;
        }

        let missing = |name: &str| syn::Error::new(span, format!("`#[document({name} = ..)]` is missing"));

        Ok(Self {
            kind: kind.ok_or_else(|| missing("kind"))?,
            fixed: fixed.ok_or_else(|| missing("fixed"))?,
            builder: builder.ok_or_else(|| missing("builder"))?,
        })
    }
}

impl Field {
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
            Some("marker") => self.shared_marker = Some(meta.value()?.parse()?),
            Some("owned_by") => self.owned_by = Some(Owner::parse(meta.value()?.parse()?)?),
            _ => return Err(meta.error("expected `max`, `hint`, `marker` or `owned_by`")),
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
                shared_marker: self.shared_marker,
                owned_by: self.owned_by,
            }))),
            _ => Err(syn::Error::new(ty.span(), "`#[text]` goes on a `Text`, and `#[table]` on a `Table<Entry>`")),
        }
    }
}

impl Owner {
    fn parse(path: Path) -> syn::Result<Self> {
        let field = path.segments.last().map(|segment| segment.ident.clone());
        let parent_len = path.segments.len().checked_sub(1).filter(|len| *len > 0);

        match (field, parent_len) {
            (Some(field), Some(len)) => {
                let segments = path.segments.into_iter().take(len).collect();
                Ok(Self { parent: Path { leading_colon: path.leading_colon, segments }, field })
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
