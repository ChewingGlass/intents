// Ships `main` to devnet in one command, in phases:
//
//     node scripts/ship.mjs [--dry-run] [--changed] [--skip <phases>] [--only <phases>] [--jobs <n>]
//
// check    formats, Clippy and tests of both Cargo workspaces, the definitions lint, the check of
//          the vendored IDLs, and the TypeScript packages; `--changed` runs only what the diff
//          against origin/main touches
// plan     writes the devnet definitions and plans the registry steps that they need; it stops ship
//          on a publish that the registry refuses, before the push and the deploy; publish needs it
// push     fast-forwards origin/main to a clean, signed `main`
// build    verified builds of the declared programs whose inputs changed, in `target/ship-cache`
// deploy   upgrades the programs that devnet runs differently, closes buffers, writes changed IDLs
// publish  applies the steps of the plan
// restart  rebuilds the verifier module and the service, restarts Kora, the service and the Vites
// smoke    runs the wallet's browser smoke suite against :5180, then the registry's against its own
//          dev server on :5182, and fails when either fails
//
// A lock file, `target/ship.lock`, lets one ship or host run work in a worktree at a time. A run
// fails when `HEAD` moves during it.
//
// `--dry-run` reads devnet and prints what each phase would do, and changes nothing. The phases that
// read devnet run under Doppler, with `scripts/ship/rpc-door.mjs`. Logs go to `target/ship-logs`.

import { existsSync, mkdirSync, readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the devnet settings.
import { localConfig } from "../devnet/local-config.mjs";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { base58 } from "../packages/intents-client/src/encoding.ts";
import { checkPlan } from "./ship/check.mjs";
import { deploy } from "./ship/deploy.mjs";
import { acquireLock } from "./ship/lock.mjs";
import { build } from "./ship/programs.mjs";
import { plan, publish } from "./ship/publish.mjs";
import { push } from "./ship/push.mjs";
import { restart } from "./ship/restart.mjs";
import { openRpcDoor, runUnderDoppler } from "./ship/rpc-door.mjs";
import { runGraph, runLogged, seconds } from "./ship/tasks.mjs";

const PHASES = ["check", "plan", "push", "build", "deploy", "publish", "restart", "smoke"];
const NEEDS_RPC = new Set(["plan", "deploy", "publish", "restart", "smoke"]);

/// The release that `programs/solana-release` names, as `programs/build-sbf.sh` uses. The 3.1.10
/// `cargo-build-sbf` of `active_release` unlinks the shared rustup SBF toolchains, so ship refuses
/// any other.
const SOLANA_BIN =
  process.env.SHIP_SOLANA_BIN ??
  join(
    homedir(),
    ".local/share/solana/install/releases",
    readFileSync(new URL("../programs/solana-release", import.meta.url), "utf8").trim(),
    "solana-release/bin"
  );

const { values: args } = parseArgs({
  options: {
    "dry-run": { type: "boolean" },
    changed: { type: "boolean" },
    skip: { type: "string", default: "" },
    only: { type: "string", default: "" },
    jobs: { type: "string", default: "4" },
    keypair: {
      type: "string",
      default: process.env.SHIP_KEYPAIR ?? join(homedir(), ".config/solana/id-dev.json"),
    },
  },
});

function chosenPhases() {
  const list = (text) =>
    text
      .split(",")
      .map((phase) => phase.trim())
      .filter(Boolean);
  const named = [...list(args.skip), ...list(args.only)];
  const unknown = named.filter((phase) => !PHASES.includes(phase));
  if (unknown.length > 0)
    throw new Error(`unknown phases ${unknown.join(", ")}. The phases: ${PHASES.join(", ")}`);

  const only = list(args.only);
  const wanted = (phase) =>
    (only.length === 0 || only.includes(phase)) && !list(args.skip).includes(phase);
  return PHASES.filter((phase) => wanted(phase) || (phase === "plan" && wanted("publish")));
}

/// Puts the 4.3.2 release first on the PATH, and checks that `cargo-build-sbf` resolves there.
function useToolchain() {
  if (!existsSync(join(SOLANA_BIN, "cargo-build-sbf")))
    throw new Error(`no Solana 4.3.2 release at ${SOLANA_BIN}`);

  process.env.PATH = `${SOLANA_BIN}:${process.env.PATH}`;
  const found = process.env.PATH.split(":")
    .map((dir) => join(dir, "cargo-build-sbf"))
    .find((path) => existsSync(path));
  if (realpathSync(found) !== realpathSync(join(SOLANA_BIN, "cargo-build-sbf"))) {
    throw new Error(
      `cargo-build-sbf resolves to ${found}, not the 4.3.2 release. Ship refuses it.`
    );
  }
}

async function check(ship) {
  const plan = checkPlan(ship);
  for (const line of plan.scope) console.log(`  ${line}`);

  if (ship.dryRun) {
    for (const task of plan.tasks)
      console.log(`  would run ${task.name}: ${task.command.join(" ").slice(0, 140)}`);
    return;
  }

  const failed = await runGraph(plan.tasks, { jobs: ship.jobs, logs: ship.logs });
  if (failed) throw new Error(`${failed.task.name} failed. See ${failed.result.log}`);
}

/// The smoke suites, in order: the wallet's, whose cases spend, then the registry's, which
/// only reads.
const SMOKE_SUITES = [
  { name: "wallet", app: "apps/wallet", note: "which funds a new vault with 0.06 devnet SOL" },
  { name: "registry", app: "apps/intents-playground", note: "which signs nothing" },
];

/// Runs every suite, then fails when one failed. The page's public RPC calls go to the RPC door, so
/// the public rate limit does not fail a case.
async function smoke(ship, door) {
  const env = door.proxyEnv({
    ...localConfig().smokeEnv,
    WALLET_SMOKE_RPC: door.proxy,
    REGISTRY_SMOKE_RPC: door.proxy,
  });
  const failed = [];
  for (const suite of SMOKE_SUITES) {
    const command = ["pnpm", "-C", join(ship.repo, suite.app), "smoke"];
    if (ship.dryRun) {
      console.log(`  would run ${command.join(" ")}, ${suite.note}`);
      continue;
    }

    const result = await runSmoke(ship, command, env, `smoke-${suite.name}.log`);
    if (!result.ok) failed.push(`the ${suite.name} smoke suite failed. See ${result.log}`);
  }

  if (failed.length > 0) throw new Error(failed.join("; "));
}

/// Runs one Playwright suite, and prints the line of each case and the totals.
async function runSmoke(ship, command, env, logName) {
  const result = await runLogged({ command, cwd: ship.repo, env, log: join(ship.logs, logName) });
  for (const line of result.output
    .split("\n")
    .filter((line) => /^\s+([✓✘-]\s+\d+ |\d+ (passed|failed|skipped))/.test(line))) {
    console.log(`  ${line.trim()}`);
  }

  return result;
}

const RUNNERS = { check, plan, push, build, deploy, publish, restart, smoke };

async function main() {
  const phases = chosenPhases();
  const dryRun = args["dry-run"] ?? false;
  if (phases.some((phase) => NEEDS_RPC.has(phase))) runUnderDoppler();

  useToolchain();
  const repo = new URL("..", import.meta.url).pathname.replace(/\/$/, "");
  const lock = acquireLock(repo, "ship");
  const keypairBytes = JSON.parse(readFileSync(args.keypair, "utf8"));
  const ship = {
    repo,
    dryRun,
    changed: args.changed ?? false,
    jobs: Math.max(1, Number(args.jobs)),
    keypair: args.keypair,
    authority: base58(Uint8Array.from(keypairBytes).subarray(32)),
    logs: join(repo, "target/ship-logs/run"),
  };
  mkdirSync(ship.logs, { recursive: true });

  const door = phases.some((phase) => NEEDS_RPC.has(phase)) ? await openRpcDoor() : undefined;
  console.log(
    `ship ${dryRun ? "--dry-run " : ""}${phases.join(", ")}, authority ${ship.authority}`
  );

  const times = [];
  const started = Date.now();
  for (const phase of phases) {
    console.log(`\n== ${phase}`);
    const phaseStarted = Date.now();
    try {
      await RUNNERS[phase](ship, door);
    } finally {
      times.push(`${phase} ${seconds(Date.now() - phaseStarted)}`);
      console.log(`== ${phase} ${seconds(Date.now() - phaseStarted)}`);
    }
  }

  console.log(`\n${times.join(" · ")}\ntotal ${seconds(Date.now() - started)}`);
  lock.finish();
}

try {
  await main();
} catch (error) {
  console.error(`\nship: ${error.message}`);
  process.exitCode = 1;
}
