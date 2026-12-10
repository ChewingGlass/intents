// Starts the devnet stack in the foreground: a Kora relay, then the intents service with that relay.
// The service holds no key. Only Kora holds the fee payer's key.
//
//     node devnet/start.mjs [--doppler] [--kora-port 18093] [--listen 127.0.0.1:8790]
//
// The RPC comes from `scripts/rpc.mjs`. `devnet/local-config.mjs` reads `KORA_DIR`, `KORA_BIN` and
// the sponsored owners. `KORA_DIR` holds the fee payer `fee-payer.json` and the relay's `api-key`,
// which the script makes when it is missing. A Kora that answers on its port with that key stays,
// and the script uses it. The logs in `target/devnet` hold `<redacted>` in place of the RPC.

import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the surfnet helpers.
import { base58, SYSTEM } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { pipeRedacted, redactor, resolveRpc, rpcEnv } from "../scripts/rpc.mjs";
import { localConfig, sponsorFlags } from "./local-config.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "kora-port": { type: "string", default: "18093" },
    listen: { type: "string", default: "127.0.0.1:8790" },
  },
});

const ROOT = new URL("..", import.meta.url).pathname;
const LOGS = `${ROOT}target/devnet`;
const LOCAL = localConfig();
const KORA_DIR = LOCAL.koraDir;
const KORA_BIN = LOCAL.koraBin;
const KORA = `http://127.0.0.1:${args["kora-port"]}`;
const SERVICE = `http://${args.listen}`;
const RELAY_FEE = "5000";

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

async function payerSigner(apiKey) {
  try {
    const response = await fetch(KORA, {
      method: "POST",
      signal: AbortSignal.timeout(2000),
      headers: { "content-type": "application/json", "x-api-key": apiKey },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getPayerSigner", params: {} }),
    });
    return (await response.json()).result?.signer_address;
  } catch {
    return undefined;
  }
}

async function answers(url) {
  try {
    await fetch(url, { signal: AbortSignal.timeout(2000) });
    return true;
  } catch {
    return false;
  }
}

async function waitFor(ready, name) {
  for (let attempt = 0; attempt < 120; attempt++) {
    if (await ready()) return;
    if (children.size === 0 || process.exitCode !== undefined) break;

    await sleep(1000);
  }

  stop(1);
  throw new Error(`${name} did not start. See ${LOGS}/${name}.log`);
}

function relayKeys() {
  const payerPath = `${KORA_DIR}/fee-payer.json`;
  if (!existsSync(payerPath)) {
    throw new Error(
      `Make a devnet fee payer: solana-keygen new -o ${payerPath}, then fund it at faucet.solana.com`
    );
  }

  const keyPath = `${KORA_DIR}/api-key`;
  if (!existsSync(keyPath))
    writeFileSync(keyPath, randomBytes(32).toString("hex"), { mode: 0o600 });

  const payer = Uint8Array.from(JSON.parse(readFileSync(payerPath, "utf8")));
  return {
    apiKey: readFileSync(keyPath, "utf8").trim(),
    payer: base58(payer.slice(32)),
    privateKey: base58(payer),
  };
}

async function startKora({ apiKey, payer, privateKey }) {
  if ((await payerSigner(apiKey)) === payer) {
    console.error(`Kora: running on ${KORA} with fee payer ${payer}`);
    return;
  }

  if (await answers(KORA))
    throw new Error(`${KORA} answers, but not as Kora with this API key and fee payer`);

  const kora = [
    "--config",
    `${ROOT}devnet/kora.toml`,
    "rpc",
    "start",
    "--port",
    args["kora-port"],
    "--signers-config",
    `${ROOT}devnet/kora-signers.toml`,
  ];
  start(
    "kora",
    KORA_BIN,
    kora,
    rpcEnv(rpc, { KORA_API_KEY: apiKey, INTENTS_KORA_PRIVATE_KEY: privateKey })
  );
  await waitFor(async () => (await payerSigner(apiKey)) === payer, "kora");
  console.error(`Kora: started on ${KORA} with fee payer ${payer}`);
}

async function startService(apiKey) {
  if (await answers(`${SERVICE}/v1/registry`))
    throw new Error(`${SERVICE} serves already. Stop that service first.`);

  execFileSync("cargo", ["build", "-q", "-p", "sdp-intents-service"], {
    cwd: ROOT,
    stdio: "inherit",
  });
  const service = [
    "run",
    "-q",
    "-p",
    "sdp-intents-service",
    "--",
    "--cluster",
    "devnet",
    "--listen",
    args.listen,
    "--bunker-kora",
    KORA,
    "--bunker-relay-fee",
    RELAY_FEE,
    "--bunker-relay-mint",
    SYSTEM,
    ...sponsorFlags(LOCAL.sponsor ?? { kind: "none" }),
  ];
  if (!LOCAL.sponsor) console.error(`Service: no sponsored registrations. See ${LOCAL.file}`);
  start("service", "cargo", service, rpcEnv(rpc, { INTENTS_KORA_API_KEY: apiKey }));
  await waitFor(() => answers(`${SERVICE}/v1/registry`), "service");
  console.error(`Service: ${SERVICE}. Ctrl-C stops what this script started.`);
}

try {
  mkdirSync(LOGS, { recursive: true, mode: 0o700 });
  mkdirSync(KORA_DIR, { recursive: true, mode: 0o700 });
  const keys = relayKeys();
  await startKora(keys);
  await startService(keys.apiKey);
} catch (error) {
  console.error(redact(error.message));
  stop(1);
}
