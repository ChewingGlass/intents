//! `Validated<T>` takes no exclusive borrow at load, so Anchor does not refuse one account passed
//! for two of its mutable fields. This test refuses an accounts struct whose two mutable
//! `Validated` fields can load the same account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct MutableField {
    name: String,
    layout: String,
}

fn rust_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let nested = std::fs::read_dir(dir)?.map(|entry| {
        let path = entry?.path();
        match path.is_dir() {
            true => rust_files(&path),
            false => {
                Ok(path.extension().is_some_and(|extension| extension == "rs").then_some(path).into_iter().collect())
            }
        }
    });

    Ok(nested.collect::<std::io::Result<Vec<Vec<PathBuf>>>>()?.concat())
}

/// Each `pub type Alias = Validated<Layout>;`, as alias to layout.
fn validated_aliases(sources: &[String]) -> HashMap<String, String> {
    sources
        .iter()
        .flat_map(|source| source.lines())
        .filter_map(|line| line.trim().strip_prefix("pub type ")?.strip_suffix(">;")?.split_once(" = Validated<"))
        .map(|(alias, layout)| (alias.to_owned(), layout.to_owned()))
        .collect()
}

fn layout_of(ty: &str, aliases: &HashMap<String, String>) -> Option<String> {
    let direct = ty.strip_prefix("Validated<").and_then(|rest| rest.strip_suffix('>'));

    direct.map(str::to_owned).or_else(|| aliases.get(ty).cloned())
}

/// The mutable `Validated` fields of the body of an accounts struct.
fn mutable_fields(body: &str, aliases: &HashMap<String, String>) -> Vec<MutableField> {
    let mut attribute = String::new();
    let mut fields = Vec::new();

    for line in body.lines().map(str::trim) {
        if line.starts_with("#[account(") {
            attribute.clear();
        }

        let Some((name, ty)) = line.strip_prefix("pub ").and_then(|field| field.split_once(": ")) else {
            attribute.push_str(line);
            continue;
        };

        let is_mut = attribute.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == "mut");
        if let Some(layout) = layout_of(ty.trim_end_matches(','), aliases).filter(|_| is_mut) {
            fields.push(MutableField { name: name.to_owned(), layout });
        }

        attribute.clear();
    }

    fields
}

/// Whether two layouts can load one account. The index layouts read one discriminator, and only
/// the two kinded ones refuse each other's kind.
fn may_alias(left: &str, right: &str) -> bool {
    let is_index = |layout: &str| matches!(layout, "VersionIndexV1" | "InterfaceIndexV1" | "ImplementationIndexV1");
    let any_kind = left == "VersionIndexV1" || right == "VersionIndexV1";

    left == right || (is_index(left) && is_index(right) && any_kind)
}

#[test]
fn no_accounts_struct_has_two_mutable_validated_fields_that_can_alias() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let sources: Vec<String> =
        rust_files(&root).unwrap().iter().map(|path| std::fs::read_to_string(path).unwrap()).collect();
    let aliases = validated_aliases(&sources);
    assert!(aliases.contains_key("ScratchAccount"), "{aliases:?}");

    let bodies = sources
        .iter()
        .flat_map(|source| source.split("#[derive(Accounts)]").skip(1))
        .filter_map(|rest| rest.split_once('{'))
        .map(|(_, rest)| rest.split("\n}").next().unwrap_or(rest));
    let aliased: Vec<String> = bodies
        .flat_map(|body| {
            let fields = mutable_fields(body, &aliases);

            fields
                .iter()
                .enumerate()
                .flat_map(|(index, left)| fields.iter().skip(index + 1).map(move |right| (left, right)))
                .filter(|(left, right)| may_alias(&left.layout, &right.layout))
                .map(|(left, right)| format!("{} and {}", left.name, right.name))
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(aliased.is_empty(), "add a distinct-address constraint, then teach this test about it: {aliased:?}");
}

#[test]
fn the_scan_finds_two_mutable_fields_of_one_layout() {
    let aliases = HashMap::from([("ScopeAccount".to_owned(), "ScopeV1".to_owned())]);
    let body = "    #[account(mut)]\n    pub left: ScopeAccount,\n    #[account(\n        mut,\n    )]\n    pub right: ScopeAccount,\n    pub read: ScopeAccount,\n";
    let fields = mutable_fields(body, &aliases);

    assert_eq!(fields.iter().map(|field| field.name.as_str()).collect::<Vec<_>>(), ["left", "right"]);
    assert!(may_alias("ScopeV1", "ScopeV1") && may_alias("VersionIndexV1", "InterfaceIndexV1"));
    assert!(!may_alias("InterfaceIndexV1", "ImplementationIndexV1"));
}
