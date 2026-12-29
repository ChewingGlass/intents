//! The IDLs that a program file names: the main `idl`, and each IDL of the `idls` map by name.
//!
//! An `idls` entry is `{"path": "<file>", "program": "<address>"}`, as `idl` is. The IDL named
//! `builder` resolves the `builder` entries; without it they resolve against the main IDL.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::idl::Idl;
use super::ProgramText;
use crate::diagnostic::{Code, Diagnostic, Remedy, Report};
use crate::envelope::parse_json;
use crate::reader::Sink;

/// The name of the IDL that resolves `builder` entries.
pub(crate) const BUILDER_IDL: &str = "builder";

/// The texts of a program file's IDLs.
#[derive(Clone, Debug, Default)]
pub struct IdlTexts {
    pub main: Option<String>,
    pub named: BTreeMap<String, String>,
}

impl IdlTexts {
    /// Only a main IDL, as a test or a tool that holds one text gives it.
    pub fn main(text: Option<&str>) -> Self {
        Self { main: text.map(str::to_owned), named: BTreeMap::new() }
    }
}

/// The texts of the IDLs that `idl.path` and each `idls.<name>.path` name, relative to the program
/// file.
pub fn idl_texts(program: ProgramText<'_>) -> Result<IdlTexts, Report> {
    let value = parse_json(program.text)?;
    let read = |pointer: String, relative: &str| {
        idl_path(program.path, relative)
            .and_then(|path| std::fs::read_to_string(path).map_err(|error| error.to_string()))
            .map_err(|message| Report {
                diagnostics: vec![Diagnostic::new(Code::InvalidValue, &pointer, message)],
                syntax: None,
            })
    };

    let main = match value.pointer("/idl/path").and_then(Value::as_str) {
        Some(relative) => Some(read("/idl/path".into(), relative)?),
        None => None,
    };
    let named = value
        .get("idls")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, idl)| Some((name, idl.get("path")?.as_str()?)))
        .map(|(name, relative)| Ok((name.clone(), read(format!("/idls/{name}/path"), relative)?)))
        .collect::<Result<_, Report>>()?;

    Ok(IdlTexts { main, named })
}

/// The file that `relative` names. It stays inside the definitions root after symbolic links
/// resolve. The root holds the organization folder whose `programs` folder holds the program file.
/// An IDL can be another organization's, so the rule of an include, which stays inside the program's
/// directory, is too strict here.
fn idl_path(program: Option<&Path>, relative: &str) -> Result<PathBuf, String> {
    let directory = program.and_then(Path::parent).ok_or("an IDL path needs a program file read from disk")?;
    let directory = Path::new(".").join(directory).canonicalize().map_err(|error| error.to_string())?;
    let programs = directory.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "programs"));
    let root = programs.and_then(Path::parent).and_then(Path::parent).unwrap_or(&directory);
    let resolved = directory.join(relative).canonicalize().map_err(|_| format!("`{relative}` names no file"))?;

    match Path::new(relative).is_relative() && resolved.starts_with(root) {
        true => Ok(resolved),
        false => Err(format!("`{relative}` leaves the definitions root")),
    }
}

/// The parsed IDLs of a program file.
pub(crate) struct Idls {
    main: Option<Idl>,
    named: BTreeMap<String, Idl>,
}

impl Idls {
    /// Parses each IDL, and checks it against the `program` that the program file states for it.
    pub fn parse(texts: &IdlTexts, file: &Value, sink: &mut Sink) -> Self {
        let main = texts.main.as_deref().and_then(|text| parse_one(text, "/idl", file, sink));
        let named = texts
            .named
            .iter()
            .filter_map(|(name, text)| Some((name.clone(), parse_one(text, &format!("/idls/{name}"), file, sink)?)))
            .collect();

        Self { main, named }
    }

    pub fn main(&self) -> Option<&Idl> {
        self.main.as_ref()
    }

    pub fn named(&self, name: &str) -> Option<&Idl> {
        self.named.get(name)
    }

    /// The main IDL first, then each named IDL.
    pub fn all(&self) -> impl Iterator<Item = &Idl> {
        self.main.iter().chain(self.named.values())
    }

    pub fn builder(&self) -> Option<&Idl> {
        self.named(BUILDER_IDL).or(self.main())
    }
}

fn parse_one(text: &str, pointer: &str, file: &Value, sink: &mut Sink) -> Option<Idl> {
    let idl = Idl::parse(text)
        .map_err(|error| {
            let diagnostic = Diagnostic::new(Code::InvalidValue, pointer, error);
            sink.push(diagnostic.remedy(Remedy::Json("give an Anchor IDL or a Codama v2 tree")));
        })
        .ok()?;
    let stated = file.pointer(&format!("{pointer}/program")).and_then(Value::as_str);

    if stated.is_some_and(|program| program != idl.program) {
        let message = format!("the IDL is of program {}", idl.program);
        let diagnostic = Diagnostic::new(Code::InvalidValue, &format!("{pointer}/program"), message);
        sink.push(diagnostic.remedy(Remedy::Json("give the IDL of this program")));
        return None;
    }

    Some(idl)
}
