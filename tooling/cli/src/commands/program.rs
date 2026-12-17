//! The commands that write and read program files (design section 3.7): `init` writes or extends a
//! program file from an IDL, `shrink` moves an explicit document to a short entry, and `explain`
//! prints each resolved value with its origin.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use intents_compiler::{
    idl_texts, resolve_program, shrink, shrink_composition, stubs, Catalog, CompositionTarget, IdlTexts, ProgramText,
    ShrinkTarget, SpanIndex,
};

use crate::lint::Outcome;

#[derive(clap::Args)]
pub struct InitArgs {
    /// The Anchor IDL or the Codama tree of the program.
    idl: PathBuf,

    /// The program file to write, or to extend with an entry for each instruction that has none.
    #[arg(long, default_value = "program.json")]
    program: PathBuf,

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
pub struct ShrinkArgs {
    /// An explicit implementation document of one instruction.
    document: PathBuf,

    /// The IDL of the program that the document calls.
    #[arg(long)]
    idl: PathBuf,

    /// The program name of the program file that takes the entry.
    #[arg(long)]
    program_name: String,

    /// More IDLs, as `<name>=<path>`, for the other programs of a composition.
    #[arg(long = "idls")]
    named_idls: Vec<String>,

    /// The definitions tree, whose interfaces give the shapes of the inputs.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,
}

#[derive(clap::Args)]
pub struct ExplainArgs {
    program: PathBuf,

    /// Only the documents of this entry key.
    instruction: Option<String>,
}

pub fn init(args: &InitArgs) -> Result<Outcome, String> {
    let idl = read(&args.idl)?;
    let generated = stubs(&idl)?;

    let Ok(existing) = std::fs::read_to_string(&args.program) else {
        let text = new_program_file(args, &generated)?;
        return write(&args.program, &text);
    };

    let value: Value = serde_json::from_str(&existing).map_err(|error| error.to_string())?;
    let instructions = value.get("instructions").cloned().unwrap_or_else(|| json!({}));
    let directory = instructions.get("include").and_then(Value::as_str);
    let base = args.program.parent().unwrap_or(Path::new("."));
    let has_entry = |name: &str| {
        instructions.get(name).is_some()
            || directory.is_some_and(|folder| base.join(folder).join(format!("{name}.json")).exists())
    };
    let added: Vec<_> = generated.stubs.into_iter().filter(|stub| !has_entry(&stub.instruction)).collect();

    match directory {
        Some(folder) => added.iter().try_for_each(|stub| {
            write(&base.join(folder).join(format!("{}.json", stub.instruction)), &pretty(&stub.entry, ""))?;
            Ok::<_, String>(())
        })?,
        None if !added.is_empty() => {
            let entries: Vec<(String, Value)> =
                added.iter().map(|stub| (stub.instruction.clone(), stub.entry.clone())).collect();
            write(&args.program, &append_entries(&existing, &entries)?)?;
        }
        None => {}
    }

    eprintln!("init added {} entries", added.len());
    Ok(Outcome::Clean)
}

fn new_program_file(args: &InitArgs, generated: &intents_compiler::Stubs) -> Result<String, String> {
    let (Some(organization), Some(program_name)) = (&args.organization, &args.program_name) else {
        return Err("a new program file needs --organization and --program-name".into());
    };

    let base = args.program.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let idl_path = relative(&args.idl, base);
    let instructions: Map<String, Value> =
        generated.stubs.iter().map(|stub| (stub.instruction.clone(), stub.entry.clone())).collect();
    let program = json!({
        "idl": { "path": idl_path, "program": generated.program },
        "organization": organization,
        "programName": program_name,
        "cluster": args.cluster,
        "instructions": instructions,
    });

    Ok(pretty(&program, ""))
}

/// The text with each entry added at the end of the `instructions` map. The rest of the text keeps
/// its order, its indentation and its line breaks.
fn append_entries(text: &str, entries: &[(String, Value)]) -> Result<String, String> {
    let span = SpanIndex::build(text).value("/instructions").ok_or("the program file has no `instructions` object")?;
    let body = text.get(span.start..span.end).unwrap_or_default();
    let last = body.trim_end().strip_suffix('}').ok_or("`instructions` is not an object")?.trim_end();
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

pub fn shrink_document(args: &ShrinkArgs) -> Result<Outcome, String> {
    let document: Value = serde_json::from_str(&read(&args.document)?).map_err(|error| error.to_string())?;
    let idl = read(&args.idl)?;
    let organization =
        document.get("id").and_then(Value::as_str).and_then(|id| id.split('/').next()).unwrap_or_default();
    let target = ShrinkTarget { idl: &idl, organization, program_name: &args.program_name };
    let tree = crate::tree::Tree::read(&args.root)?;
    let catalog = crate::lint::compile_tree(&tree).catalog;
    let calls = document.pointer("/recipe/instructions").and_then(Value::as_array).map_or(0, Vec::len);

    if calls > 1 {
        let named = args.named_idls.iter().map(|pair| {
            let (name, path) = pair.split_once('=').ok_or_else(|| format!("`{pair}` is not <name>=<path>"))?;
            Ok((name.to_owned(), read(Path::new(path))?))
        });
        let idls = IdlTexts { main: Some(idl.clone()), named: named.collect::<Result<_, String>>()? };
        let target = CompositionTarget { idls: &idls, organization, program_name: &args.program_name };
        let entry = shrink_composition(&document, &target, &catalog)?;
        print!("{}", pretty(&json!({ "composition": entry }), ""));
        return Ok(Outcome::Clean);
    }

    let shrunk = shrink(&document, &target, &catalog)?;

    print!("{}", pretty(&json!({ shrunk.instruction: shrunk.entry }), ""));
    Ok(Outcome::Clean)
}

pub fn explain(args: &ExplainArgs) -> Result<Outcome, String> {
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
        "id" => "default: <organization>/<programName>.<instruction>".to_owned(),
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

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<Outcome, String> {
    std::fs::write(path, text).map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;

    Ok(Outcome::Clean)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::append_entries;

    #[test]
    fn init_adds_entries_at_the_end_and_keeps_the_rest_of_the_text() {
        let text = "{\n    \"organization\": \"acme.xyz\",\n    \"instructions\": {\n        \"deposit\": { \"message\": \"keep\" }\n    }\n}\n";
        let entries = [("withdraw".to_owned(), json!({ "postConditions": [] }))];

        let appended = append_entries(text, &entries).unwrap();

        assert_eq!(
            appended,
            "{\n    \"organization\": \"acme.xyz\",\n    \"instructions\": {\n        \"deposit\": { \"message\": \"keep\" },\n        \"withdraw\": {\n            \"postConditions\": []\n        }\n    }\n}\n"
        );
    }
}
