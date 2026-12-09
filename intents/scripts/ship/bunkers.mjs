// Checks the bunker accounts and the `bunker` organization on devnet with
// `devnet/check-bunkers.mjs`, which sends nothing. The phase fails while devnet holds a bunker in the
// old layout. So the first ship after a deploy that adds the migration instructions skips the phase,
// and runs it after the migration (`devnet/README.md`, "Bunker layout").

import { join } from "node:path";

import { runLogged } from "./tasks.mjs";

/// The lines of the check that are not the RPC note or the stack of its error.
const reported = (output) =>
  output.split("\n").filter((line) => line.trim() !== "" && !/^(RPC: |Error: |\s+at )/.test(line));

export async function bunkers(ship, door) {
  const result = await runLogged({
    command: ["node", "devnet/check-bunkers.mjs"],
    cwd: ship.intents,
    env: door.proxyEnv(),
    log: join(ship.logs, "bunkers.log"),
    redact: door.redact,
  });
  for (const line of reported(result.output)) console.log(`  ${line}`);
  if (result.ok) return;

  if (ship.dryRun) {
    console.log("  the check has findings, so ship would stop here");
    return;
  }

  throw new Error(
    `the bunker check has findings. See ${result.log}. Before the migration, --skip bunkers runs the other phases.`
  );
}
