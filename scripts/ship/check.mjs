// The checks before a deploy: format, Clippy and tests of both Cargo workspaces, the definitions
// lint, and each TypeScript package's typecheck, Biome and tests. `changed` runs only what the diff
// against `origin/main` touches.
//
// Each workspace runs its Cargo tasks in a chain, because they share one build lock. The programs'
// Clippy and tests load the built programs and the mainnet fixtures, so those come first.

import { existsSync } from "node:fs";
import { join } from "node:path";

import { cargoGraph, cargoTouched, changedFiles, pnpmGraph, pnpmTouched } from "./changed.mjs";

const PNPM_CHECKS = ["typecheck", "lint", "test"];

/// `-p` flags for `members`, or the whole workspace when `members` is `undefined`.
const packageFlags = (members) =>
  members === undefined ? ["--workspace"] : members.flatMap((member) => ["-p", member]);

function intentsTasks(intents, members) {
  if (members?.length === 0) return [];

  const flags = packageFlags(members);
  const lint = members === undefined || members.includes("sdp-intents-cli");
  return [
    { name: "intents fmt", cwd: intents, command: ["cargo", "fmt", "--all", "--", "--check"] },
    {
      name: "intents clippy",
      cwd: intents,
      command: ["cargo", "clippy", "--locked", ...flags, "--all-targets", "--", "-D", "warnings"],
    },
    {
      name: "intents test",
      cwd: intents,
      command: ["cargo", "test", "--locked", ...flags],
      after: ["intents clippy"],
    },
    ...(lint
      ? [
          {
            name: "definitions lint",
            cwd: intents,
            command: ["cargo", "run", "-q", "--locked", "-p", "sdp-intents-cli", "--", "lint"],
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

function programTasks(intents, members, libraries, graph) {
  if (members?.length === 0) return [];

  const programs = join(intents, "programs");
  const flags = packageFlags(members);
  return [
    { name: "programs fmt", cwd: programs, command: ["cargo", "fmt", "--all", "--", "--check"] },
    sbfTasks(programs, libraries, graph),
    {
      name: "programs fixtures",
      cwd: intents,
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
  command: ["node", "packages/sdp-intents-verifier/build-wasm.mjs"],
};

function pnpmTasks(repo, graph, names) {
  const chosen = graph.packages.filter((pkg) => names === undefined || names.includes(pkg.name));
  if (chosen.length === 0) return [];

  const usesVerifier = (pkg) =>
    pkg.name === "@sdp/intents-verifier" || pkg.workspace.includes("@sdp/intents-verifier");
  const checks = chosen.flatMap((pkg) =>
    PNPM_CHECKS.filter((script) => pkg.scripts[script]).map((script) => ({
      name: `${pkg.name.replace("@sdp/", "")} ${script}`,
      cwd: pkg.dir,
      command: ["pnpm", "run", "--silent", script],
      after: usesVerifier(pkg) && script !== "lint" ? [WASM.name] : [],
    }))
  );

  return [{ ...WASM, cwd: repo }, ...checks];
}

/// The check tasks, and a line for each workspace that says what they cover.
export function checkPlan({ repo, intents, changed }) {
  const intentsGraph = cargoGraph(intents);
  const programsGraph = cargoGraph(join(intents, "programs"));
  const npm = pnpmGraph(repo);

  if (!changed) {
    return {
      scope: ["every package of both Cargo workspaces and of the pnpm workspace"],
      tasks: [
        ...intentsTasks(intents, undefined),
        ...programTasks(intents, undefined, undefined, programsGraph),
        ...pnpmTasks(repo, npm, undefined),
      ],
    };
  }

  const files = changedFiles(repo);
  const intentsTouched = cargoTouched(intentsGraph, files);
  const programsTouched = cargoTouched(programsGraph, files);
  const npmTouched = pnpmTouched(npm, files, new Set(intentsTouched.members));
  const list = (names) => (names.length === 0 ? "nothing" : names.join(", "));

  return {
    scope: [
      `${files.length} changed files against origin/main`,
      `intents: ${list(intentsTouched.members)}`,
      `programs: ${list(programsTouched.members)}`,
      `pnpm: ${list(npmTouched)}`,
    ],
    tasks: [
      ...intentsTasks(intents, intentsTouched.members),
      ...programTasks(intents, programsTouched.members, programsTouched.libraries, programsGraph),
      ...pnpmTasks(repo, npm, npmTouched),
    ],
  };
}
