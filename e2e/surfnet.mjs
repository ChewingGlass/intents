// What the e2e scripts and the playground setup share: the surfnet's RPC, calls to the service and
// the local wallet, keypair files, the CLI, and the mainnet addresses that the flows use.

import { execFile, execFileSync, spawnSync } from "node:child_process";
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { derive } from "../packages/owner-keys/src/derive.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { DEFAULT_DERIVATION_PATH } from "../packages/owner-keys/src/path.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { mlDsa44PublicKey, mlDsa44Sign } from "../packages/owner-keys/src/signers/ml-dsa-44.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { BIP39_TEST_MNEMONIC } from "../packages/owner-keys/src/test-mnemonic.ts";
import { PROFILING, currentFlow, markCheck, timed, timedSync } from "./profile.mjs";

const CLI = new URL("../target/debug/sdp-intents", import.meta.url).pathname;
const ROOT = new URL("..", import.meta.url).pathname;
const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

export const TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
export const SYSTEM = "11111111111111111111111111111111";
export const USDC = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
export const USDT = "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB";
export const JUPITER_USDT_VAULT = "F7tLdeF2YZZex9MR8HgGggyFiz7UU2UgUube2tmfwNPE";
export const JUPITER_SHARES = "Cmn4v2wipYV41dkakDvCgFJpxhtaaKt11NyWV8pjSE8A";
export const KAMINO_USDC_VAULT = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
export const KAMINO_USDC_SHARES = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";
export const REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
/// The registry address of the organization `chewing.glass`.
export const ORGANIZATION = "6sXmTFU4gHqWSxUT7LAwdU7RmHkDJVq6rnG6LbdRHXo7";
/// The receiving wallet of the stand-in provider, which `testProvider.vault.requestDeposit` pins.
export const PROVIDER_WALLET = "ProviderWa11et11111111111111111111111111111";

export const OWNER_ED25519 = 0;
export const OWNER_ML_DSA_44 = 1;

const fromBase64Url = (text) => new Uint8Array(Buffer.from(text, "base64url"));

export function base58(bytes) {
  let value = 0n;
  for (const byte of bytes) value = value * 256n + BigInt(byte);

  let text = "";
  for (; value > 0n; value /= 58n) text = ALPHABET[Number(value % 58n)] + text;

  const zeros = bytes.findIndex((byte) => byte !== 0);
  return "1".repeat(zeros === -1 ? bytes.length : zeros) + text;
}

export function fromBase58(text) {
  let value = 0n;
  for (const character of text) value = value * 58n + BigInt(ALPHABET.indexOf(character));

  const bytes = [];
  for (; value > 0n; value /= 256n) bytes.unshift(Number(value % 256n));

  const zeros = text.length - text.replace(/^1+/, "").length;
  return Buffer.from([...new Array(zeros).fill(0), ...bytes]);
}

/// Places an active address lookup table at `address` that holds `addresses`. Its header is the
/// tag of a table, a deactivation slot of `u64::MAX`, and zeros to 56 bytes.
export async function setLookupTable(rpc, address, addresses) {
  const header = Buffer.concat([Buffer.from([1, 0, 0, 0]), Buffer.alloc(8, 0xff), Buffer.alloc(44)]);
  const data = Buffer.concat([header, ...addresses.map(fromBase58)]);
  const owner = "AddressLookupTab1e1111111111111111111111111";

  await rpc("surfnet_setAccount", [address, { lamports: 100_000_000, owner, data: data.toString("hex") }]);
}

/// A JSON-RPC client of `url`, which throws on an error answer.
export function rpcClient(url) {
  return (method, params) =>
    timed(`rpc ${method}`, async () => {
      const response = await fetch(url, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
      });
      const { result, error } = await response.json();

      if (error) throw new Error(`${method}: ${JSON.stringify(error)}`);

      return result;
    });
}

/// A JSON call to the service or the local wallet at `base`: a GET without `body`, else a POST. It
/// throws on an error answer.
export function call(base, path, body) {
  return timed(callKind(base, path), () => callUntimed(base, path, body));
}

/// The profile's name for a call: the route without its path parameters.
function callKind(base, path) {
  const route = path.split("/").slice(0, 3).join("/");

  return `http ${new URL(base).port} ${route}`;
}

async function callUntimed(base, path, body) {
  const init =
    body === undefined
      ? {}
      : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) };
  const answer = await (await fetch(`${base}${path}`, init)).json();

  if (answer.error) {
    const details = answer.error.details === undefined ? "" : `\n${JSON.stringify(answer.error.details)}`;
    throw new Error(`${path}: ${answer.error.message}${details}`);
  }

  return answer;
}

export function expect(condition, text) {
  if (!condition) throw new Error(`FAILED: ${text}`);

  const ms = markCheck(text);
  const flow = currentFlow() === undefined ? "" : `[${currentFlow()}] `;
  console.log(PROFILING ? `  ok: ${flow}${text} (${Math.round(ms)} ms)` : `  ok: ${flow}${text}`);
}

/// A fixed wait, which the profile counts apart from the polls.
export const pause = (ms) => timed("fixed sleep", () => sleep(ms));

/// The first value of `read` that `done` accepts, or `undefined` after `attempts` reads.
export function poll(read, done, { attempts, intervalMs }) {
  return timed("poll", async () => {
    for (let attempt = 1; ; attempt += 1) {
      const value = await read();

      if (done(value)) return value;

      if (attempt === attempts) return undefined;

      await sleep(intervalMs);
    }
  });
}

/// The base units of `mint` that `owner` holds, in all of its token accounts.
export async function tokenAmount(rpc, owner, mint) {
  const accounts = await rpc("getTokenAccountsByOwner", [owner, { mint }, { encoding: "jsonParsed" }]);

  return accounts.value.reduce((total, { account }) => total + BigInt(account.data.parsed.info.tokenAmount.amount), 0n);
}

/// The book of `owner` once it holds `count` entries, else as it is after 20 reads. The service's
/// cache can hold the book as missing for a moment after the intent that creates it lands.
export async function bookOf(service, owner, count) {
  const read = () => call(service, `/v1/labels/book/${owner}`);

  return (await poll(read, (book) => book.entries.length >= count, { attempts: 200, intervalMs: 50 })) ?? read();
}

/// The whole intents of a planned step, which a private intent's message renders from.
export function intentsOf(plan) {
  const intents = (plan.intents ?? []).map((planned) => planned.intent);

  return plan.flowIntent ? [...intents, plan.flowIntent] : intents;
}

/// The local wallet of the playground's stack, which holds the fee payers.
export const LOCAL_WALLET = "http://127.0.0.1:8794";
/// Kora pays and sends, and the vault pays the relay fee.
export const RELAY = { type: "relay", relay: "local-kora" };
const OPEN_TEXT = /^open bunker (\w+) with vault (\w+)\n\nNetwork: \w+$/;

/// Opens a new bunker of `owner` with a new create key, and answers the service's read of it once
/// its default vault's lookup exists. The local wallet at `wallet` pays the open with `feePayer`,
/// and the create key signs beside it. With `feePayer: null`, Kora pays: the create key signs the
/// open that the service built, and the service relays it.
export async function openBunker({ service, owner, feePayer, wallet = LOCAL_WALLET }) {
  const createKey = await textSigner();
  const payment = feePayer === null ? { execution: RELAY } : { payers: { fee: feePayer } };
  const request = { type: "bunker", createKey: createKey.address, owner: owner.address, ownerKind: owner.kind, ...payment };
  const asked = await call(service, "/v1/wallets", request);
  const [, bunker, vault] = OPEN_TEXT.exec(asked.openText ?? "") ?? [];
  if (bunker === undefined || asked.wallet.address !== vault) {
    throw new Error(`the service asked to sign ${JSON.stringify(asked.openText)} for the vault ${asked.wallet.address}`);
  }

  const signed = { ...request, signature: await owner.signText(asked.openText), signedForm: { kind: "text" } };
  const built = await call(service, "/v1/wallets", signed);
  const { messageBytes } = built.transaction;
  const createKeySignature = base58(await createKey.sign(Buffer.from(messageBytes, "base64")));
  if (feePayer === null) {
    await call(service, "/v1/wallets", { ...signed, messageBytes, createKeySignature });
  } else {
    // The create key co-signs, so the wallet signs only an open of the text that the owner signed.
    const bunkerText = { owner: owner.address, vault, signature: signed.signature };
    const presigned = [{ address: createKey.address, signature: createKeySignature }];
    await call(wallet, "/send", { message: messageBytes, presigned, bunkerText });
  }

  const opened = await poll(() => call(service, `/v1/bunkers/${bunker}`), (read) => read.walletRegistered, {
    attempts: 100,
    intervalMs: 100,
  });
  if (opened === undefined) throw new Error("The service does not read the open bunker.");

  return opened;
}

/// The bunker that the local wallet's treasury opens for `owner`.
export async function openBunkerWithLocalPayer(service, owner) {
  const { wallets } = await call(LOCAL_WALLET, "/wallets");
  const payer = wallets.find((entry) => entry.name === "treasury")?.address;
  if (payer === undefined) throw new Error("The playground wallet has no treasury key.");

  return openBunker({ service, owner, feePayer: payer });
}

/// A plan of `intents` that `vault` signs on `lane`. `feePayer` pays, or Kora with `feePayer: null`.
export function bunkerPlan(vault, intents, { feePayer = null, lane = 0 } = {}) {
  const payment = feePayer === null ? { execution: RELAY } : { payers: { fee: feePayer } };

  return { spec: "sdp-intents@2", kind: "plan", wallet: { address: vault, type: "bunker", lane }, ...payment,
    options: { validForSeconds: 300 }, intents };
}

/// The service plans `request`, and `signer` signs its one text.
export async function signBunkerText(service, request, signer) {
  const started = await call(service, "/v1/intents", request);
  const [step, other] = started.next.steps;
  if (other !== undefined) throw new Error("The plan has more than one text.");

  return { started, text: step.text, signature: await signer.signText(step.text) };
}

/// Lands a text that `signBunkerText` signed, and answers the signatures of its transactions. Kora
/// relays it, or the local wallet at `wallet` pays and sends it.
export async function landBunkerText(service, { started, signature }, wallet = LOCAL_WALLET) {
  let answer = await call(service, "/v1/intents/continue", { progress: started.progress, signatures: [signature] });
  for (let waits = 0; answer.next.kind === "wait" && waits < 60; waits += 1) {
    await pause(250);
    answer = await call(service, "/v1/intents/continue", { progress: answer.progress });
  }

  if (answer.next.kind === "done") return answer.transactions.map((transaction) => transaction.signature);

  const [built, other] = answer.next.steps;
  if (other !== undefined) throw new Error("The text needs more than one transaction.");

  return [(await call(wallet, "/send", { message: built.transaction.messageBytes, presigned: [] })).signature];
}

/// The test owner explicitly permits the definitions that the playground publishes.
export async function allowPlaygroundIntents({ service, bunker, owner, feePayer = null, wallet = LOCAL_WALLET }) {
  const entry = "org:chewing.glass";
  if (bunker.scope.mode === "open" || bunker.scope.entries.some((rule) => rule.name === entry)) return;

  const request = bunkerPlan(bunker.vault, [{
    interface: "bunker/scope.widen@^1",
    implementation: "bunker/bunker.scope.widen@^1",
    inputs: { vault: bunker.vault, add: [entry], mode: "scoped" },
  }], { feePayer });
  const signed = await signBunkerText(service, request, owner);
  await landBunkerText(service, signed, wallet);
}

/// The PKCS #8 header of an Ed25519 private key, which the 32-byte seed follows.
const ED25519_PKCS8_HEADER = Buffer.from("302e020100300506032b657004220420", "hex");

/// The Ed25519 key of `name`, the same on each run, for an owner that the playground's Kora
/// sponsors. Anyone can derive it, so it is for a local surfnet only.
export function namedTextSigner(name) {
  const seed = createHash("sha256").update(`sdp-intents e2e owner ${name}`).digest();

  return textSigner(Buffer.concat([ED25519_PKCS8_HEADER, seed]));
}

/// The signer of a keypair file in the Solana CLI's format, whose first 32 bytes are the seed. It is
/// for a local surfnet's wallets only.
export function keypairFileSigner(path) {
  const seed = Buffer.from(JSON.parse(readFileSync(path, "utf8")).slice(0, 32));

  return textSigner(Buffer.concat([ED25519_PKCS8_HEADER, seed]));
}

/// The ML-DSA-44 key of the BIP39 test mnemonic at the default path. It signs text, and its
/// `publicKey` is what `register_key` stores. Anyone can sign for it, so it is a test key.
export function mlDsa44Signer() {
  const seed = derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
  const key = mlDsa44PublicKey(seed);
  const signText = async (text) => base58(mlDsa44Sign(seed, [new TextEncoder().encode(text)]).signed[0].signature);

  return { address: base58(key.identity), kind: OWNER_ML_DSA_44, publicKey: key.publicKey, signText };
}

/// The owners that the playground's Kora sponsors one open and one key registration for.
export async function sponsoredOwners() {
  return { ed25519: await namedTextSigner("sponsored"), mlDsa44: mlDsa44Signer() };
}

/// A new Ed25519 key that stands in for a browser wallet, which signs bytes and text only.
export async function textSigner(pkcs8 = null) {
  const privateKey = pkcs8 === null
    ? (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])).privateKey
    : await crypto.subtle.importKey("pkcs8", pkcs8, { name: "Ed25519" }, true, ["sign"]);
  const sign = async (bytes) => new Uint8Array(await crypto.subtle.sign("Ed25519", privateKey, bytes));
  const publicKey = fromBase64Url((await crypto.subtle.exportKey("jwk", privateKey)).x);
  const address = base58(publicKey);

  return {
    address,
    kind: OWNER_ED25519,
    sign,
    /// The signature of the UTF-8 text, in base58.
    signText: async (text) => base58(await sign(new TextEncoder().encode(text))),
    /// The signature of the text in a Solana off-chain message, as a wallet signs for a Ledger: v0 in
    /// format 1 with a zero application domain, or v1. It returns the `signedForm` that a request
    /// carries beside the signature.
    signEnvelope: async (text, version) => {
      const content = new TextEncoder().encode(text);
      const header = version === 0 ? [0, ...new Uint8Array(32), 1, 1, ...publicKey] : [1, 1, ...publicKey];
      const length = version === 0 ? [content.length & 0xff, content.length >> 8] : [];
      const domain = [0xff, ...new TextEncoder().encode("solana offchain")];
      const signature = base58(await sign(Uint8Array.from([...domain, ...header, ...length, ...content])));
      const signedForm = version === 0
        ? { kind: "offchainV0", applicationDomain: base58(new Uint8Array(32)), format: 1, signers: [address] }
        : { kind: "offchainV1", signers: [address] };

      return { signature, signedForm };
    },
  };
}

/// How many buffer writes a publish sends at once, and how many steps go in one transaction, on a
/// local surfnet. `E2E_PARALLEL_WRITES=1` publishes as `apply` does by default: one transaction for
/// each write and each step.
const PARALLEL_WRITES = Number(process.env.E2E_PARALLEL_WRITES ?? 16);
const STEPS_PER_TRANSACTION = 8;

/// The `apply` flags of a fast publish.
export const publishFlags = () =>
  PARALLEL_WRITES > 1
    ? ["--parallel-writes", String(PARALLEL_WRITES), "--steps-per-transaction", String(STEPS_PER_TRANSACTION)]
    : [];

/// Publishes every definition to the registry with `authority`, the registry's upgrade authority and
/// admin. `init-registry` changes nothing when the config exists.
export async function publishDefinitions(rpc, url, authority) {
  const registry = ["--rpc", url, "--keypair", authority.path];
  await rpc("surfnet_setProgramAuthority", [REGISTRY, authority.address]);
  cli("init-registry", ...registry, "--admin", authority.address, "--pause-authority", authority.address);

  if (!cli("plan", ...registry).includes("holds every definition")) {
    cli("apply", ...registry, ...publishFlags());
  }

  console.log("the registry holds every definition");
}

/// With `E2E_STABLE_KEYS=1`, each key comes from a hash of its name, so a key has the same address
/// on each run. `run-all.sh` sets it, because it starts a new surfnet for each run. The datasource
/// proxy then reads the accounts of those addresses in batches at the start of a run. Anyone can
/// derive these keys, so they are for a local surfnet only.
const STABLE_KEYS = process.env.E2E_STABLE_KEYS === "1";

function newKeyPair(name) {
  if (!STABLE_KEYS) return generateKeyPairSync("ed25519");

  const seed = createHash("sha256").update(`sdp-intents e2e ${name}`).digest();
  const privateKey = createPrivateKey({ key: Buffer.concat([ED25519_PKCS8_HEADER, seed]), format: "der", type: "pkcs8" });

  return { privateKey, publicKey: createPublicKey(privateKey) };
}

/// A keypair file in the Solana CLI's format: the 32-byte secret, then the 32-byte public key. With
/// `keep`, an existing file stays, so its address does not change between runs.
export function keypair(folder, name, { keep = false } = {}) {
  const path = `${folder}${name}.json`;

  if (keep && existsSync(path)) {
    return { path, address: base58(JSON.parse(readFileSync(path, "utf8")).slice(32)) };
  }

  const { privateKey, publicKey } = newKeyPair(name);
  const secret = Buffer.from(privateKey.export({ format: "jwk" }).d, "base64url");
  const pub = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");
  writeFileSync(path, JSON.stringify([...secret, ...pub]));

  return { path, address: base58(pub) };
}

export function cli(...args) {
  return timedSync(`cli ${args[0]}`, () =>
    execFileSync(CLI, args, { cwd: ROOT, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }),
  );
}

/// The CLI's exit status and both outputs, without blocking the flows that run beside it.
export function cliOutcomeAsync(...args) {
  return timed(`cli ${args[0]}`, () =>
    new Promise((resolve) => {
      execFile(CLI, args, { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }, (error, stdout, stderr) =>
        resolve({ status: error ? (error.code ?? 1) : 0, stdout, stderr }),
      );
    }),
  );
}

/// The CLI's output, without blocking the flows that run beside it. It throws when the CLI fails,
/// with the CLI's error output in the message.
export async function cliAsync(...args) {
  const { status, stdout, stderr } = await cliOutcomeAsync(...args);

  if (stderr) process.stderr.write(stderr);
  if (status !== 0) throw new Error(`sdp-intents ${args.join(" ")} exited ${status}: ${stderr.trim()}`);

  return stdout;
}

/// The CLI's exit status and both outputs, for a command that is expected to fail.
export function cliOutcome(...args) {
  const run = spawnSync(CLI, args, { cwd: ROOT, encoding: "utf8" });

  return { status: run.status, stdout: run.stdout, stderr: run.stderr };
}
