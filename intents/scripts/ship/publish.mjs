// Writes the devnet definitions into a new folder, plans them against the registry, and applies only
// the steps that the plan lists: buffers, publishes, approvals and heads. A second plan must then
// find nothing to do.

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

export async function publish(ship, door) {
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
  if (steps.length === 0) {
    console.log(`  ${HOLDS_EVERY}`);
    return;
  }

  for (const line of steps) console.log(`  ${ship.dryRun ? "would " : ""}${line}`);
  if (ship.dryRun) return;

  await step(ship, door, "apply", cli(ship, "apply", root, PUBLISH_FLAGS));
  const after = await step(ship, door, "check", cli(ship, "plan", root));
  if (!after.includes(HOLDS_EVERY) || planned(after).length > 0) {
    throw new Error(
      `the registry still lacks steps after apply. See ${join(ship.logs, "publish-check.log")}`
    );
  }

  console.log(`  ${HOLDS_EVERY}`);
}
