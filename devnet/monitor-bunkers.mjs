import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone devnet checks share the RPC resolver.
import { CLUSTERS, redactor, resolveRpc } from "../scripts/rpc.mjs";
import { BUNKER_PROGRAM } from "./bunker-accounts.mjs";
import { checkCanary, readCanary, SIGNATURE } from "./bunker-canary.mjs";
import { bunkerEvents } from "./bunker-flow-events.mjs";

const FINALIZED = "finalized";
const PAGE = 100;
const MAX_PAGES = 10;
const MAX_LAG_SECONDS = 120;
const MAX_RPC_ATTEMPTS = 3;

async function postRpc(url, method, params) {
  for (let attempt = 1; attempt <= MAX_RPC_ATTEMPTS; attempt++) {
    const response = await fetch(url, {
      method: "POST",
      redirect: "error",
      signal: AbortSignal.timeout(15_000),
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    });

    if (response.status !== 429 || attempt === MAX_RPC_ATTEMPTS) return response;

    const retryAfter = response.headers.get("retry-after");
    const seconds = retryAfter !== null && /^[0-9]+$/.test(retryAfter) ? Number(retryAfter) : 10;
    if (seconds > 20) return response;

    await response.body?.cancel();
    await sleep(Math.max(seconds, 1) * 1000);
  }

  throw new Error(`${method} exhausted retries`);
}

function connection(url) {
  return async (method, params = []) => {
    const response = await postRpc(url, method, params);

    if (!response.ok) throw new Error(`${method} HTTP ${response.status}`);

    const answer = await response.json();
    if (answer.id !== 1 || answer.error || !("result" in answer)) {
      throw new Error(`${method} failed`);
    }

    return answer.result;
  };
}

async function checkCluster(rpc) {
  if ((await rpc("getGenesisHash")) !== CLUSTERS.devnet.genesis) throw new Error("Expected devnet");

  const slot = await rpc("getSlot", [{ commitment: FINALIZED }]);
  const blockTime = await rpc("getBlockTime", [slot]);
  if (
    !Number.isSafeInteger(blockTime) ||
    Math.abs(Date.now() / 1000 - blockTime) > MAX_LAG_SECONDS
  ) {
    throw new Error("Finalized devnet head is stale");
  }
}

async function signaturesSince(rpc, after) {
  const signatures = [];
  let before;
  for (let page = 0; page < MAX_PAGES; page++) {
    const entries = await rpc("getSignaturesForAddress", [
      BUNKER_PROGRAM,
      {
        commitment: FINALIZED,
        limit: PAGE,
        before,
      },
    ]);

    if (!Array.isArray(entries) || entries.some(({ signature }) => !SIGNATURE.test(signature))) {
      throw new Error("Invalid finalized signature page");
    }

    const index = entries.findIndex(({ signature }) => signature === after);
    if (index >= 0) return [...signatures, ...entries.slice(0, index)];
    if (entries.length < PAGE) break;

    signatures.push(...entries);
    before = entries.at(-1).signature;
  }

  throw new Error("Finalized history did not reach the checkpoint");
}

async function eventsFor(rpc, signature) {
  const transaction = await rpc("getTransaction", [
    signature,
    {
      commitment: FINALIZED,
      maxSupportedTransactionVersion: 1,
      encoding: "jsonParsed",
    },
  ]);

  return bunkerEvents(transaction, signature);
}

function report(event) {
  process.stdout.write(`${JSON.stringify(event)}\n`);
}

async function monitor(rpc, after) {
  const entries = await signaturesSince(rpc, after);
  for (const { signature } of entries.toReversed()) {
    for (const event of await eventsFor(rpc, signature)) report(event);
  }

  report({
    kind: "bunker-checkpoint",
    signature: entries[0]?.signature ?? after,
    scanned: entries.length,
  });
}

const { values } = parseArgs({
  options: {
    after: { type: "string" },
    canary: { type: "string" },
    service: { type: "string", default: "https://bunker.chewing.glass/api" },
    doppler: { type: "boolean" },
  },
});

if (!SIGNATURE.test(values.after ?? "") || !values.canary) {
  throw new Error("Use --after <finalized Bunker signature> --canary <fixture.json>");
}

const service = new URL(values.service);
if (service.protocol !== "https:" || service.username || service.password)
  throw new Error("Expected an HTTPS service");

const canary = readCanary(JSON.parse(readFileSync(values.canary, "utf8")));
const url = await resolveRpc("devnet");
const rpc = connection(url);

try {
  await checkCluster(rpc);

  const results = await Promise.allSettled([
    monitor(rpc, values.after),
    eventsFor(rpc, canary.signature)
      .then((events) => checkCanary(service, canary, events))
      .then(report),
  ]);

  for (const result of results) {
    if (result.status === "fulfilled") continue;

    console.error(redactor(url)(String(result.reason)));
    process.exitCode = 1;
  }
} catch (error) {
  console.error(redactor(url)(String(error)));
  process.exitCode = 1;
}
