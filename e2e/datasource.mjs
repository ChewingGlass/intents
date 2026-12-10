// A JSON-RPC proxy between a surfnet and its mainnet datasource. It records how long each upstream
// call takes, so that a profile shows the time that the surfnet spends cloning accounts.
//
//   node e2e/datasource.mjs <port> [log] [manifest]
//
// Start the surfnet with `--rpc-url http://127.0.0.1:<port>`. The proxy appends one JSON line per
// upstream call to `log`. The upstream comes from `resolveUpstream` in `scripts/rpc.mjs`, through
// the environment, because a URL with a key must not show in `ps`. The proxy redacts that URL and
// its key from each answer and each message.
//
// With a manifest, the proxy reads each account from mainnet once in a run, and answers each later
// read of it from that first read.
//
// Without `manifest`, the proxy only records. With it, `manifest` is a JSON file of what the surfnet
// read in the last run: the addresses, of accounts
// that mainnet holds and of accounts that it does not, and the token account queries with their
// answers. When the proxy starts, it reads the accounts again in a few batched calls, and the
// surfnet then clones each account at once. A query waits a moment for its new answer, and else
// takes the last run's answer. The manifest helps only when a run reads the same addresses again,
// so `run-all.sh` runs the scripts with stable keys.

import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { redactor, resolveUpstream } from "../scripts/rpc.mjs";

const PORT = Number(process.argv[2] ?? 8898);
const LOG = process.argv[3];
const MANIFEST = process.argv[4];

// The proxy prints only an error's message. A printed error object can hold the URL, such as the
// `input` of an invalid URL. The messages of `resolveUpstream` hold no URL.
const stop = (redact) => (error) => {
  console.error(`datasource proxy: ${redact(error.message)}`);
  process.exit(1);
};
const { url: UPSTREAM, source: UPSTREAM_SOURCE } = await resolveUpstream().catch(stop((text) => text));
const redact = redactor(UPSTREAM);
process.on("uncaughtException", stop(redact));

/// The read configuration of the surfnet's clones. The proxy answers only reads with this encoding.
const ENCODING = "base64+zstd";
const BATCH = 100;
const CONCURRENT_BATCHES = 4;

/// The addresses that one JSON-RPC call names.
function addressesOf(call) {
  if (call.method === "getMultipleAccounts") return call.params?.[0] ?? [];

  return typeof call.params?.[0] === "string" ? [call.params[0]] : [];
}

/// `JSON.parse` that keeps each integer past 2^53, such as a `rentEpoch` of `u64::MAX`, exact when
/// it is written again.
const parseExact = (text) =>
  JSON.parse(text, (_, value, context) =>
    typeof value === "number" && !Number.isSafeInteger(value) && /^\d+$/.test(context?.source ?? "") ? JSON.rawJSON(context.source) : value,
  );

/// The calls of a request body, which is one call or a batch of calls.
const callsOf = (body) => (Array.isArray(body) ? body : [body]);

async function forward(text) {
  for (let attempt = 0; ; attempt += 1) {
    const response = await fetch(UPSTREAM, { method: "POST", headers: { "content-type": "application/json" }, body: text });

    // The public RPC limits its rate. The surfnet fails a transaction whose account it cannot clone,
    // so a 429 waits and tries again. The surfnet waits about 30 seconds for an answer, so the
    // retries stop before that.
    if (response.status === 429 && attempt < 7) {
      await new Promise((resolve) => setTimeout(resolve, Math.min(250 * 2 ** attempt, 4000) * (0.5 + Math.random())));
      continue;
    }

    return { status: response.status, body: redact(await response.text()) };
  }
}

/// The answer of a call that did not reach the upstream. Its message can name the upstream's URL.
const failedAnswer = (error) => ({ status: 502, body: JSON.stringify({ error: redact(error.message) }) });

function record(entry) {
  if (LOG) appendFileSync(LOG, `${JSON.stringify({ at: Date.now(), ...entry })}\n`);
}

/// The calls other than account reads that the proxy also answers from its first read. Their key is
/// the method and the parameters.
const REPEATABLE = new Set(["getTokenAccountsByOwner"]);
const callKey = (call) => JSON.stringify([call.method, call.params]);

const manifest = (() => {
  const saved = MANIFEST && existsSync(MANIFEST) ? JSON.parse(readFileSync(MANIFEST, "utf8")) : {};

  return { accounts: saved.accounts ?? [], calls: saved.calls ?? [] };
})();

/// Each account that the proxy read in this run, by address, with the context of its read.
const prefetched = new Map();
/// Each repeatable call of this run by its key: its pending read of mainnet, the answer that the
/// last run saved, and the latest answer.
const answered = new Map();

async function prefetchBatch(addresses) {
  const started = performance.now();
  const config = { encoding: ENCODING, commitment: "confirmed" };
  const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getMultipleAccounts", params: [addresses, config] });
  const answer = await forward(body);
  const { result } = parseExact(answer.body);
  record({ ms: Math.round(performance.now() - started), status: answer.status, bytes: answer.body.length, methods: ["prefetch"], addresses: addresses.length });

  if (!result) return;

  addresses.forEach((address, at) => prefetched.set(address, { context: result.context, value: result.value[at] }));
}

async function prefetchCall(call) {
  const started = performance.now();
  const answer = await forward(JSON.stringify({ jsonrpc: "2.0", id: 1, ...call }));
  record({ ms: Math.round(performance.now() - started), status: answer.status, bytes: answer.body.length, methods: [`prefetch ${call.method}`], addresses: 0 });

  return answer.status === 200 ? parseExact(answer.body).result : undefined;
}

/// Runs `tasks`, `CONCURRENT_BATCHES` at a time, and ignores a failed one: the surfnet then asks
/// mainnet itself.
async function inGroups(tasks) {
  for (let at = 0; at < tasks.length; at += CONCURRENT_BATCHES) {
    await Promise.all(tasks.slice(at, at + CONCURRENT_BATCHES).map((task) => task().catch(() => undefined)));
  }
}

/// The account reads go first. A read of an account waits only for them, and a repeatable call
/// waits only for its own answer.
const accountsRead = (() => {
  const addresses = manifest.accounts;
  const batches = Array.from({ length: Math.ceil(addresses.length / BATCH) }, (_, at) => addresses.slice(at * BATCH, (at + 1) * BATCH));

  return inGroups(batches.map((batch) => () => prefetchBatch(batch)));
})();

for (const call of manifest.calls.filter((call) => REPEATABLE.has(call.method))) {
  const entry = { stored: call.result, latest: call.result };
  entry.live = accountsRead.then(() => prefetchCall({ method: call.method, params: call.params })).catch(() => undefined);
  entry.live.then((result) => {
    if (result !== undefined) entry.latest = result;
  });
  answered.set(callKey(call), entry);
}

/// How long a repeatable call waits for its read of mainnet before it takes the last run's answer.
const LIVE_WAIT_MS = 1500;

/// Whether `call` reads accounts in the encoding of the prefetch, so its answer can come from it.
function readsInPrefetchEncoding(call) {
  const config = call.params?.[1] ?? {};

  return ["getAccountInfo", "getMultipleAccounts"].includes(call.method) && config.encoding === ENCODING && !config.dataSlice;
}

/// Reads from mainnet the accounts of `addresses` that the proxy has not read in this run, in one
/// call, and keeps them. A fork sees each account as it was at its first read, so the proxy answers
/// each later read of it, such as a read of an account that mainnet does not hold, from that read.
async function readMissing(addresses, config) {
  const missing = [...new Set(addresses.filter((address) => !prefetched.has(address)))];

  if (missing.length === 0) return undefined;

  const started = performance.now();
  const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getMultipleAccounts", params: [missing, config] });
  const answer = await forward(body).catch(failedAnswer);
  record({ ms: Math.round(performance.now() - started), status: answer.status, bytes: answer.body.length, methods: ["getMultipleAccounts"], addresses: missing.length, keys: missing });

  const { result } = answer.status === 200 ? parseExact(answer.body) : {};
  if (!result?.value) return answer;

  missing.forEach((address, at) => prefetched.set(address, { context: result.context, value: result.value[at] }));

  return undefined;
}

/// The answer to `call` from the accounts and calls that the proxy read, or the failed upstream
/// answer. `undefined` means that the call goes to mainnet as it is.
async function fromPrefetch(call) {
  const wrap = (result) => ({ status: 200, body: JSON.stringify({ jsonrpc: "2.0", id: call.id, result }) });

  if (REPEATABLE.has(call.method)) {
    const entry = answered.get(callKey(call));
    const waited = new Promise((resolve) => setTimeout(resolve, LIVE_WAIT_MS));
    const result = entry === undefined ? undefined : ((await Promise.race([entry.live, waited])) ?? entry.stored);

    return result === undefined ? undefined : wrap(result);
  }

  if (!readsInPrefetchEncoding(call)) return undefined;

  const addresses = addressesOf(call);
  const failed = await readMissing(addresses, call.params?.[1]);

  if (failed) return failed;

  const entries = addresses.map((address) => prefetched.get(address));
  const value = call.method === "getAccountInfo" ? entries[0].value : entries.map((entry) => entry.value);

  return wrap({ context: entries[0].context, value });
}

/// The addresses and repeatable calls of this run, which the next run reads first. The file is
/// written a moment after a change, because the namespace that runs the proxy can end at any time.
const requested = { accounts: new Set(), calls: new Map() };
let saving;

function remember(call) {
  const before = requested.accounts.size + requested.calls.size;

  if (REPEATABLE.has(call.method)) requested.calls.set(callKey(call), call);
  else addressesOf(call).forEach((address) => requested.accounts.add(address));

  if (requested.accounts.size + requested.calls.size > before) save();
}

/// Keeps the answer of a repeatable call that went to mainnet, for the next run.
function rememberAnswer(call, body) {
  const result = parseExact(body).result;
  if (result === undefined) return;

  const entry = answered.get(callKey(call)) ?? { live: Promise.resolve(result) };
  answered.set(callKey(call), { ...entry, latest: result });
  save();
}

function save() {
  if (!MANIFEST || saving) return;

  saving = setTimeout(() => {
    saving = undefined;
    const calls = [...requested.calls.values()].map(({ method, params }) => ({
      method,
      params,
      result: answered.get(callKey({ method, params }))?.latest,
    }));
    writeFileSync(MANIFEST, JSON.stringify({ accounts: [...requested.accounts], calls }, null, 1));
  }, 500);
}

createServer(async (request, response) => {
  if (request.method === "GET") return response.end("ok");

  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const text = Buffer.concat(chunks).toString("utf8");
  const calls = callsOf(JSON.parse(text || "{}"));

  const [call] = calls;
  const prefetchable = MANIFEST !== undefined && calls.length === 1 && (REPEATABLE.has(call.method) || ["getAccountInfo", "getMultipleAccounts"].includes(call.method));
  if (prefetchable) await accountsRead;

  const cached = prefetchable ? await fromPrefetch(call) : undefined;
  if (prefetchable) remember(call);

  if (cached) {
    response.writeHead(cached.status, { "content-type": "application/json" });
    return response.end(cached.body);
  }

  const started = performance.now();
  const answer = await forward(text).catch(failedAnswer);
  record({
    ms: Math.round(performance.now() - started),
    status: answer.status,
    bytes: answer.body.length,
    methods: calls.map((call) => call.method),
    addresses: calls.reduce((total, call) => total + addressesOf(call).length, 0),
    keys: calls.flatMap(addressesOf),
  });

  if (calls.length === 1 && REPEATABLE.has(call.method) && answer.status === 200) rememberAnswer(call, answer.body);

  response.writeHead(answer.status, { "content-type": "application/json" });
  response.end(answer.body);
}).listen(PORT, "127.0.0.1", () => console.error(`datasource proxy on http://127.0.0.1:${PORT} over ${UPSTREAM_SOURCE}`));
