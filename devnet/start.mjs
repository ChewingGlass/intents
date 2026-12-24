// Starts the devnet stack in the foreground: a Kora relay, then the intents service with that relay.
// The service holds no key. Only Kora holds the fee payer's key.
//
//     node devnet/start.mjs [--doppler] [--kora-port 18093] [--listen 127.0.0.1:8790]
//
// The RPC comes from `scripts/rpc.mjs`. `devnet/local-config.mjs` reads `KORA_DIR` and `KORA_BIN`.
// `KORA_DIR` holds the fee payer `fee-payer.json` and the relay's `api-key`,
// which the script makes when it is missing. A Kora that answers on its port with that key stays,
// and the script uses it. The logs in `target/devnet` hold `<redacted>` in place of the RPC.

import { execFileSync, spawn } from "node:child_process";
import { createWriteStream, mkdirSync } from "node:fs";
import { parseArgs } from "node:util";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { pipeRedacted, redactor, resolveRpc, rpcEnv } from "../scripts/rpc.mjs";
import { localConfig } from "./local-config.mjs";
import {
  httpStatus,
  koraArguments,
  koraFeePayer,
  pollUntil,
  relayKeys,
  serviceArguments,
  STACK,
} from "./stack.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "kora-port": { type: "string", default: String(STACK.koraPort) },
    listen: { type: "string", default: `127.0.0.1:${STACK.servicePort}` },
  },
});

const ROOT = new URL("..", import.meta.url).pathname;
const LOGS = `${ROOT}target/devnet`;
const LOCAL = localConfig();
const KORA_DIR = LOCAL.koraDir;
const KORA_BIN = LOCAL.koraBin;
const KORA = `http://127.0.0.1:${args["kora-port"]}`;
const SERVICE = `http://${args.listen}`;

const rpc = await resolveRpc("devnet");
const redact = redactor(rpc);
const children = new Set();

function stop(code) {
  for (const child of children) child.kill("SIGTERM");
  process.exitCode ??= code;
}

process.on("SIGINT", () => stop(0));
process.on("SIGTERM", () => stop(0));

function start(name, binary, binaryArgs, env) {
  const log = createWriteStream(`${LOGS}/${name}.log`, { flags: "a", mode: 0o600 });
  const child = spawn(binary, binaryArgs, { cwd: ROOT, stdio: ["ignore", "pipe", "pipe"], env });
  pipeRedacted(child.stdout, log, redact);
  pipeRedacted(child.stderr, log, redact);
  children.add(child);

  child.on("error", (error) => console.error(`${name}: ${redact(error.message)}`));
  child.on("exit", (code) => {
    children.delete(child);
    console.error(`${name} stopped. See ${LOGS}/${name}.log`);
    stop(code ?? 1);
  });

  return child;
}

const answers = async (url) => (await httpStatus(url)) !== null;

async function waitFor(ready, name) {
  const started = await pollUntil(ready, {
    timeoutMs: 120_000,
    intervalMs: 1000,
    giveUp: () => children.size === 0 || process.exitCode !== undefined,
  });
  if (started) return;

  stop(1);
  throw new Error(`${name} did not start. See ${LOGS}/${name}.log`);
}

async function startKora({ apiKey, payer, privateKey }) {
  if ((await koraFeePayer(KORA, apiKey)) === payer) {
    console.error(`Kora: running on ${KORA} with fee payer ${payer}`);
    return;
  }

  if (await answers(KORA))
    throw new Error(`${KORA} answers, but not as Kora with this API key and fee payer`);

  start(
    "kora",
    KORA_BIN,
    koraArguments(ROOT, args["kora-port"]),
    rpcEnv(rpc, { KORA_API_KEY: apiKey, INTENTS_KORA_PRIVATE_KEY: privateKey })
  );
  await waitFor(async () => (await koraFeePayer(KORA, apiKey)) === payer, "kora");
  console.error(`Kora: started on ${KORA} with fee payer ${payer}`);
}

async function startService(apiKey) {
  if (await answers(`${SERVICE}/v1/registry`))
    throw new Error(`${SERVICE} serves already. Stop that service first.`);

  execFileSync("cargo", ["build", "-q", "-p", "intents-service"], {
    cwd: ROOT,
    stdio: "inherit",
  });
  start(
    "service",
    "cargo",
    ["run", "-q", "-p", "intents-service", "--", ...serviceArguments(args.listen, KORA)],
    rpcEnv(rpc, { INTENTS_KORA_API_KEY: apiKey })
  );
  await waitFor(() => answers(`${SERVICE}/v1/registry`), "service");
  console.error(`Service: ${SERVICE}. Ctrl-C stops what this script started.`);
}

try {
  mkdirSync(LOGS, { recursive: true, mode: 0o700 });
  mkdirSync(KORA_DIR, { recursive: true, mode: 0o700 });
  const keys = relayKeys(KORA_DIR, { createApiKey: true });
  await startKora(keys);
  await startService(keys.apiKey);
} catch (error) {
  console.error(redact(error.message));
  stop(1);
}
