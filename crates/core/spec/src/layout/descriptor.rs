//! The layout descriptor that `#[document]` emits as `LAYOUT`, and its text form, which the
//! layout snapshot test compares.

/// One field of a fixed part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    pub name: &'static str,
    pub offset: usize,
    pub size: usize,
    pub form: Form,
    pub hint: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Value,
    Text {
        max: usize,
    },
    Table {
        entry: &'static str,
        entry_size: usize,
        entry_fields: &'static [super::EntryField],
        max: usize,
        owned_by: Option<&'static str>,
    },
}

impl FieldLayout {
    pub const fn value(name: &'static str, offset: usize, size: usize) -> Self {
        Self { name, offset, size, form: Form::Value, hint: false }
    }
}

/// One line for each field: its offset, size, name and form. Each entry field of a table
/// follows the table, indented, with its offset in the entry.
#[cfg(not(target_os = "solana"))]
pub fn describe(layout: &[FieldLayout]) -> alloc::string::String {
    use alloc::format;
    use alloc::string::String;

    layout
        .iter()
        .map(|field| {
            let form = match field.form {
                Form::Value => String::from("value"),
                Form::Text { max } => format!("text, max {max} bytes"),
                Form::Table { entry, entry_size, max, owned_by: None, .. } => {
                    format!("table of {entry} ({entry_size} bytes), max {max}")
                }
                Form::Table { entry, entry_size, max, owned_by: Some(owner), .. } => {
                    format!("table of {entry} ({entry_size} bytes), max {max}, owned by {owner}")
                }
            };
            let hint = if field.hint { ", hint" } else { "" };
            let entry_fields: String = match field.form {
                Form::Table { entry_fields, .. } => entry_fields
                    .iter()
                    .map(|entry| {
                        format!("         {:>3} {:>3} {}: {}\n", entry.offset, entry.size, entry.name, entry.ty)
                    })
                    .collect(),
                Form::Value | Form::Text { .. } => String::new(),
            };

            format!("{:>4} {:>3} {}: {form}{hint}\n{entry_fields}", field.offset, field.size, field.name)
        })
        .collect()
}
