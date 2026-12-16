//! Generates the table of the registry's errors from `RegistryError` in
//! `programs/core/registry/src/error.rs`. Anchor numbers each variant from 6000 in order, so the table
//! follows the enum, and nobody writes it by hand.

use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

const ERROR_SOURCE: &str = "../../programs/core/registry/src/error.rs";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ERROR_SOURCE}");

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let file = syn::parse_file(&std::fs::read_to_string(manifest.join(ERROR_SOURCE))?)?;
    let errors = file
        .items
        .iter()
        .filter_map(|item| if let syn::Item::Enum(errors) = item { Some(errors) } else { None })
        .find(|errors| errors.ident == "RegistryError")
        .ok_or("the error source has no RegistryError")?;

    let mut table = String::from("&[\n");
    for variant in &errors.variants {
        if variant.discriminant.is_some() {
            return Err(format!("{} sets its code, so the table cannot count it", variant.ident).into());
        }

        let message = variant
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("msg"))
            .ok_or_else(|| format!("{} has no #[msg]", variant.ident))?
            .parse_args::<syn::LitStr>()?
            .value();
        let name = variant.ident.to_string();
        writeln!(table, "    RegistryErrorText {{ name: \"{name}\", message: \"{}\" }},", message.escape_default())?;
    }
    table.push(']');

    std::fs::write(PathBuf::from(std::env::var("OUT_DIR")?).join("registry_errors.rs"), table)?;

    Ok(())
}
