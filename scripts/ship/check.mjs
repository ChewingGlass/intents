// The checks before a deploy: format, Clippy and tests of both Cargo workspaces, the definitions
// lint, the check of the vendored IDLs, the tests of the IDL refresh and of the devnet stack, and each TypeScript package's typecheck, Biome and tests. `changed` runs only what the diff
// against `origin/main` touches.
//
// Each workspace runs its Cargo tasks in a chain, because they share one build lock. The programs'
// Clippy and tests load the built programs and the mainnet fixtures, so those come first.

import { existsSync } from "node:fs";
import { join, relative } from "node:path";

import { cargoGraph, cargoTouched, changedFiles, pnpmGraph, pnpmTouched } from "./changed.mjs";

const PNPM_CHECKS = ["typecheck", "lint", "test"];

const REFRESH_TEST = {
  name: "script tests",
  command: [
    "node",
    "--test",
    "scripts/refresh-idls.test.mjs",
    "scripts/ship/deploy.test.mjs",
    "devnet/stack.test.mjs",
  ],
};

/// The SHA-256 of each vendored IDL against its `source.json`, which fails on a hand edit.
const IDL_CHECK = { name: "vendored IDLs", command: ["node", "scripts/refresh-idls.mjs", "--check"] };

/// `-p` flags for `members`, or the whole workspace when `members` is `undefined`.
const packageFlags = (members) =>
  members === undefined ? ["--workspace"] : members.flatMap((member) => ["-p", member]);

function intentsTasks(repo, members) {
  if (members?.length === 0) return [];

  const flags = packageFlags(members);
  const lint = members === undefined || members.includes("intents-cli");
  return [
    { name: "intents fmt", cwd: repo, command: ["cargo", "fmt", "--all", "--", "--check"] },
    {
      name: "intents clippy",
      cwd: repo,
      command: ["cargo", "clippy", "--locked", ...flags, "--all-targets", "--", "-D", "warnings"],
    },
    {
      name: "intents test",
      cwd: repo,
      command: ["cargo", "test", "--locked", ...flags],
      after: ["intents clippy"],
    },
    ...(lint
      ? [
          {
            name: "definitions lint",
            cwd: repo,
            command: ["cargo", "run", "-q", "--locked", "-p", "intents-cli", "--", "lint"],
            after: ["intents test"],
          },
        ]
      : []),
  ];
}

/// Builds the touched programs, and each program whose build a test loads but which is missing.
function sbfTasks(programs, libraries, graph) {
  const missing = graph.packages
    .flatMap((pkg) => pkg.libraries.map((library) => ({ pkg, library })))
    .filter(({ library }) => !existsSync(join(programs, "target/deploy", `${library}.so`)));
  const built = libraries === undefined ? undefined : new Set(libraries);
  const needed = graph.packages.filter(
    (pkg) =>
      pkg.libraries.length > 0 &&
      (built === undefined ||
        pkg.libraries.some((library) => built.has(library)) ||
        missing.some((entry) => entry.pkg === pkg))
  );

  if (built === undefined) {
    return {
      name: "programs build-sbf",
      cwd: programs,
      command: ["./build-sbf.sh", "--", "--locked"],
    };
  }

  const manifests = needed.map((pkg) => join(pkg.dir, "Cargo.toml"));
  const script = manifests.map(
    (manifest) => `./build-sbf.sh --manifest-path ${manifest} -- --locked`
  );
  return {
    name: "programs build-sbf",
    cwd: programs,
    command: ["bash", "-c", ["set -e", ...script].join("\n")],
  };
}

function programTasks(repo, members, libraries, graph) {
  if (members?.length === 0) return [];

  const programs = join(repo, "programs");
  const flags = packageFlags(members);
  return [
    { name: "programs fmt", cwd: programs, command: ["cargo", "fmt", "--all", "--", "--check"] },
    sbfTasks(programs, libraries, graph),
    {
      name: "programs fixtures",
      cwd: repo,
      command: ["node", "programs/tools/fetch-programs.mjs"],
    },
    {
      name: "programs clippy",
      cwd: programs,
      command: ["cargo", "clippy", "--locked", ...flags, "--all-targets", "--", "-D", "warnings"],
      after: ["programs build-sbf", "programs fixtures"],
    },
    {
      name: "programs test",
      cwd: programs,
      command: ["cargo", "test", "--locked", ...flags],
      after: ["programs clippy"],
    },
  ];
}

/// The verifier's WebAssembly module, which the packages that import the verifier load.
const WASM = {
  name: "verifier wasm",
  command: ["node", "packages/intents-verifier/build-wasm.mjs"],
};

function pnpmTasks(repo, graph, names) {
  const chosen = graph.packages.filter((pkg) => names === undefined || names.includes(pkg.name));
  if (chosen.length === 0) return [];

  const usesVerifier = (pkg) =>
    pkg.name === "@intents/verifier" || pkg.workspace.includes("@intents/verifier");
  const checks = chosen.flatMap((pkg) =>
    PNPM_CHECKS.filter((script) => pkg.scripts[script]).map((script) => ({
      name: `${pkg.name.replace("@intents/", "")} ${script}`,
      cwd: pkg.dir,
      command: ["pnpm", "run", "--silent", script],
      after: usesVerifier(pkg) && script !== "lint" ? [WASM.name] : [],
    }))
  );

  return [{ ...WASM, cwd: repo }, ...checks];
}

/// The check tasks, and a line for each workspace that says what they cover.
export function checkPlan({ repo, changed }) {
  const intentsGraph = cargoGraph(repo);
  const programsGraph = cargoGraph(join(repo, "programs"));
  const npm = pnpmGraph(repo);

  if (!changed) {
    return {
      scope: ["every package of both Cargo workspaces and of the pnpm workspace"],
      tasks: [
        ...intentsTasks(repo, undefined),
        { ...REFRESH_TEST, cwd: repo },
        { ...IDL_CHECK, cwd: repo },
        ...programTasks(repo, undefined, undefined, programsGraph),
        ...pnpmTasks(repo, npm, undefined),
      ],
    };
  }

  const files = changedFiles(repo);
  const intentsTouched = cargoTouched(intentsGraph, files);
  const programsTouched = cargoTouched(programsGraph, files);
  const npmTouched = pnpmTouched(npm, files, new Set(intentsTouched.members));
  const list = (names) => (names.length === 0 ? "nothing" : names.join(", "));
  const touches = (...prefixes) =>
    files.some((file) => prefixes.some((prefix) => relative(repo, file).startsWith(prefix)));

  return {
    scope: [
      `${files.length} changed files against origin/main`,
      `intents: ${list(intentsTouched.members)}`,
      `programs: ${list(programsTouched.members)}`,
      `pnpm: ${list(npmTouched)}`,
    ],
    tasks: [
      ...intentsTasks(repo, intentsTouched.members),
      ...(touches("scripts/refresh-idls", "devnet/stack") ? [{ ...REFRESH_TEST, cwd: repo }] : []),
      ...(touches("scripts/refresh-idls", "definitions/") ? [{ ...IDL_CHECK, cwd: repo }] : []),
      ...programTasks(repo, programsTouched.members, programsTouched.libraries, programsGraph),
      ...pnpmTasks(repo, npm, npmTouched),
    ],
  };
}
