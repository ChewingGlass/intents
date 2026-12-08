// Writes the IDL of each Anchor program that devnet holds to the Program Metadata program, where
// Solana Explorer reads it to decode instructions:
//
//     node devnet/idls.mjs --keypair <upgrade authority> [--doppler] [--dry-run]
//
// `--dry-run` prints each IDL that it would write, and writes none.
//
// The RPC comes from `scripts/rpc.mjs`. The `solana` and `program-metadata` calls read it from a
// temporary Solana CLI config, never from their command lines.
//
// The programs use Anchor v2, which has no IDL account instructions. Its `anchor idl init` also
// writes through the Program Metadata program. Only the upgrade authority writes the canonical IDL.

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc, solanaConfig } from "../scripts/rpc.mjs";

const { values: args } = parseArgs({
  options: {
    keypair: { type: "string" },
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
  },
});

if (!args.keypair) throw new Error("--keypair <upgrade authority> is required");

const rpc = await resolveRpc("devnet");
const redact = redactor(rpc);
const solana = solanaConfig(rpc);

const PROGRAMS = "programs";
const IDLS = join(PROGRAMS, "target/idl");
const PROGRAM_METADATA = "@solana-program/program-metadata@0.11.0";
const MISSING_PROGRAM = "Unable to find the account";
const MISSING_METADATA = "Account not found";

function run(command, commandArgs, options = {}) {
  try {
    return execFileSync(command, commandArgs, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      ...options,
    });
  } catch (error) {
    error.message = redact(error.message);
    error.stdout = redact(`${error.stdout ?? ""}`);
    error.stderr = redact(`${error.stderr ?? ""}`);
    throw error;
  }
}

const programMetadata = (commandArgs, options) =>
  run(
    "npx",
    ["--yes", `--package=${PROGRAM_METADATA}`, "--", "program-metadata", ...commandArgs],
    { env: solana.env, ...options },
  );

/// The deployed program, or `undefined` when devnet does not hold the address.
function deployedProgram(address) {
  try {
    return JSON.parse(run("solana", ["program", "show", "--config", solana.path, "--output", "json", address]));
  } catch (error) {
    if (`${error.stderr}${error.stdout}`.includes(MISSING_PROGRAM)) return undefined;
    throw error;
  }
}

/// The canonical IDL that devnet holds for the program, or `undefined` when it holds none.
function publishedIdl(address) {
  try {
    return JSON.parse(programMetadata(["fetch", "idl", address]));
  } catch (error) {
    if (`${error.stderr}${error.stdout}`.includes(MISSING_METADATA)) return undefined;
    throw error;
  }
}

run("cargo", ["run", "-q", "-p", "sdp-intents-idl"], { cwd: PROGRAMS, stdio: "inherit" });

const authority = run("solana", ["address", "--keypair", args.keypair]).trim();

for (const name of readdirSync(IDLS).filter((file) => file.endsWith(".json")).sort()) {
  const path = join(IDLS, name);
  const idl = JSON.parse(readFileSync(path, "utf8"));
  const program = deployedProgram(idl.address);

  if (!program) {
    console.log(`skip ${idl.metadata.name}: devnet has no program at ${idl.address}`);
    continue;
  }

  if (program.authority !== authority) {
    throw new Error(`${idl.metadata.name}: the upgrade authority is ${program.authority}, not ${authority}`);
  }

  if (JSON.stringify(publishedIdl(idl.address)) === JSON.stringify(idl)) {
    console.log(`keep ${idl.metadata.name}: devnet holds this IDL`);
    continue;
  }

  if (args["dry-run"]) {
    console.log(`would write ${idl.metadata.name} to ${idl.address}`);
    continue;
  }

  console.log(`write ${idl.metadata.name} to ${idl.address}`);
  programMetadata(["--keypair", args.keypair, "write", "idl", idl.address, path], { stdio: "inherit" });
}
