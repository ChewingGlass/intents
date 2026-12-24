// Rebuilds the verifier module and the service, then restarts the devnet stack: Kora on :18093, the
// service on :8790, the wallet's Vite on :5180 and the playground's on :5181. Each process logs to
// `target/ship-logs/<name>.log`, and Kora and the service run under `supervise.mjs`, which redacts
// the RPC. Each stops by the PID that `ss` shows on its port, and only when that process is the
// expected program.
//
// The local settings come from `devnet/local-config.mjs`.

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, openSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the devnet settings.
import { localConfig } from "../../devnet/local-config.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the devnet stack.
import {
  httpStatus,
  koraArguments,
  koraFeePayer,
  pollUntil,
  relayKeys,
  STACK,
  serviceArguments,
} from "../../devnet/stack.mjs";
// biome-ignore lint/style/noRestrictedImports: The ship scripts share the cluster settings.
import { runLogged } from "./tasks.mjs";

const KORA_PORT = STACK.koraPort;
const SERVICE_PORT = STACK.servicePort;
const SERVICE = `127.0.0.1:${SERVICE_PORT}`;
const READY_MS = 120_000;

/// The PIDs that listen on `port`, from `ss -ltnpH`. The path is absolute, because a command named
/// `ss` earlier on the `PATH` is not iproute2.
function listeners(port) {
  const lines = execFileSync("/usr/bin/ss", ["-ltnpH", `sport = :${port}`], { encoding: "utf8" });
  return [...new Set([...lines.matchAll(/pid=(\d+)/g)].map(([, pid]) => Number(pid)))];
}

const commandLine = (pid) =>
  readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0").filter(Boolean);

/// Stops the process on `port`, if it is `expected`, and waits until the port is free.
async function stopPort(port, expected) {
  for (const pid of listeners(port)) {
    const line = commandLine(pid).join(" ");
    if (!line.includes(expected)) {
      throw new Error(
        `:${port} belongs to PID ${pid}, which is not ${expected}: ${line.slice(0, 120)}`
      );
    }

    process.kill(pid, "SIGTERM");
    console.log(`  stopped PID ${pid} on :${port}`);
  }

  for (let waited = 0; listeners(port).length > 0; waited += 200) {
    if (waited > 10_000) throw new Error(`:${port} is still in use after SIGTERM`);
    await sleep(200);
  }
}

/// Starts a process that outlives ship, with its own session and its output in `log`.
function startDetached({ command, args, cwd, env, log }) {
  const output = openSync(log, "a", 0o600);
  const child = spawn(command, args, {
    cwd,
    env,
    detached: true,
    stdio: ["ignore", output, output],
  });
  child.unref();
}

async function waitFor(name, log, ready) {
  if (!(await pollUntil(ready, { timeoutMs: READY_MS, intervalMs: 500 })))
    throw new Error(`${name} did not start. See ${log}`);
}

/// The environment without the RPC, for a process that does not read it.
const withoutRpc = ({ RPC_URL: _url, RPC_KEY: _key, INTENTS_RPC: _rpc, ...rest }) => rest;

const answers = async (url) => (await httpStatus(url)) === 200;

async function startKora(ship, door, local, keys, logs) {
  const log = join(logs, "kora.log");
  startDetached({
    command: process.execPath,
    args: [join(ship.repo, "scripts/ship/supervise.mjs"), log, "--", local.koraBin, ...koraArguments(ship.repo, KORA_PORT)],
    cwd: ship.repo,
    env: door.keyedEnv({
      SHIP_REDACT_URL: door.url,
      KORA_API_KEY: keys.apiKey,
      INTENTS_KORA_PRIVATE_KEY: keys.privateKey,
    }),
    log,
  });
  await waitFor(
    "Kora",
    log,
    async () => (await koraFeePayer(`http://127.0.0.1:${KORA_PORT}`, keys.apiKey)) === keys.payer
  );
  console.log(`  Kora on :${KORA_PORT} with fee payer ${keys.payer}`);
}

async function startService(ship, door, keys, logs) {
  const log = join(logs, "service.log");
  const service = serviceArguments(SERVICE, `http://127.0.0.1:${KORA_PORT}`);
  startDetached({
    command: process.execPath,
    args: [
      join(ship.repo, "scripts/ship/supervise.mjs"),
      log,
      "--",
      join(ship.repo, "target/debug/intents-service"),
      ...service,
    ],
    cwd: ship.repo,
    env: door.keyedEnv({ SHIP_REDACT_URL: door.url, INTENTS_KORA_API_KEY: keys.apiKey }),
    log,
  });
  await waitFor("the service", log, () => answers(`http://${SERVICE}/v1/registry`));
  console.log(`  service on ${SERVICE}`);
}

async function startVite(ship, { name, app, port }, logs) {
  const dir = join(ship.repo, "apps", app);
  const log = join(logs, `${name}.log`);
  await stopPort(port, "vite");
  startDetached({
    command: join(dir, "node_modules/.bin/vite"),
    args: ["--port", String(port), "--strictPort", "--force"],
    cwd: dir,
    env: withoutRpc(process.env),
    log,
  });
  await waitFor(name, log, () => answers(`http://localhost:${port}/`));
  console.log(`  ${name} on http://localhost:${port}`);
}

const VITES = [
  { name: "wallet", app: "wallet", port: 5180 },
  { name: "playground", app: "intents-playground", port: 5181 },
];

async function rebuild(ship) {
  for (const [name, command, cwd] of [
    ["verifier-wasm", ["node", "packages/intents-verifier/build-wasm.mjs"], ship.repo],
    ["service-build", ["cargo", "build", "-q", "--locked", "-p", "intents-service"], ship.repo],
  ]) {
    const result = await runLogged({ command, cwd, log: join(ship.logs, `restart-${name}.log`) });
    if (!result.ok) throw new Error(`${name} failed. See ${result.log}`);
  }
}

export async function restart(ship, door) {
  const local = localConfig();
  const keys = relayKeys(local.koraDir);
  const logs = join(ship.repo, "target/ship-logs");
  mkdirSync(logs, { recursive: true });

  const running = { kora: listeners(KORA_PORT), service: listeners(SERVICE_PORT) };
  const vites = VITES.map(
    (vite) => `${vite.name} ${listeners(vite.port).length > 0 ? "runs" : "is stopped"}`
  );
  console.log(
    `  Kora ${running.kora.length > 0 ? "runs" : "is stopped"}, the service ${running.service.length > 0 ? "runs" : "is stopped"}, ${vites.join(", ")}`
  );
  if (ship.dryRun) {
    console.log("  would rebuild the verifier module and the service, then restart all four");
    return;
  }

  await rebuild(ship);
  await stopPort(SERVICE_PORT, "intents-service");
  await stopPort(KORA_PORT, "kora");
  await startKora(ship, door, local, keys, logs);
  await startService(ship, door, keys, logs);
  for (const vite of VITES) await startVite(ship, vite, logs);
}
