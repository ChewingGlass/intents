import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";

// biome-ignore lint/security/noSecrets: The value pins the public Kora commit.
const REVISION = "938b9b26be9a991b0ca591d9b20a8a945843915f";
const ROOT = new URL("../..", import.meta.url).pathname;
const TARGET = `${ROOT}/target`;
const CACHE = `${TARGET}/kora`;
const BIN = `${TARGET}/kora-bin`;
const PATCHES = ["kora-prefund.patch", "kora-transfer-hook.patch"].map(
  (name) => `${ROOT}/programs/tools/${name}`,
);

function run(binary, args, cwd = ROOT, env = process.env) {
  execFileSync(binary, args, { cwd, env, stdio: "inherit" });
}

function updateDigest(digest, directory, scope = "") {
  const relative = readdirSync(directory).sort();

  for (const name of relative) {
    const path = `${directory}/${name}`;
    const label = `${scope}${name}`;
    const stat = lstatSync(path);
    if (stat.isDirectory()) {
      updateDigest(digest, path, `${label}/`);
    } else {
      const content = stat.isSymbolicLink() ? Buffer.from(readlinkSync(path)) : readFileSync(path);
      digest.update(JSON.stringify([label, stat.mode, content.length]));
      digest.update(content);
    }
  }
}

function ensureRevision() {
  if (!existsSync(`${CACHE}/.git`)) {
    run("git", [
      "clone",
      "--no-checkout",
      "--depth",
      "1",
      "https://github.com/solana-foundation/kora.git",
      CACHE,
    ]);
  }

  try {
    execFileSync("git", ["-C", CACHE, "cat-file", "-e", `${REVISION}^{commit}`], {
      stdio: "ignore",
    });
  } catch {
    run("git", ["-C", CACHE, "fetch", "--depth", "1", "origin", REVISION]);
  }
}

mkdirSync(TARGET, { recursive: true });
ensureRevision();
const work = mkdtempSync(`${TARGET}/kora-build-`);
try {
  const source = `${work}/source`;
  const archive = `${work}/source.tar`;
  mkdirSync(source);
  run("git", ["-C", CACHE, "archive", "--format=tar", `--output=${archive}`, REVISION]);
  run("tar", ["-xf", archive, "-C", source]);
  const gitEnv = { ...process.env, GIT_CEILING_DIRECTORIES: work };
  run("git", ["apply", "--no-index", ...PATCHES], source, gitEnv);

  const digest = createHash("sha256");
  updateDigest(digest, source);
  const sourceSha256 = digest.digest("hex");
  const cargo = (args) =>
    run("cargo", ["+stable", ...args], source, {
      ...process.env,
      CARGO_TARGET_DIR: `${work}/build`,
    });
  cargo([
    "test",
    "--locked",
    "-p",
    "kora-lib",
    "--lib",
    "--",
    "reconstruct_create_account_allow_prefund",
    "mutable_transfer_hook",
    "transfer_without_fee_payer",
  ]);
  cargo(["build", "--locked", "-p", "kora-cli"]);

  mkdirSync(BIN, { recursive: true });
  // `e2e/run-all.sh` computes the same digest with `cat` and `sha256sum`.
  const patches = createHash("sha256");
  for (const patch of PATCHES) {
    patches.update(readFileSync(patch));
  }
  const provenance = {
    revision: REVISION,
    patchesSha256: patches.digest("hex"),
    sourceSha256,
  };
  writeFileSync(`${work}/source.json`, `${JSON.stringify(provenance, null, 2)}\n`);
  renameSync(`${work}/build/debug/kora`, `${BIN}/kora`);
  renameSync(`${work}/source.json`, `${BIN}/source.json`);
  console.log(`Local Kora: ${BIN}/kora (${sourceSha256})`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
