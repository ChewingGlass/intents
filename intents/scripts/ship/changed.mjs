// What a diff against `origin/main` touches, from the Cargo and pnpm graphs. A file belongs to the
// package whose folder holds it, and every package that depends on that one is touched too.
//
// A file outside every package touches the packages whose Rust strings name its top folder, such as
// `definitions/`, which tests read. A file at a workspace root, such as `Cargo.lock`, touches every
// package, unless it is Markdown. In the programs workspace, a touched program also touches each
// package that names its `<library>.so`, because tests load the built program.

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";

const git = (repo, args) => execFileSync("git", ["-C", repo, ...args], { encoding: "utf8" });

/// The absolute paths that differ from the merge base with `origin/main`, untracked files included.
export function changedFiles(repo) {
  const base = git(repo, ["merge-base", "origin/main", "HEAD"]).trim();
  const tracked = git(repo, ["diff", "--name-only", base]).split("\n");
  const untracked = git(repo, ["ls-files", "--others", "--exclude-standard"]).split("\n");

  return [...new Set([...tracked, ...untracked])].filter(Boolean).map((path) => join(repo, path));
}

const inside = (folder, path) => path === folder || path.startsWith(folder + sep);

/// The package whose folder holds `path` most closely.
const ownerOf = (packages, path) =>
  packages
    .filter((pkg) => inside(pkg.dir, path))
    .sort((left, right) => right.dir.length - left.dir.length)[0];

function sourceText(dir, extensions) {
  const walk = (folder) =>
    readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
      const path = join(folder, entry.name);
      if (entry.isDirectory())
        return ["target", "node_modules", "fixtures", "dist"].includes(entry.name)
          ? []
          : walk(path);

      return extensions.some((extension) => entry.name.endsWith(extension)) ? [path] : [];
    });

  return walk(dir)
    .filter((path) => statSync(path).size < 1_000_000)
    .map((path) => readFileSync(path, "utf8"))
    .join("\n");
}

/// The names in `seeds` and every package that depends on one of them, through `dependents`.
function closure(seeds, dependents) {
  const seen = new Set(seeds);
  const queue = [...seeds];
  while (queue.length > 0) {
    for (const next of dependents.get(queue.pop()) ?? []) {
      if (!seen.has(next)) {
        seen.add(next);
        queue.push(next);
      }
    }
  }

  return seen;
}

/// The path packages of a Cargo workspace, with their dependents and their source text.
export function cargoGraph(workspace) {
  const metadata = JSON.parse(
    execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
      cwd: workspace,
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
    })
  );

  const local = metadata.packages.filter((pkg) => pkg.source === null);
  const byId = new Map(local.map((pkg) => [pkg.id, pkg]));
  const packages = local.map((pkg) => ({
    id: pkg.id,
    name: pkg.name,
    dir: dirname(pkg.manifest_path),
    libraries: pkg.targets
      .filter((target) => target.kind.includes("cdylib"))
      .map((target) => target.name.replaceAll("-", "_")),
  }));

  const dependents = new Map();
  const dependencies = new Map();
  for (const node of metadata.resolve.nodes.filter((node) => byId.has(node.id))) {
    const name = byId.get(node.id).name;
    const local = node.deps.filter((dep) => byId.has(dep.pkg));
    dependencies.set(
      name,
      local
        .filter((dep) => dep.dep_kinds.some((kind) => kind.kind !== "dev"))
        .map((dep) => byId.get(dep.pkg).name)
    );
    for (const dep of local) {
      const target = byId.get(dep.pkg).name;
      dependents.set(target, [...(dependents.get(target) ?? []), name]);
    }
  }

  const members = new Set(
    metadata.workspace_members.map((id) => byId.get(id)?.name).filter(Boolean)
  );
  const texts = new Map();
  const textOf = (pkg) => {
    if (!texts.has(pkg.name)) texts.set(pkg.name, sourceText(pkg.dir, [".rs"]));
    return texts.get(pkg.name);
  };

  return { root: metadata.workspace_root, packages, members, dependents, dependencies, textOf };
}

/// The packages whose Rust code holds a string that names `needle`, such as a path that a test reads.
function naming(graph, needle) {
  const literal = new RegExp(`"[^"\\n]*\\b${needle.replaceAll(/[.*+?^${}()|[\]\\]/g, "\\$&")}`);
  return graph.packages.filter((pkg) => literal.test(graph.textOf(pkg)));
}

/// The members of a Cargo workspace that `files` touch, and the programs among them.
export function cargoTouched(graph, files) {
  const seeds = files.flatMap((path) => {
    const owner = ownerOf(graph.packages, path);
    if (owner) return [owner.name];
    if (!inside(graph.root, path)) return [];

    const [top, ...rest] = relative(graph.root, path).split(sep);
    if (rest.length === 0) return top.endsWith(".md") ? [] : graph.packages.map((pkg) => pkg.name);

    return naming(graph, `${top}/`).map((pkg) => pkg.name);
  });

  const withPrograms = (names) => {
    const libraries = graph.packages
      .filter((pkg) => names.has(pkg.name))
      .flatMap((pkg) => pkg.libraries);
    const loaders = libraries.flatMap((library) =>
      naming(graph, `${library}.so`).map((pkg) => pkg.name)
    );
    const next = closure([...names, ...loaders], graph.dependents);

    return next.size === names.size ? names : withPrograms(next);
  };

  const touched = withPrograms(closure(seeds, graph.dependents));
  return {
    members: [...touched].filter((name) => graph.members.has(name)).sort(),
    libraries: graph.packages
      .filter((pkg) => touched.has(pkg.name))
      .flatMap((pkg) => pkg.libraries),
  };
}

/// The pnpm workspace packages, with their workspace dependencies and the Cargo packages that their
/// build scripts name.
export function pnpmGraph(repo) {
  const listed = JSON.parse(
    execFileSync("pnpm", ["ls", "-r", "--depth", "-1", "--json"], { cwd: repo, encoding: "utf8" })
  );
  const packages = listed
    .filter((pkg) => pkg.path !== repo)
    .map((pkg) => {
      const manifest = JSON.parse(readFileSync(join(pkg.path, "package.json"), "utf8"));
      const all = { ...manifest.dependencies, ...manifest.devDependencies };
      const scripts = readdirSync(pkg.path).filter((name) => /\.(mjs|js)$/.test(name));
      const crates = scripts.flatMap((name) => [
        ...readFileSync(join(pkg.path, name), "utf8").matchAll(/"(sdp-intents-[a-z0-9-]+)"/g),
      ]);

      return {
        name: manifest.name,
        dir: pkg.path,
        scripts: manifest.scripts ?? {},
        workspace: Object.keys(all).filter((dep) => String(all[dep]).startsWith("workspace:")),
        crates: crates.map(([, crate]) => crate),
      };
    });

  const dependents = new Map();
  for (const pkg of packages) {
    for (const dep of pkg.workspace)
      dependents.set(dep, [...(dependents.get(dep) ?? []), pkg.name]);
  }

  return { root: repo, packages, dependents };
}

/// The pnpm packages that `files` touch. `crates` names the touched Cargo packages.
export function pnpmTouched(graph, files, crates) {
  const seeds = [
    ...files.flatMap((path) => {
      const owner = ownerOf(graph.packages, path);
      if (owner) return [owner.name];

      const rest = relative(graph.root, path).split(sep);
      const atRoot = rest.length === 1 && !rest[0].endsWith(".md");
      return atRoot ? graph.packages.map((pkg) => pkg.name) : [];
    }),
    ...graph.packages
      .filter((pkg) => pkg.crates.some((crate) => crates.has(crate)))
      .map((pkg) => pkg.name),
  ];

  return [...closure(seeds, graph.dependents)].sort();
}
