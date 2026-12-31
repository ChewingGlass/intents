// Upgrades each declared program whose devnet executable differs from its cached build, in the
// order of `devnet/programs.json`, then checks the hash on devnet again. Then it closes the
// authority's leftover buffers and writes each IDL that changed, with `devnet/idls.mjs`.
//
// Ship only upgrades. A program that devnet does not hold needs its program keypair for the first
// deploy, so ship stops there.

import { join } from "node:path";

// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { base58 } from "../../packages/intents-client/src/encoding.ts";
import { cachedBuild, declaredPrograms, executableHash } from "./programs.mjs";
import { solana } from "./rpc-door.mjs";
import { runLogged } from "./tasks.mjs";

/// The upgradeable loader's program account holds its data account at bytes 4..36. The data account
/// holds the upgrade authority at 13..45, after its `Some` byte at 12, and the executable from 45.
const PROGRAM_DATA_ADDRESS = [4, 36];
const AUTHORITY_SOME = 12;
const AUTHORITY = [13, 45];
const EXECUTABLE = 45;
const DEPLOY_FLAGS = ["--max-sign-attempts", "100", "--with-compute-unit-price", "20000"];

async function account(door, address) {
  const result = await door.call("getAccountInfo", [
    address,
    { encoding: "base64", commitment: "confirmed" },
  ]);
  return result.value && Buffer.from(result.value.data[0], "base64");
}

/// The program's executable hash and upgrade authority on devnet, or `undefined` when it is absent.
export async function deployedProgram(door, address) {
  const program = await account(door, address);
  if (!program) return undefined;

  const data = await account(door, base58(program.subarray(...PROGRAM_DATA_ADDRESS)));
  if (!data) throw new Error(`${address} has no program data account`);

  return {
    hash: executableHash(data.subarray(EXECUTABLE)),
    authority: data[AUTHORITY_SOME] === 1 ? base58(data.subarray(...AUTHORITY)) : undefined,
  };
}

/// Each declared program with its cached build and its state on devnet.
async function comparison(ship, door) {
  return Promise.all(
    declaredPrograms(ship.repo).map(async (program) => ({
      program,
      build: cachedBuild(ship, program).build,
      deployed: await deployedProgram(door, program.address),
    }))
  );
}

async function upgrade(ship, door, { program, build }) {
  const started = Date.now();
  await solana(door, ship.keypair, [
    "program",
    "deploy",
    build.so,
    "--program-id",
    program.address,
    "--upgrade-authority",
    ship.keypair,
    ...DEPLOY_FLAGS,
  ]);

  const after = await deployedProgram(door, program.address);
  if (after?.hash !== build.executableHash) {
    throw new Error(
      `${program.library}: devnet holds ${after?.hash} after the deploy, not ${build.executableHash}`
    );
  }

  const time = ((Date.now() - started) / 1000).toFixed(1);
  console.log(
    `  deployed ${program.library} ${build.executableHash.slice(0, 16)}, checked on devnet, ${time}s`
  );
}

async function closeBuffers(ship, door) {
  const shown = JSON.parse(
    await solana(door, ship.keypair, [
      "program",
      "show",
      "--buffers",
      "--buffer-authority",
      ship.authority,
      "--output",
      "json",
    ])
  );
  const buffers = shown.buffers ?? [];
  if (buffers.length === 0) {
    console.log("  no leftover buffers");
    return;
  }

  console.log(`  ${buffers.length} leftover buffers of ${ship.authority}`);
  if (ship.dryRun) return;

  await solana(door, ship.keypair, ["program", "close", "--buffers", "--authority", ship.keypair]);
  console.log("  closed them");
}

async function writeIdls(ship, door) {
  const result = await runLogged({
    command: [
      "node",
      "devnet/idls.mjs",
      "--keypair",
      ship.keypair,
      ...(ship.dryRun ? ["--dry-run"] : []),
    ],
    cwd: ship.repo,
    env: door.proxyEnv(),
    log: join(ship.logs, "idls.log"),
    redact: door.redact,
  });
  if (!result.ok) throw new Error(`devnet/idls.mjs failed. See ${result.log}`);

  for (const line of result.output
    .split("\n")
    .filter((line) => /^(keep|write|would|skip) /.test(line))) {
    console.log(`  idl: ${line}`);
  }
}

/// The number of the guard's accounts on devnet in each retired layout.
export async function deploy(ship, door) {
  const states = await comparison(ship, door);

  for (const { program, deployed } of states) {
    if (!deployed)
      throw new Error(
        `devnet holds no program at ${program.address}. Its first deploy needs its keypair.`
      );
    if (deployed.authority !== ship.authority) {
      throw new Error(
        `${program.library}: the upgrade authority is ${deployed.authority}, not ${ship.authority}`
      );
    }
  }

  const stale = states.filter(({ build, deployed }) => build?.executableHash !== deployed.hash);
  for (const { program, build, deployed } of states) {
    const state = !build
      ? "no build of HEAD yet: run the build phase"
      : build.executableHash === deployed.hash
        ? "devnet runs this build"
        : `differs: devnet ${deployed.hash.slice(0, 16)}, build ${build.executableHash.slice(0, 16)}`;
    console.log(`  ${program.library.padEnd(20)} ${state}`);
  }

  const unbuilt = stale.filter(({ build }) => !build);
  if (unbuilt.length > 0 && !ship.dryRun) {
    throw new Error(
      `no cached build of ${unbuilt.map(({ program }) => program.library).join(", ")}`
    );
  }

  if (ship.dryRun) {
    console.log(
      stale.length === 0 ? "  nothing to deploy" : `  would deploy ${stale.length} programs`
    );
  } else {
    for (const state of stale) await upgrade(ship, door, state);
  }

  await closeBuffers(ship, door);
  await writeIdls(ship, door);
}
