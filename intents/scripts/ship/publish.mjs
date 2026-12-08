// Writes the devnet definitions into a new folder and plans them against the registry. The plan
// fails on a publish that the registry refuses, so ship plans before it pushes or deploys. The
// deploy only upgrades programs, so devnet holds the same programs after it, and the tree stays the
// tree to publish. Then ship applies only the steps that the plan lists: buffers, publishes,
// approvals and heads. A second plan must then find nothing to do.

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
    cwd: ship.intents,
    env: door.proxyEnv(),
    log: join(ship.logs, `publish-${name}.log`),
    redact: door.redact,
  });
  const refusals = result.output.split("\n").filter((line) => /^\s*refused: /.test(line));
  for (const line of refusals) console.log(`  ${line.trim()}`);
  if (refusals.length > 0)
    throw new Error(`the registry refuses ${refusals.length} publishes, so ship stops here`);
  if (!result.ok) throw new Error(`publish ${name} failed. See ${result.log}`);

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
  const folder = join(ship.intents, "target/ship");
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

export async function publish(ship, door) {
  const { root, steps } = ship.registryPlan;
  if (steps.length === 0) {
    console.log(`  ${HOLDS_EVERY}`);
    return;
  }

  if (ship.dryRun) {
    console.log(`  would apply the ${steps.length} steps of the plan`);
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
}
