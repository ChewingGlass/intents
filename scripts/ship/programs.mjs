// The programs that devnet runs, as `devnet/programs.json` declares them in deploy order, and their
// verified builds.
//
// A build is named by a hash of its inputs at HEAD: the git blobs of the program's crate and of
// every path crate that it builds with, the programs workspace's manifest and lockfile, the
// toolchain files, `verified-build.sh`, which pins the image, and the features. `verified-build.sh`
// builds a `git archive` of HEAD, so uncommitted files are not inputs. A build lands in
// `target/ship-cache/<library>/<inputs>.so`, and a later run with the same inputs uses it.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

import { cargoGraph } from "./changed.mjs";
import { runLogged } from "./tasks.mjs";

const WORKSPACE_INPUTS = [
  "programs/Cargo.toml",
  "programs/Cargo.lock",
  "programs/verified-build.sh",
  "rust-toolchain.toml",
  "programs/rust-toolchain.toml",
  ".cargo",
  "programs/.cargo",
];
const NOT_BUILT = ["tests", "benches", "examples"];
/// An Anchor `declare_id!`, or the `ID` constant of a pinocchio program.
const DECLARED_ID = /(?:declare_id!\(|pub const ID: Address = Address::from_str_const\()"([1-9A-HJ-NP-Za-km-z]{32,44})"\)/;

/// The SHA-256 of an executable without its trailing zeros, as `solana-verify` computes it for a
/// file and for a program's data.
export function executableHash(bytes) {
  let end = bytes.length;
  while (end > 0 && bytes[end - 1] === 0) end -= 1;
  return createHash("sha256").update(bytes.subarray(0, end)).digest("hex");
}

/// The declared programs, each with its crate, checked against the crate's `declare_id!`.
export function declaredPrograms(repo) {
  const { programs } = JSON.parse(readFileSync(join(repo, "devnet/programs.json"), "utf8"));
  const graph = cargoGraph(join(repo, "programs"));

  return programs.map((program) => {
    const pkg = graph.packages.find((candidate) => candidate.libraries.includes(program.library));
    if (!pkg)
      throw new Error(`devnet/programs.json names ${program.library}, which no crate builds`);

    const declared = readFileSync(join(pkg.dir, "src/lib.rs"), "utf8").match(DECLARED_ID)?.[1];
    if (declared !== program.address) {
      throw new Error(
        `${program.library}: devnet/programs.json names ${program.address}, the crate ${declared}`
      );
    }

    return { ...program, pkg, graph };
  });
}

/// The path crates that `name` builds with, itself included.
function buildCrates(graph, name) {
  const seen = new Set([name]);
  const queue = [name];
  while (queue.length > 0) {
    for (const dep of graph.dependencies.get(queue.pop()) ?? []) {
      if (!seen.has(dep)) {
        seen.add(dep);
        queue.push(dep);
      }
    }
  }

  return graph.packages.filter((pkg) => seen.has(pkg.name));
}

/// The hash of the program's build inputs at HEAD.
export function inputsHash(ship, program) {
  const crates = buildCrates(program.graph, program.pkg.name).map((pkg) =>
    relative(ship.repo, pkg.dir)
  );
  const blobs = execFileSync(
    "git",
    ["-C", ship.repo, "ls-tree", "-r", "HEAD", "--", ...crates, ...WORKSPACE_INPUTS],
    {
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    }
  )
    .split("\n")
    .filter(
      (line) =>
        line &&
        !crates.some((crate) => NOT_BUILT.some((dir) => line.includes(`\t${crate}/${dir}/`)))
    );

  return createHash("sha256")
    .update(JSON.stringify({ library: program.library, features: program.features, blobs }))
    .digest("hex");
}

const cacheDir = (ship, program) => join(ship.repo, "target/ship-cache", program.library);

/// The cached build of the program's inputs, or `undefined`.
export function cachedBuild(ship, program) {
  const inputs = inputsHash(ship, program);
  const so = join(cacheDir(ship, program), `${inputs}.so`);
  if (!existsSync(so)) return { inputs, build: undefined };

  const meta = JSON.parse(readFileSync(so.replace(/\.so$/, ".json"), "utf8"));
  const hash = executableHash(readFileSync(so));
  if (hash !== meta.executableHash) throw new Error(`${so} does not match its record. Delete it.`);

  return { inputs, build: { so, ...meta } };
}

/// Builds the program with `verified-build.sh` and caches the build under its inputs.
export async function verifiedBuild(ship, program, inputs) {
  const dir = cacheDir(ship, program);
  const out = join(dir, `work-${inputs}`);
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });

  const features = program.features.length > 0 ? ["--features", program.features.join(",")] : [];
  const result = await runLogged({
    command: [join(ship.repo, "programs/verified-build.sh"), program.library, out, ...features],
    cwd: join(ship.repo, "programs"),
    log: join(ship.logs, `build-${program.library}.log`),
  });
  if (!result.ok)
    throw new Error(`the verified build of ${program.library} failed. See ${result.log}`);

  const lines = result.output.trim().split("\n");
  const printed = lines.at(-1).trim();
  const commit = lines.find((line) => line.startsWith("commit "))?.slice("commit ".length);
  const built = join(out, `${program.library}.so`);
  const hash = executableHash(readFileSync(built));
  if (hash !== printed) {
    throw new Error(
      `${program.library}: solana-verify printed ${printed}, the file hashes to ${hash}`
    );
  }

  const so = join(dir, `${inputs}.so`);
  renameSync(built, so);
  writeFileSync(
    so.replace(/\.so$/, ".json"),
    JSON.stringify({ executableHash: hash, commit }, null, 2)
  );
  rmSync(out, { recursive: true, force: true });

  return { so, executableHash: hash, commit };
}

/// Runs `work` for each item, at most `jobs` at once. It rejects with the first failure, after the
/// running items end.
export async function eachLimited(items, jobs, work) {
  const queue = [...items];
  const results = [];
  let failure;
  const worker = async () => {
    while (queue.length > 0 && !failure) {
      const item = queue.shift();
      try {
        results.push(await work(item));
      } catch (error) {
        failure ??= error;
      }
    }
  };

  await Promise.all(Array.from({ length: Math.min(jobs, items.length) }, worker));
  if (failure) throw failure;

  return results;
}

export async function build(ship) {
  const programs = declaredPrograms(ship.repo);
  const states = programs.map((program) => ({ program, ...cachedBuild(ship, program) }));

  for (const { program, inputs, build } of states) {
    const state = build
      ? `cached ${build.executableHash.slice(0, 16)}`
      : "inputs changed, needs a build";
    console.log(`  ${program.library.padEnd(20)} ${inputs.slice(0, 12)} ${state}`);
  }

  const needed = states.filter((state) => !state.build);
  if (needed.length === 0) {
    console.log("  every build is cached");
    return;
  }

  if (ship.dryRun) {
    console.log(`  would build ${needed.map((state) => state.program.library).join(", ")}`);
    return;
  }

  await eachLimited(needed, ship.jobs, async ({ program, inputs }) => {
    const started = Date.now();
    const built = await verifiedBuild(ship, program, inputs);
    const time = ((Date.now() - started) / 1000).toFixed(1);
    console.log(
      `  built ${program.library.padEnd(20)} ${built.executableHash.slice(0, 16)} ${time}s`
    );
  });
}
