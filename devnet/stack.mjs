// What the foreground start of `devnet/start.mjs` and the detached restart of
// `scripts/ship/restart.mjs` share: the ports, the relay fee, the arguments of Kora and of the
// service, the relay keys, and the checks that a process answers.

import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { base58 } from "../packages/intents-client/src/encoding.ts";

const SYSTEM_PROGRAM = "11111111111111111111111111111111";

export const STACK = {
  koraPort: 18093,
  servicePort: 8790,
  relayFee: "5000",
  relayMint: SYSTEM_PROGRAM,
};

/// The keys of the relay in `koraDir`. The fee payer is a Solana CLI keypair file. `createApiKey`
/// makes the API key when the file is missing.
export function relayKeys(koraDir, { createApiKey = false } = {}) {
  const payerPath = join(koraDir, "fee-payer.json");
  if (!existsSync(payerPath)) {
    throw new Error(
      `Make a devnet fee payer: solana-keygen new -o ${payerPath}, then fund it at faucet.solana.com`
    );
  }

  const keyPath = join(koraDir, "api-key");
  if (createApiKey && !existsSync(keyPath))
    writeFileSync(keyPath, randomBytes(32).toString("hex"), { mode: 0o600 });

  const payer = Uint8Array.from(JSON.parse(readFileSync(payerPath, "utf8")));
  return {
    apiKey: readFileSync(keyPath, "utf8").trim(),
    payer: base58(payer.subarray(32)),
    privateKey: base58(payer),
  };
}

/// The arguments of the Kora relay in `repo`, which listens on `port`.
export const koraArguments = (repo, port) => [
  "--config",
  join(repo, "devnet/kora.toml"),
  "rpc",
  "start",
  "--port",
  String(port),
  "--signers-config",
  join(repo, "devnet/kora-signers.toml"),
];

/// The arguments of the intents service, which listens on `listen` and sends through the Kora relay
/// at `kora`. The service states the organizations' profiles from `devnet/organization-profiles.json`,
/// because devnet's organizations host no profile of their own.
export const serviceArguments = (listen, kora) => [
  "--cluster",
  "devnet",
  "--listen",
  listen,
  "--kora",
  kora,
  "--relay-fee",
  STACK.relayFee,
  "--relay-mint",
  STACK.relayMint,
  "--organization-profiles",
  "devnet/organization-profiles.json",
];

/// The fee payer that the Kora relay at `kora` answers with for `apiKey`, or `undefined` when it
/// does not answer.
export async function koraFeePayer(kora, apiKey) {
  try {
    const response = await fetch(kora, {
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

/// The HTTP status that `url` answers with, or `null` when nothing answers.
export async function httpStatus(url) {
  try {
    return (await fetch(url, { signal: AbortSignal.timeout(2000) })).status;
  } catch {
    return null;
  }
}

/// Whether `ready` holds before `timeoutMs` passes. It asks again after `intervalMs`, treats a
/// failed question as no, and stops early when `giveUp` says so.
export async function pollUntil(ready, { timeoutMs, intervalMs, giveUp = () => false }) {
  for (const started = Date.now(); Date.now() - started < timeoutMs; await sleep(intervalMs)) {
    try {
      if (await ready()) return true;
    } catch {
      // The process is not ready to answer yet.
    }

    if (giveUp()) return false;
  }

  return false;
}
