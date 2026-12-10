// Writes the devnet definitions into a new folder and plans them against the registry. The plan
// fails on a publish that the registry refuses, so ship plans before it pushes or deploys. The
// deploy only upgrades programs, so devnet holds the same programs after it, and the tree stays the
// tree to publish. Then ship applies only the steps that the plan lists: organizations, buffers,
// publishes, approvals, heads and authorities. A second plan must then find nothing to do.
//
// The tree holds the organization `bunker`, whose authority must be the bunker program's upgrade
// authority. The plan stops when the tree pins another authority for it. `apply` creates each
// organization that the registry lacks, so the first publish creates `bunker`.

import { readdirSync, rmSync } from "node:fs";
import { join } from "node:path";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the bunker accounts.
import { BUNKER_ORGANIZATION, pinFinding, pinnedAuthority } from "../../devnet/bunker-accounts.mjs";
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

  const pinned = pinnedAuthority(join(root, BUNKER_ORGANIZATION, "organization.json"));
  const mismatch = await pinFinding(door.call, pinned);
  if (mismatch) throw new Error(mismatch);
  console.log(`  the tree pins the upgrade authority ${pinned} for ${BUNKER_ORGANIZATION}`);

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
