// Writes the devnet definitions into a new folder and plans them against the registry. The plan
// fails on a publish that the registry refuses, so ship plans before it pushes or deploys. The
// deploy only upgrades programs, so devnet holds the same programs after it, and the tree stays the
// tree to publish. Then ship applies only the steps that the plan lists: organizations, buffers,
// publishes, approvals, heads and authorities. A second plan must then find nothing to do.
// `apply` creates each organization that the registry lacks.

import { readdirSync, rmSync } from "node:fs";
import { join } from "node:path";

import { runLogged } from "./tasks.mjs";

const HOLDS_EVERY = "The registry holds every definition.";

/// Devnet takes these at once without dropping writes. A packed transaction that fails runs again
/// one step at a time.
const PUBLISH_FLAGS = ["--parallel-writes", "8", "--steps-per-transaction", "8"];

async function step(ship, door, name, command) {
  const result = await runLogged({
    command,
    cwd: ship.repo,
    env: door.proxyEnv(),
    log: join(ship.logs, `publish-${name}.log`),
    redact: door.redact,
  });
  const lines = result.output.split("\n");
  const refusals = lines.filter((line) => /^\s*refused: /.test(line));
  for (const line of refusals) console.log(`  ${line.trim()}`);
  if (refusals.length > 0)
    throw new Error(`the registry refuses ${refusals.length} publishes, so ship stops here`);
  if (!result.ok) {
    for (const line of lines.filter((line) => line.startsWith("error: "))) console.log(`  ${line}`);
    throw new Error(`publish ${name} failed. See ${result.log}`);
  }

  return result.output;
}

const cli = (ship, command, root, extra = []) => [
  "cargo",
  "run",
  "-q",
  "--locked",
  "-p",
  "sdp-intents-cli",
  "--",
  command,
  "--keypair",
  ship.keypair,
  "--root",
  root,
  ...extra,
];

/// The lines of a plan that name a step.
const planned = (output) =>
  output.split("\n").filter((line) => / \(\d+ transactions?\)$/.test(line));

/// Keeps only the newest generated folder.
function removeOlder(folder, keep) {
  for (const name of readdirSync(folder).filter(
    (name) => name.startsWith("definitions-") && name !== keep
  )) {
    rmSync(join(folder, name), { recursive: true, force: true });
  }
}

export async function plan(ship, door) {
  const folder = join(ship.repo, "target/ship");
  const name = `definitions-${new Date().toISOString().replaceAll(/[:.]/g, "-")}`;
  const root = join(folder, name);

  const written = await step(ship, door, "generate", [
    "node",
    "devnet/definitions.mjs",
    "--out",
    root,
  ]);
  for (const line of written.split("\n").filter((line) => line.startsWith("wrote ")))
    console.log(`  ${line}`);

  const steps = planned(await step(ship, door, "plan", cli(ship, "plan", root)));
  removeOlder(folder, name);
  ship.registryPlan = { root, steps };

  console.log("  the registry refuses no publish");
  for (const line of steps) console.log(`  ${line}`);
  if (steps.length === 0) console.log(`  ${HOLDS_EVERY}`);
}

/// Writes the devnet scope defaults, which the registry copies into the own scope of each new
/// wallet. The registry admin signs. The command changes nothing when the stored defaults match.
async function scopeDefaults(ship, door) {
  if (ship.dryRun) {
    console.log("  would write the devnet scope defaults when they differ from the cluster's rules");
    return;
  }

  const command = ["cargo", "run", "-q", "--locked", "-p", "sdp-intents-cli", "--"];
  const output = await step(ship, door, "scope-defaults", [
    ...command,
    "set-scope-defaults",
    "--keypair",
    ship.keypair,
    "--cluster",
    "devnet",
  ]);
  for (const line of output.split("\n").filter((line) => line.includes("scope defaults")))
    console.log(`  ${line}`);
}

export async function publish(ship, door) {
  const { root, steps } = ship.registryPlan;
  if (steps.length === 0) {
    console.log(`  ${HOLDS_EVERY}`);
    await scopeDefaults(ship, door);
    return;
  }

  if (ship.dryRun) {
    console.log(`  would apply the ${steps.length} steps of the plan`);
    await scopeDefaults(ship, door);
    return;
  }

  await step(ship, door, "apply", cli(ship, "apply", root, PUBLISH_FLAGS));
  const after = await step(ship, door, "check", cli(ship, "plan", root));
  if (!after.includes(HOLDS_EVERY) || planned(after).length > 0) {
    throw new Error(
      `the registry still lacks steps after apply. See ${join(ship.logs, "publish-check.log")}`
    );
  }

  console.log(`  ${HOLDS_EVERY}`);
  await scopeDefaults(ship, door);
}
