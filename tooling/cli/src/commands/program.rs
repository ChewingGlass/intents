//! The commands that write and read program files (design section 3.7): `init` writes or extends a
//! program file from an IDL, and `explain` prints each resolved value with its origin.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use intents_compiler::{idl_texts, resolve_program, stubs, Catalog, ProgramText, SpanIndex};

use crate::error::CliError;
use crate::lint::Outcome;

#[derive(clap::Args)]
pub struct InitArgs {
    /// The Anchor IDL or the Codama tree of the program.
    idl: PathBuf,

    /// The program file to write, or to extend with an entry for each instruction that has none.
    #[arg(long, default_value = "program.json")]
    program: PathBuf,

    /// The name of the IDL in `idls`, which starts each reference to it. By default it is the name
    /// of the IDL's folder, such as `orca` for `idls/fetched/orca/upstream.json`.
    #[arg(long)]
    name: Option<String>,

    /// The organization of a new program file.
    #[arg(long)]
    organization: Option<String>,

    /// The program name of a new program file, such as `acme.vault`.
    #[arg(long)]
    program_name: Option<String>,

    #[arg(long, default_value = "mainnet")]
    cluster: String,
}

#[derive(clap::Args)]
pub struct ExplainArgs {
    program: PathBuf,

    /// Only the documents of this entry key.
    instruction: Option<String>,
}

pub fn init(args: &InitArgs) -> Result<Outcome, CliError> {
    let idl = read(&args.idl)?;
    let name = match &args.name {
        Some(name) => name.clone(),
        None => folder_name(&args.idl).ok_or("name the IDL with --name")?,
    };
    let generated = stubs(&idl, &name)?;
    let base = args.program.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let named = json!({ "path": relative(&args.idl, base), "program": generated.program });

    let Ok(existing) = std::fs::read_to_string(&args.program) else {
        let text = new_program_file(args, &name, named, &generated)?;
        return write(&args.program, &text);
    };

    let value: Value = serde_json::from_str(&existing)?;
    let implementations = value.get("implementations").cloned().unwrap_or_else(|| json!({}));
    let directory = implementations.get("include").and_then(Value::as_str);
    let has_entry = |stub: &intents_compiler::Stub| {
        let calls =
            |entry: &Value| ["instruction", "builder"].iter().any(|key| entry[*key] == stub.instruction.as_str());
        implementations.as_object().into_iter().flatten().any(|(key, entry)| key == &stub.key || calls(entry))
            || directory.is_some_and(|folder| base.join(folder).join(format!("{}.json", stub.key)).exists())
    };
    let added: Vec<_> = generated.stubs.iter().filter(|stub| !has_entry(stub)).collect();
    let text = match value.pointer(&format!("/idls/{name}")) {
        Some(_) => existing,
        None => append_entries(&existing, "/idls", &[(name.clone(), named)])?,
    };

    match directory {
        Some(folder) => {
            write(&args.program, &text)?;
            added.iter().try_for_each(|stub| {
                write(&base.join(folder).join(format!("{}.json", stub.key)), &pretty(&stub.entry, ""))?;
                Ok::<_, CliError>(())
            })?;
        }
        None => {
            let entries: Vec<(String, Value)> =
                added.iter().map(|stub| (stub.key.clone(), stub.entry.clone())).collect();
            let text = if entries.is_empty() { text } else { append_entries(&text, "/implementations", &entries)? };
            write(&args.program, &text)?;
        }
    }

    eprintln!("init added {} entries", added.len());
    Ok(Outcome::Clean)
}

/// The name of the folder that holds `path`.
fn folder_name(path: &Path) -> Option<String> {
    let absolute = path.canonicalize().ok()?;

    Some(absolute.parent()?.file_name()?.to_str()?.to_owned())
}

fn new_program_file(
    args: &InitArgs,
    name: &str,
    named: Value,
    generated: &intents_compiler::Stubs,
) -> Result<String, CliError> {
    let (Some(organization), Some(program_name)) = (&args.organization, &args.program_name) else {
        return Err("a new program file needs --organization and --program-name".into());
    };

    let implementations: Map<String, Value> =
        generated.stubs.iter().map(|stub| (stub.key.clone(), stub.entry.clone())).collect();
    let program = json!({
        "idls": { name: named },
        "organization": organization,
        "programName": program_name,
        "cluster": args.cluster,
        "implementations": implementations,
    });

    Ok(pretty(&program, ""))
}

/// The text with each entry added at the end of the object at `pointer`. The rest of the text keeps
/// its order, its indentation and its line breaks.
fn append_entries(text: &str, pointer: &str, entries: &[(String, Value)]) -> Result<String, CliError> {
    let span =
        SpanIndex::build(text).value(pointer).ok_or_else(|| format!("the program file has no `{pointer}` object"))?;
    let body = text.get(span.start..span.end).unwrap_or_default();
    let last = body.trim_end().strip_suffix('}').ok_or_else(|| format!("`{pointer}` is not an object"))?.trim_end();
    let indent = body.lines().nth(1).map(|line| line.len().saturating_sub(line.trim_start().len())).unwrap_or(4);
    let pad = " ".repeat(indent);
    let separator = if last.ends_with('{') { "" } else { "," };

    let added: String = entries
        .iter()
        .enumerate()
        .map(|(at, (name, entry))| {
            let comma = if at == 0 { separator } else { "," };
            let unit = " ".repeat(indent / 2);
            format!("{comma}\n{pad}{}: {}", Value::from(name.clone()), indented(entry, &pad, &unit).trim_end())
        })
        .collect();
    let closing = body.get(last.len()..).unwrap_or_default();
    let before = text.get(..span.start).unwrap_or_default();

    Ok(format!("{before}{last}{added}{closing}{}", text.get(span.end..).unwrap_or_default()))
}

pub fn explain(args: &ExplainArgs) -> Result<Outcome, CliError> {
    let text = read(&args.program)?;
    let program = ProgramText { text: &text, path: Some(&args.program) };
    let idls = idl_texts(program).map_err(|report| report.render(&args.program.display().to_string(), &text))?;
    let documents = resolve_program(program, &idls, &Catalog::default())
        .map_err(|report| report.render(&args.program.display().to_string(), &text))?;

    let explained: Vec<Value> = documents
        .iter()
        .filter(|document| {
            args.instruction.as_ref().is_none_or(|key| document.origin.pointer.split('/').nth(2) == Some(key))
        })
        .map(|document| {
            let place = format!(
                "{} {}",
                document.origin.file.as_deref().unwrap_or(&args.program).display(),
                document.origin.pointer
            );
            let values: Map<String, Value> = document
                .value
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, value)| (key.clone(), json!({ "value": value, "origin": origin(document, key, &place) })))
                .collect();
            Value::Object(values)
        })
        .collect();

    print!("{}", pretty(&Value::Array(explained), ""));
    Ok(Outcome::Clean)
}

/// Where one top-level value of a resolved document comes from.
fn origin(document: &intents_compiler::ResolvedDocument, key: &str, place: &str) -> String {
    let generated_interface = document.value.get("kind").is_some_and(|kind| kind == "interface");

    match key {
        _ if document.written.iter().any(|written| written == key) => format!("json: {place}/{key}"),
        _ if generated_interface => "default: the generated interface of the entry".to_owned(),
        "id" => "default: <organization>/<programName>.<entry key>".to_owned(),
        "spec" | "kind" | "cluster" | "version" => "default: the program file".to_owned(),
        "message" => "tree: the display text of the instruction".to_owned(),
        "implements" => "default: the generated interface".to_owned(),
        "postConditions" => "default: invokesOnly the target program".to_owned(),
        _ => "tree: the accounts, the discriminator and the data layout of the instruction".to_owned(),
    }
}

fn relative(path: &Path, base: &Path) -> String {
    let absolute = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (path, base) = (absolute(path), absolute(base));
    let common = path.components().zip(base.components()).take_while(|(left, right)| left == right).count();
    let up = base.components().skip(common).map(|_| "..".to_owned());
    let down = path.components().skip(common).map(|component| component.as_os_str().to_string_lossy().into_owned());

    up.chain(down).collect::<Vec<_>>().join("/")
}

/// `value` as pretty JSON, with each line after the first indented by `pad`, and a final newline.
fn pretty(value: &Value, pad: &str) -> String {
    indented(value, pad, "  ")
}

/// [`pretty`] with `unit` as the indent of each level.
fn indented(value: &Value, pad: &str, unit: &str) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let levels = line.len().saturating_sub(line.trim_start().len()) / 2;
            format!("{}{}", unit.repeat(levels), line.trim_start())
        })
        .collect();

    format!("{}\n", lines.join(&format!("\n{pad}")))
}

fn read(path: &Path) -> Result<String, CliError> {
    Ok(std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?)
}

fn write(path: &Path, text: &str) -> Result<Outcome, CliError> {
    std::fs::write(path, text).map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;

    Ok(Outcome::Clean)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::append_entries;

    #[test]
    fn init_adds_entries_at_the_end_and_keeps_the_rest_of_the_text() {
        let text = "{\n    \"organization\": \"acme.xyz\",\n    \"implementations\": {\n        \"deposit\": { \"message\": \"keep\" }\n    }\n}\n";
        let entries = [("withdraw".to_owned(), json!({ "postConditions": [] }))];

        let appended = append_entries(text, "/implementations", &entries).unwrap();

        assert_eq!(
            appended,
            "{\n    \"organization\": \"acme.xyz\",\n    \"implementations\": {\n        \"deposit\": { \"message\": \"keep\" },\n        \"withdraw\": {\n            \"postConditions\": []\n        }\n    }\n}\n"
        );
    }
}
