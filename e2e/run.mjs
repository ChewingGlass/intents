// Runs the whole flow against a local surfnet that forks mainnet: publish the definitions to the
// registry, then plan, verify, sign, and send intents with every onchain check on. The service plans
// each intent from the registry, and the CLI plans it again from the definitions tree. Run it with
// `e2e/run-all.sh`, or on a running surfnet with the programs placed:
//
//   node e2e/run.mjs [rpc] [--only=<flow>,...] [--skip=<flow>,...] [--profile]
//
// After the publish, the flows run at the same time. Each flow has its own keys, so no flow reads a
// balance that another flow changes. The checks inside a flow keep their order. `--only` and
// `--skip` select flows by name, such as `ondo` or `ringSol`.
//
// The keys are new on each run, or the same on each run with `E2E_STABLE_KEYS=1`. They live in
// `target/e2e/wallets`, or under `E2E_OUT`. The cheatcodes fund them, so nothing here touches a real
// key or a real cluster.

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";

import { Verifier, VerifyError } from "../packages/sdp-intents-verifier/src/index.ts";

import { currentFlow, flagList, inFlow, positional, timed } from "./profile.mjs";

import {
  JUPITER_SHARES,
  JUPITER_USDT_VAULT,
  KAMINO_USDC_SHARES,
  KAMINO_USDC_VAULT,
  ORGANIZATION,
  PROVIDER_WALLET,
  REGISTRY,
  SYSTEM,
  TOKEN_PROGRAM,
  USDC,
  USDT,
  base58,
  bookOf,
  call,
  fromBase58,
  cli,
  cliAsync,
  cliOutcomeAsync,
  expect,
  intentsOf,
  keypair as keypairIn,
  publishFlags,
  pause,
  poll,
  rpcClient,
  setLookupTable,
  tokenAmount,
} from "./surfnet.mjs";

const RPC = positional()[0] ?? "http://127.0.0.1:8899";
const SERVICE_BINARY = new URL("../target/debug/sdp-intents-service", import.meta.url).pathname;
const ADAPTER = new URL("../adapters/jupiter.mjs", import.meta.url).pathname;
const PROVIDER_BINARY = new URL("../target/debug/sdp-intents-test-provider", import.meta.url).pathname;
const RING_SERVICES = new URL("../programs/tools/zolana-services.mjs", import.meta.url).pathname;
const RING_INDEXER = "http://127.0.0.1:8784";
const NOPAL = "GArhnnDj3GYhmQeApKVXaRv4TQFwhPcs3SNF6FXsTeXq";
const USDY = "A1KLoBrKBde8Ty9qtNQUtq3C2ortoC3u7twggz7sEto6";
const PRIME = "3b8X44fLF9ooXaUm3hhSgjpmVs6rZZ3pPoGnGahc3Uu7";
const WYLDS = "8fr7WGTVFszfyNWRMXj6fRjZZAnDwmXwEpCrtzmUkdih";
const SERVICE_LISTEN = "127.0.0.1:8788";
const SERVICE = `http://${SERVICE_LISTEN}`;
const LOCAL_WALLET_BINARY = new URL("../target/debug/sdp-intents-local-wallet", import.meta.url).pathname;
const WALLET_LISTEN = "127.0.0.1:8795";
const WALLET = `http://${WALLET_LISTEN}`;
const OUT = process.env.E2E_OUT ? `${process.env.E2E_OUT}/` : new URL("../target/e2e/", import.meta.url).pathname;
const WALLETS = `${OUT}wallets/`;
const RECEIVERS = `${OUT}receivers/`;

// The service and the CLI reach the test provider and the Jupiter adapter only at these origins.
process.env.SDP_INTENTS_PROVIDER_ORIGINS = "http://127.0.0.1:8791,http://127.0.0.1:8792";

const rpc = rpcClient(RPC);
const verifier = await Verifier.load(
  readFileSync(new URL("../packages/sdp-intents-verifier/wasm/verifier.wasm", import.meta.url)),
);
const keypair = (name) => keypairIn(WALLETS, name);

const service = (path, body) => call(SERVICE, path, body);

/// The playground's wallet, which holds the keys in `WALLETS`.
async function wallet(path, body) {
  const answer = await call(WALLET, path, body);
  if (LANDING_ROUTES.has(path)) await settle();

  return answer;
}

/// The service serves an account that no subscription covers for this long after it reads it. A
/// step that lands waits that long before the next plan reads what it changed.
const SERVICE_MAX_AGE_MS = 400;
const settle = () => pause(SERVICE_MAX_AGE_MS + 50);

/// The wallet's routes that land a transaction before they answer.
const LANDING_ROUTES = new Set(["/send", "/development/send-unverified", "/ring/asset", "/ring/shield"]);

/// The version of `chewing.glass/<name>` that the definitions tree holds, which apply publishes.
const treeVersion = (kind, name) =>
  JSON.parse(readFileSync(new URL(`../definitions/chewing.glass/${kind}/${name.replaceAll(".", "/")}.json`, import.meta.url), "utf8"))
    .version;

/// The processes that the script started, which stop when it exits.
const children = [];
process.on("exit", () => children.forEach((child) => child.kill()));

/// Starts `command` and waits until `url` answers. The service answers once its warm-up reads the
/// registry, which takes longer as the definitions grow.
function start(command, args, url) {
  return timed("start a service", async () => {
    const child = spawn(command, args, { stdio: ["ignore", "ignore", "inherit"] });
    children.push(child);
    const answers = () => fetch(url).then((response) => response.status < 500, () => false);

    if ((await poll(answers, (up) => up, { attempts: 600, intervalMs: 100 })) !== undefined) return child;

    throw new Error(`${command} did not start`);
  });
}

/// The service holds no key and calls no wallet: the caller's wallet builds each shielded spend. It
/// runs a prover for a wallet that asks the service to prove.
const startService = () =>
  start(
    SERVICE_BINARY,
    [
      "--rpc", RPC, "--listen", SERVICE_LISTEN, "--allow-tamper", "--prover", "http://127.0.0.1:3001", "--endpoints", "local",
      "--max-age-ms", String(SERVICE_MAX_AGE_MS),
    ],
    `${SERVICE}/health`,
  );

/// The wallet holds the keys in `WALLETS`, so it starts after they exist. It registers them in
/// Privacy Rings, so it starts after the ring's services.
const startWallet = () =>
  start(
    LOCAL_WALLET_BINARY,
    [
      "--rpc", RPC, "--listen", WALLET_LISTEN, "--wallets", WALLETS,
      "--ring-indexer", RING_INDEXER, "--service", SERVICE, "--allow-unverified-signers",
    ],
    `${WALLET}/health`,
  );

/// Zolana's Photon indexer and prover, which a shielded spend reads.
async function startRing() {
  const ring = await start(process.execPath, [RING_SERVICES, RPC], "http://127.0.0.1:3001");
  await start("true", [], RING_INDEXER);

  return ring;
}

/// The wallet builds `spend`, the `spend` of a `build`, and proves it in the wallet or on the service.
const build = (spend, prover = "wallet") => wallet("/shielded/build", { spend, prover });

/// Runs the loop of `DESIGN.md`, 4.1 from the first answer until done: signs each step with the
/// service's wallets, and waits out each `wait`. Returns the last answer and what each turn asked.
async function runFlow(first, resumed) {
  let answer = resumed ?? first;
  const kinds = resumed === undefined ? [] : [`build ${first.next.step}`];

  for (let turn = 0; turn < WAIT_TURNS && answer.next.kind !== "done"; turn += 1) {
    if (answer.next.kind === "sign") {
      kinds.push(`sign ${answer.next.steps.map((step) => step.name).join(" ")}`);
      answer = await signAndContinue(answer);
    } else if (answer.next.kind === "build") {
      kinds.push(`build ${answer.next.step}`);
      const built = await build(answer.next.spend);
      answer = await service("/v1/intents/continue", { progress: answer.progress, built });
    } else {
      answer = await waitAndContinue(answer);
    }
  }

  return { answer, kinds };
}

/// Sends each step of a `sign` with the service's wallets, then continues with the signatures.
async function signAndContinue(answer) {
  const signatures = [];

  for (const step of answer.next.steps) {
    const sent = await wallet("/send", { message: step.transaction.messageBytes, intents: intentsOf(step) });
    signatures.push(sent.signature);
  }

  return service("/v1/intents/continue", { progress: answer.progress, signatures });
}

/// Waits a moment, then asks the service again. A caller that waits for an outcome asks up to
/// `WAIT_TURNS` times.
async function waitAndContinue(answer) {
  await pause(WAIT_MS);

  return service("/v1/intents/continue", { progress: answer.progress });
}

const WAIT_MS = 100;
const WAIT_TURNS = 200;

const HASTRA_MINT_PROGRAM = "9WUyNREiPDMgwMh5Gt81Fd3JpiCKxpjZ5Dpq9Bo1RhMV";

/// Hastra's administrator settles the owner's request with `complete_redeem`. On the fork, `admin`
/// becomes a rewards administrator and the redeem vault holds the USDC.
async function completeRedeem(waiting, admin, amount) {
  const outputs = Buffer.from(waiting.progress.steps.request.attempt.value.step.intents[0].outputs, "base64");
  const [, redeemVaultAuthority, request] = [0, 32, 64].map((at) => base58(outputs.subarray(at, at + 32)));
  const [config] = await rpc("getProgramAccounts", [HASTRA_MINT_PROGRAM, { encoding: "base64", filters: [{ dataSize: 498 }] }]);
  const data = Buffer.from(config.account.data[0], "base64");
  const freeze = 72 + 4 + 32 * data.readUInt32LE(72);
  const rewards = data.readUInt32LE(freeze);
  const at = freeze + 4 + 32 * rewards;
  const patched = Buffer.concat([data.subarray(0, at), Buffer.from(fromBase58(admin.address)), data.subarray(at)]).subarray(0, data.length);
  patched.writeUInt32LE(rewards + 1, freeze);
  await rpc("surfnet_setAccount", [config.pubkey, { lamports: config.account.lamports, owner: HASTRA_MINT_PROGRAM, data: patched.toString("hex") }]);

  const redeemVault = base58(patched.subarray(at + 32 + 32, at + 32 + 64));
  const vaultAccount = await rpc("getAccountInfo", [redeemVault, { encoding: "base64" }]);
  const vaultData = Buffer.from(vaultAccount.value.data[0], "base64");
  vaultData.writeBigUInt64LE(1_000_000_000_000n, 64);
  await rpc("surfnet_setAccount", [redeemVault, { lamports: vaultAccount.value.lamports, owner: TOKEN_PROGRAM, data: vaultData.toString("hex") }]);

  const user = waiting.progress.request.intents[0].inputs.owner;
  const tokenAccount = async (mint) => (await rpc("getTokenAccountsByOwner", [user, { mint }, { encoding: "base64" }])).value[0].pubkey;
  const writable = [user, request, await tokenAccount(WYLDS), await tokenAccount(USDC), redeemVault, WYLDS];
  const readonly = [redeemVaultAuthority, config.pubkey, TOKEN_PROGRAM, HASTRA_MINT_PROGRAM];
  const keys = [admin.address, ...writable, ...readonly];
  const accounts = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
  const discriminator = createHash("sha256").update("global:complete_redeem").digest().subarray(0, 8);
  const expected = Buffer.alloc(8);
  expected.writeBigUInt64LE(amount);
  const instructionData = Buffer.concat([discriminator, expected]);
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
  const message = Buffer.concat([
    Buffer.from([1, 0, readonly.length, keys.length]),
    ...keys.map((key) => Buffer.from(fromBase58(key))),
    Buffer.from(fromBase58(value.blockhash)),
    Buffer.from([1, keys.indexOf(HASTRA_MINT_PROGRAM), accounts.length, ...accounts, instructionData.length]),
    instructionData,
  ]);
  // The administrator's key signs an instruction that no intent proves, so the request states the
  // wallet's development override, and the answer names it.
  const sent = await wallet("/development/send-unverified", { message: message.toString("base64"), unverified: [0] });
  expect(sent.signature !== undefined && sent.override === "unverifiedSigners", "Hastra's administrator completes the request");
}

/// Whether the wallet refuses to send the first step of `answer`, with a message that holds `reason`.
async function sendRefusal(answer, reason) {
  const message = answer.next?.steps?.[0]?.transaction?.messageBytes;
  if (message === undefined) throw new Error(`no step to sign: ${JSON.stringify(answer).slice(0, 400)}`);

  const refused = await wallet("/send", { message, intents: intentsOf(answer.next.steps[0]) }).then(
    () => undefined,
    (error) => error.message,
  );

  return refused?.includes(reason) === true;
}

/// Whether the private balances of the local wallet `address` reach what `reached` accepts.
async function ringReaches(address, reached) {
  const ringWallet = async () => (await wallet("/ring")).wallets.find((entry) => entry.address === address);

  return (await poll(ringWallet, (entry) => entry !== undefined && reached(entry), { attempts: 300, intervalMs: 100 })) !== undefined;
}

/// Whether the private SOL of the local wallet `address` reaches `lamports`.
const ringBalanceReaches = (address, lamports) => ringReaches(address, (entry) => entry.lamports === lamports);

/// The Jupiter swap wrapper that the Ondo implementations name.
const startAdapter = () => start(process.execPath, [ADAPTER], "http://127.0.0.1:8791/mode");

/// The stand-in provider that the tier 3 implementation names.
const startProvider = () => start(PROVIDER_BINARY, [RPC], "http://127.0.0.1:8792/deposit");

/// Whether the private amount of `mint` that the local wallet `address` holds reaches `amount`.
const ringTokensReach = (address, mint, amount) => ringReaches(address, (entry) => entry.tokens?.[mint] === amount);

/// How many proofs the service's prover answered, from its metrics.
async function serviceProofs() {
  const metrics = await fetch(`${SERVICE}/metrics`).then((response) => response.text());
  const line = metrics.split("\n").find((text) => text.startsWith('sdp_intents_requests_total{route="prover",outcome="ok"}'));

  return Number(line?.split(" ").at(-1) ?? 0);
}

/// The documents of each kind that the definitions tree holds, for every organization.
function definitionCounts() {
  const root = new URL("../definitions/", import.meta.url).pathname;
  const organizations = readdirSync(root, { withFileTypes: true }).filter((entry) => entry.isDirectory());
  // A document is one `<name>.json`, or a folder of `<version>.json` files.
  const document = (file) => (/(^|\/)\d[^/]*\.json$/.test(file) ? file.replace(/\/[^/]*$/, "") : file);
  const count = (kind) =>
    new Set(
      organizations
        .map((organization) => `${root}${organization.name}/${kind}`)
        .filter((path) => existsSync(path))
        .flatMap((path) => readdirSync(path, { recursive: true }).map((file) => `${path}/${file}`))
        .filter((file) => file.endsWith(".json"))
        .map(document),
    ).size;

  return { interfaces: count("interfaces"), implementations: count("implementations"), circuits: count("circuits") };
}

/// Whether the TypeScript verifier, which reads only the RPC, proves the plan's message from the
/// base64 `message`.
async function typescriptProves(message, plan) {
  const bytes = Uint8Array.from(atob(message), (character) => character.charCodeAt(0));
  const intents = intentsOf(plan).map((intent) => Uint8Array.from(atob(intent), (character) => character.charCodeAt(0)));
  const book = plan.request?.labels ?? undefined;

  return verifier.verifyMessage(bytes, plan.message, RPC, intents, book).then(
    () => true,
    (error) => {
      if (error instanceof VerifyError) return false;
      throw error;
    },
  );
}

/// Prepares a plan request with the service and with the CLI, verifies it with each verifier, then
/// signs and sends it. The service signs with its wallets, and the CLI with `signers`. A plan that
/// uses labels names the `reviewer` whose own book the CLI's verifier reads. The CLI reviews a
/// provider's transaction against the request file, and signs it only in a local simulation.
async function run(name, request, signers, reviewer) {
  const requestPath = `${OUT}${name}.request.json`;
  const planPath = `${OUT}${name}.plan.json`;
  writeFileSync(requestPath, JSON.stringify(request, null, 2));

  const plan = await service("/v1/prepare", request);
  writeFileSync(planPath, JSON.stringify(plan, null, 2));
  log(`  the service's RPC calls: ${JSON.stringify(plan.rpcCalls)}`);

  const local = JSON.parse(await cliAsync("prepare", requestPath, "--rpc", RPC));
  expect(
    local.message === plan.message,
    `${name}: the CLI and the service plan the same message`
  );

  const fromProvider = plan.transaction.presigned.length > 0;
  const review = [
    ...(reviewer === undefined ? [] : ["--reviewer", reviewer]),
    ...(fromProvider ? ["--request", requestPath] : []),
  ];
  // A provider's transaction exits 1 even when its message matches, because nothing onchain checks it.
  const verified = await cliOutcomeAsync("verify", planPath, "--rpc", RPC, ...review);
  expect(
    verified.status === (fromProvider ? 1 : 0) && verified.stdout.includes("The message matches the plan."),
    `${name}: the client's verifier proves the message`,
  );

  const compiled = plan.transaction.messageBytes;
  // A provider's transaction is planned again from its request, with its signatures.
  const presigned = plan.transaction.presigned;
  const remote = await service(
    "/v1/verify",
    { message: compiled, expected: plan.message, presigned, request: plan.request },
  );
  expect(remote.matches && remote.unverified.length === 0, `${name}: the service's verifier proves it too`);

  // No `begin_intent` proves a provider's transaction. Only a new plan of its request checks it.
  if (presigned.length === 0) {
    expect(await typescriptProves(compiled, plan), `${name}: the TypeScript verifier proves it too`);
  }

  if (signers === undefined) {
    const sent = await wallet("/send", { message: compiled, presigned, labels: plan.request?.labels });
    expect(sent.signature !== undefined, `${name}: the service signed it, and it landed`);

    return { ...plan, signature: sent.signature };
  }

  const keypairs = signers.flatMap((signer) => ["--keypair", signer.path]);
  const simulated = fromProvider ? ["--request", requestPath, "--allow-simulation-only"] : [];
  const sent = await cliAsync("send", planPath, "--rpc", RPC, ...keypairs, ...simulated);
  await settle();
  expect(sent.includes("sent "), `${name}: the CLI signed it, and it landed`);

  return { ...plan, signature: /sent (\S+)/.exec(sent)?.[1] };
}

/// What the service reads from a landed plan: each intent's landed outputs, once the RPC holds the
/// transaction.
async function landedOf(plan) {
  const read = () => service("/v1/landed", { signature: plan.signature, plan });
  const landed = await poll(read, (answer) => answer.status === "landed", { attempts: 100, intervalMs: 50 });

  if (landed === undefined) throw new Error(`the RPC never held ${plan.signature}`);

  return landed;
}

/// Starts `request` right after a cancellation closed the owner's request account. The service's
/// account cache can hold the closed account for a moment, and its simulation then fails with
/// "already in use", so the start is tried again for a few seconds.
async function startAfterCancel(request) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await service("/v1/intents", request);
    } catch (error) {
      if (attempt === 100 || !error.message.includes("the simulation failed")) throw error;
      await pause(WAIT_MS);
    }
  }
}

/// Signs each step of a flow until the flow waits for an outcome, or is done.
async function runUntilOutcome(first) {
  let answer = first;

  for (let turn = 0; turn < WAIT_TURNS && answer.next.kind !== "done" && answer.next.until?.outcomes === undefined; turn += 1) {
    answer = answer.next.kind === "sign" ? await signAndContinue(answer) : await waitAndContinue(answer);
  }

  return answer;
}

const plan = (payer, intents) => ({ spec: "sdp-intents@2", kind: "plan", payers: { fee: payer.address }, intents });

/// Prepares a plan of instructions alone, then has the CLI compile it to each version, verify it,
/// and send it. The service's verifier reads the same bytes that the CLI compiled.
/// The roles of an account that signs, as `sdp_intents_spec::AccountRole` numbers them.
const SIGNER_ROLES = new Set([2, 3]);

async function runEachVersion(name, request, signers, lookupTable) {
  const planPath = `${OUT}${name}.plan.json`;
  const plan = await service("/v1/prepare", { ...request, options: { output: "instructions" } });
  writeFileSync(planPath, JSON.stringify(plan, null, 2));
  expect(plan.transaction === undefined && plan.instructions.length > 0, `${name}: the plan holds instructions alone`);
  expect(plan.rpcCalls.getLatestBlockhash === 0, `${name}: the service read no blockhash`);

  // The table loads every account of the plan that signs nothing and is no invoked program, so the
  // test does not depend on how many accounts an implementation names.
  const programs = new Set(plan.instructions.map((instruction) => instruction.programAddress));
  const loadable = plan.instructions
    .flatMap((instruction) => instruction.accounts)
    .filter((account) => !SIGNER_ROLES.has(account.role) && !programs.has(account.address))
    .map((account) => account.address);
  await setLookupTable(rpc, lookupTable, [...new Set(loadable)]);

  // A guarded SPL transfer fits a legacy message, which takes no lookup table.
  const versions = [["legacy"], ["0", "--lookup-table", lookupTable], ["1"]];

  for (const [version, ...tables] of versions) {
    const compile = ["--rpc", RPC, "--version", version, ...tables];
    const verified = await cliAsync("verify", planPath, ...compile);
    expect(verified.includes("The message matches the plan."), `${name} as ${version}: the client's verifier proves it`);

    const message = verified.match(/^messageBytes (\S+)$/m)[1];
    const remote = await service("/v1/verify", { message, expected: plan.message });
    expect(remote.matches && remote.unverified.length === 0, `${name} as ${version}: the service's verifier proves it too`);
    expect(await typescriptProves(message, plan), `${name} as ${version}: the TypeScript verifier proves it too`);

    const sent = await cliAsync("send", planPath, ...compile, ...signers.flatMap((signer) => ["--keypair", signer.path]));
    await settle();
    expect(sent.includes("sent "), `${name} as ${version}: the CLI compiled it, signed it, and it landed`);
  }
}


/// A line of the current flow's output, under the flow's name.
const log = (text) => console.log(currentFlow() ? `[${currentFlow()}] ${text}` : text);

/// The flows that run once the registry holds every definition. Each takes its own keys.
const FLOWS = {
  async registry({ sender, receiver, payer, authority }) {
    log("the service reads the registry");
    const listing = await service("/v1/registry");
    const defined = definitionCounts();
    expect(
      ["interfaces", "implementations", "circuits"].every((kind) => listing[kind].length === defined[kind]),
      `it lists ${defined.interfaces} interfaces, ${defined.implementations} implementations, and ${defined.circuits} circuit`,
    );

    const transfer = await service("/v1/interfaces/chewing.glass/token.transfer");
    const transferVersion = treeVersion("interfaces", "token.transfer");
    expect(transfer.head === transferVersion, `the interface's head is the tree's ${transferVersion}`);

    const published = await service(`/v1/interfaces/chewing.glass/token.transfer/versions/${transferVersion}`);
    expect(published.document.id === "chewing.glass/token.transfer", "the service decompiles the interface's document");

    const recipe = (await service(`/v1/implementations/chewing.glass/token2022.transfer/versions/${treeVersion("implementations", "token2022.transfer")}`)).document.recipe;
    expect(recipe.kind === "program" && recipe.data.some((segment) => segment.value === "{builder.bumps}"), "and an implementation's, with its builder call");

    const candidates = await service(
      `/v1/interfaces/chewing.glass/token.transfer/versions/${transferVersion}/matches`,
      {
        inputs: { from: sender.address, to: receiver.address, mint: USDC, amount: "1", memo: null },
        payers: { fee: payer.address },
      },
    );
    const fitting = candidates.implementations.filter((candidate) => candidate.status === "applies").map((candidate) => candidate.id);
    expect(
      fitting.sort().join() === "chewing.glass/privacyRings.token.transfer,chewing.glass/privacyRings.token.transfer.shieldFirst,chewing.glass/splToken.transfer",
      `implementationsFor lists the public and the private transfers of USDC, for the caller to pin one (${fitting.join()})`,
    );
  },
  async transfers({ sender, receiver, payer, authority }) {
    log("a USDC transfer and a SOL transfer in one transaction, with the USDC as a decimal");
    await run(
      "transfers",
      plan(payer, [
        {
          interface: "chewing.glass/token.transfer@^1",
          implementation: "chewing.glass/splToken.transfer@^1",
          inputs: { from: sender.address, to: receiver.address, mint: USDC, amount: { decimal: "100" }, memo: null },
        },
        {
          interface: "chewing.glass/token.transfer@^1",
          implementation: "chewing.glass/system.token.transfer@^1",
          inputs: { from: sender.address, to: receiver.address, mint: SYSTEM, amount: { decimal: "0.25" } },
        },
      ]),
    );
    expect((await tokenAmount(rpc, receiver.address, USDC)) === 100_000_000n, "the receiver holds 100 USDC");
    expect((await rpc("getBalance", [receiver.address])).value === 250_000_000, "the receiver holds 0.25 SOL");

    log("the signer's own labels: labels set by intent, then a transfer that prints them");
    const assets = await service("/v1/labels/chewing.glass/assets");
    const assetLabels = JSON.parse(readFileSync(new URL("../definitions/chewing.glass/labels/assets.json", import.meta.url), "utf8"))
      .labels.length;
    expect(
      assets.entries.length === assetLabels &&
        assets.entries.some((entry) => entry.label === "USDC" && entry.kind === "mint"),
      "the registry holds the list chewing.glass/assets, which suggests input values to UIs",
    );
    const labelsAdd = await run(
      "labels-add",
      plan(payer, [
        {
          interface: "chewing.glass/labels.add@^1",
          implementation: "chewing.glass/sdp.labels.add@^1",
          inputs: { owner: sender.address, addresses: [USDC, receiver.address], labels: ["USDC", "Receiver"], kinds: ["mint", "wallet"] },
        },
      ]),
    );
    const addsInFull = labelsAdd.message.includes(`label ${USDC}, ${receiver.address} as USDC, Receiver of kinds mint, wallet`);
    expect(addsInFull, `the message of labels.add shows each address in full${addsInFull ? "" : `:\n${labelsAdd.message}`}`);
    const book = await bookOf(SERVICE, sender.address, 2);
    expect(book.entries.length === 2, "the sender's book holds its 2 labels");
    const labeledTransfer = [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/splToken.transfer@^1",
        inputs: { from: sender.address, to: receiver.address, mint: USDC, amount: { decimal: "1" }, memo: null },
      },
    ];
    const labeled = await run(
      "labeled-transfer",
      { ...plan(payer, labeledTransfer), labels: book.address },
      undefined,
      sender.address,
    );
    const printsLabels = labeled.message.includes(`transfer 1 USDC from ${sender.address} to Receiver\n\n`);
    expect(
      printsLabels,
      `a request that names the sender's book prints its labels, and every verifier renders the same${printsLabels ? "" : `:\n${labeled.message}`}`,
    );
    const unlabeled = await service("/v1/prepare", plan(payer, labeledTransfer));
    expect(
      unlabeled.message.includes(`transfer 1 ${USDC} from ${sender.address} to ${receiver.address}\n\n`),
      "a request that names no book prints each address in full: a publisher's list never labels a message",
    );

    log("a USDC transfer as instructions alone, compiled to v0 with a lookup table and to v1");
    const senderUsdc = (await rpc("getTokenAccountsByOwner", [sender.address, { mint: USDC }, { encoding: "base64" }])).value[0].pubkey;
    const lookupTable = keypair("transfers-lookup-table").address;
    const receivedBefore = await tokenAmount(rpc, receiver.address, USDC);
    const transferRequest = plan(payer, [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/splToken.transfer@^1",
        inputs: { from: sender.address, to: receiver.address, mint: USDC, amount: "1000000", memo: null },
      },
    ]);
    await runEachVersion("transfer-instructions", transferRequest, [payer, sender], lookupTable);
    expect((await tokenAmount(rpc, receiver.address, USDC)) - receivedBefore === 3_000_000n, "the receiver holds 1 USDC more for each version");
  },
  async jupiter({ sender, receiver, payer, authority }) {
    log("a Jupiter Lend deposit");
    const jupiterDeposit = await run(
      "jupiter-deposit",
      plan(payer, [
        {
          interface: "chewing.glass/vault.deposit@^1",
          implementation: "chewing.glass/jupiter.lend.vault.deposit@^1",
          inputs: { owner: sender.address, vault: JUPITER_USDT_VAULT, asset: USDT, amount: "100000000", minShares: "90000000" },
        },
      ]),
      [payer, sender],
    );
    expect((await tokenAmount(rpc, sender.address, JUPITER_SHARES)) >= 90_000_000n, "the sender holds at least 90 jlUSDT");
    const jupiterLanded = await landedOf(jupiterDeposit);
    expect(
      jupiterLanded.intents[0].absent.sharesMinted === "unbound" && jupiterLanded.intents[0].outputs.sharesMinted === undefined,
      "an implementation that binds no landed output leaves it absent, not zero",
    );
  },
  async kamino({ sender, receiver, payer, authority }) {
    log("a Kamino vault deposit, and what it reports after it lands");
    const usdcBefore = await tokenAmount(rpc, sender.address, USDC);
    const sharesBefore = await tokenAmount(rpc, sender.address, KAMINO_USDC_SHARES);
    const kaminoDeposit = await run(
      "kamino.vault.deposit",
      plan(payer, [
        {
          interface: "chewing.glass/vault.deposit@^1",
          implementation: "chewing.glass/kamino.vault.deposit@^1",
          inputs: { owner: sender.address, vault: KAMINO_USDC_VAULT, asset: USDC, amount: "100000000", minShares: "1" },
        },
      ]),
      [payer, sender],
    );
    const usdcSpent = usdcBefore - (await tokenAmount(rpc, sender.address, USDC));
    const sharesGained = (await tokenAmount(rpc, sender.address, KAMINO_USDC_SHARES)) - sharesBefore;
    // The vault mints whole base units of shares and takes only their price, so it can leave the owner
    // less than the price of one base unit.
    const unspent = 100_000_000n - usdcSpent;
    const withinOneShare = usdcSpent <= 100_000_000n && sharesGained > 0n && unspent * sharesGained < usdcSpent;
    expect(withinOneShare, `the sender deposited 100 USDC, or less by under the price of one base unit of shares${withinOneShare ? "" : `: ${usdcSpent} for ${sharesGained} shares`}`);
    const kaminoLanded = await landedOf(kaminoDeposit);
    const reported = kaminoLanded.intents[0].outputs;
    expect(
      reported.sharesMinted?.amount === sharesGained.toString() && reported.sharesMinted.mint === KAMINO_USDC_SHARES,
      `DepositResultEvent reports the ${reported.sharesMinted?.uiAmountString} shares that the share account gained`,
    );
    expect(reported.assetsDeposited?.amount === usdcSpent.toString(), "and the USDC that left the owner");
    log(`    the landed read's RPC calls: ${JSON.stringify(kaminoLanded.rpcCalls)}`);
    const kaminoTransaction = await rpc("getTransaction", [
      kaminoDeposit.signature,
      { encoding: "base64", maxSupportedTransactionVersion: 1, commitment: "confirmed" },
    ]);
    const versionBytes = async (kind, name) =>
      (await service(`/v1/${kind}/chewing.glass/${name}/versions/${treeVersion(kind, name)}`)).bytes;
    const { intent, outputs, span } = kaminoDeposit.intents[0];
    const [typescriptLanded] = verifier.landed(kaminoTransaction, [
      {
        interface: await versionBytes("interfaces", "vault.deposit"),
        implementation: await versionBytes("implementations", "kamino.vault.deposit"),
        intent,
        outputs,
        span,
      },
    ]);
    expect(
      typescriptLanded.outputs.sharesMinted === reported.sharesMinted.amount &&
        typescriptLanded.outputs.assetsDeposited === reported.assetsDeposited.amount,
      "the TypeScript verifier reads the same landed outputs from the transaction",
    );

    log("a Kamino withdrawal of a decimal number of shares, in the share mint's decimals");
    const sharesBeforeWithdrawal = await tokenAmount(rpc, sender.address, KAMINO_USDC_SHARES);
    const kaminoWithdrawal = await run(
      "kamino.vault.withdraw",
      plan(payer, [
        {
          interface: "chewing.glass/vault.withdraw@^1",
          implementation: "chewing.glass/kamino.vault.withdraw@^1",
          inputs: {
            owner: sender.address,
            vault: KAMINO_USDC_VAULT,
            asset: USDC,
            shares: { decimal: "0.5" },
            minAmount: { decimal: "0.5" },
          },
        },
      ]),
      [payer, sender],
    );
    const sharesBurned = sharesBeforeWithdrawal - (await tokenAmount(rpc, sender.address, KAMINO_USDC_SHARES));
    expect(sharesBurned === 500_000n, `0.5 shares are 500000 base units of the share mint, and ${sharesBurned} burned`);
    const withdrawalLanded = (await landedOf(kaminoWithdrawal)).intents[0].outputs;
    expect(
      withdrawalLanded.sharesBurned?.uiAmountString === "0.5" && withdrawalLanded.sharesBurned.mint === KAMINO_USDC_SHARES,
      "WithdrawResultEvent reports the 0.5 shares burned",
    );
  },
  async ondo({ sender, receiver, payer, authority }) {
    log("an Ondo USDY deposit and withdrawal by a Jupiter route, from a remote recipe");
    const usdyBefore = await tokenAmount(rpc, sender.address, USDY);
    const deposit = await run(
      "ondo-deposit",
      plan(payer, [
        {
          interface: "chewing.glass/vault.deposit@^1",
          implementation: "chewing.glass/ondo.usdy.vault.deposit@^1",
          inputs: { owner: sender.address, vault: USDY, asset: USDC, amount: "100000000", minShares: "80000000" },
        },
      ]),
      [payer, sender],
    );
    expect(
      deposit.message.includes("Checked: guarantees, programs\nBuilder: http://127.0.0.1:8791/jupiter"),
      "the message names who built the instructions and what the chain checks",
    );
    const usdyGained = (await tokenAmount(rpc, sender.address, USDY)) - usdyBefore;
    expect(usdyGained >= 80_000_000n, `the sender holds ${usdyGained} more USDY, at least 80 USDY`);

    const usdcBefore2 = await tokenAmount(rpc, sender.address, USDC);
    await run(
      "ondo-withdraw",
      plan(payer, [
        {
          interface: "chewing.glass/vault.withdraw@^1",
          implementation: "chewing.glass/ondo.usdy.vault.withdraw@^1",
          inputs: { owner: sender.address, vault: USDY, asset: USDC, shares: "50000000", minAmount: "50000000" },
        },
      ]),
    );
    expect((await tokenAmount(rpc, sender.address, USDC)) - usdcBefore2 >= 50_000_000n, "the withdrawal paid at least 50 USDC");

    log("an endpoint that adds an approval to an attacker");
    await fetch("http://127.0.0.1:8791/mode", { method: "POST", body: JSON.stringify({ malicious: true }) });
    const refused = await service(
      "/v1/prepare",
      plan(payer, [
        {
          interface: "chewing.glass/vault.deposit@^1",
          implementation: "chewing.glass/ondo.usdy.vault.deposit@^1",
          inputs: { owner: sender.address, vault: USDY, asset: USDC, amount: "10000000", minShares: "8000000" },
        },
      ]),
    ).then(
      () => undefined,
      (error) => error.message,
    );
    await fetch("http://127.0.0.1:8791/mode", { method: "POST", body: JSON.stringify({ malicious: false }) });
    // The segment's `end_intent` fails in the planner's simulation, as it would onchain.
    const assertionFailed = refused?.includes("end_intent: a postcondition does not hold") === true;
    expect(assertionFailed || refused?.includes("breaks a guarantee") === true, "the service refuses it: the assertions fail");
  },
  async hastra({ sender, receiver, payer, authority }) {
    log("a Hastra PRIME deposit, then a par redemption request and its cancellation");
    const primeBefore = await tokenAmount(rpc, sender.address, PRIME);
    await run(
      "hastra-deposit",
      plan(payer, [
        {
          interface: "chewing.glass/vault.deposit@^1",
          implementation: "chewing.glass/hastra.prime.vault.deposit@^1",
          inputs: { owner: sender.address, vault: PRIME, asset: USDC, amount: "100000000", minShares: "80000000" },
        },
      ]),
      [payer, sender],
    );
    expect((await tokenAmount(rpc, sender.address, PRIME)) - primeBefore >= 80_000_000n, "the sender holds at least 80 more PRIME");

    // request_redeem makes the owner pay the request account's rent, so the owner is the rent payer.
    const asRentPayer = (request) => ({ ...request, payers: { fee: payer.address, rent: sender.address } });
    const requested = await run(
      "hastra-request",
      asRentPayer(
        plan(payer, [
          {
            interface: "chewing.glass/vault.withdraw@^1",
            implementation: "chewing.glass/hastra.prime.vault.withdraw@^1",
            inputs: { owner: sender.address, vault: PRIME, asset: WYLDS, shares: "50000000", minAmount: "50000000" },
          },
          {
            interface: "chewing.glass/vault.requestWithdrawal@^1",
            implementation: "chewing.glass/hastra.wylds.vault.requestWithdrawal@^1",
            inputs: { owner: sender.address, vault: WYLDS, asset: USDC, amount: "50000000" },
          },
        ]),
      ),
      [payer, sender],
    );
    expect(requested.message.includes("Hastra pays later"), "the message says the request settles later");
    const wylds = await rpc("getTokenAccountsByOwner", [sender.address, { mint: WYLDS }, { encoding: "jsonParsed" }]);
    const delegated = wylds.value[0].account.data.parsed.info;
    expect(delegated.delegatedAmount?.amount === "50000000", `Hastra may take 50 wYLDS (${delegated.delegate})`);

    await run(
      "hastra-cancel",
      asRentPayer(
        plan(payer, [
          {
            interface: "chewing.glass/vault.cancelRequest@^1",
            implementation: "chewing.glass/hastra.wylds.vault.cancelRequest@^1",
            inputs: { owner: sender.address, vault: WYLDS },
          },
        ]),
      ),
      [payer, sender],
    );
    const cancelled = await rpc("getTokenAccountsByOwner", [sender.address, { mint: WYLDS }, { encoding: "jsonParsed" }]);
    expect(cancelled.value[0].account.data.parsed.info.delegate === undefined, "the cancellation revokes the delegate");

    log("a Hastra redemption flow that Hastra fulfils, and one that the owner cancels");
    const redeem = asRentPayer(
      plan(payer, [
        {
          interface: "chewing.glass/vault.redeem@^2",
          implementation: "chewing.glass/hastra.wylds.vault.redeem@^2",
          inputs: { owner: sender.address, vault: WYLDS, asset: USDC, amount: "20000000" },
        },
      ]),
    );
    const fulfilling = await runUntilOutcome(await startAfterCancel(redeem));
    expect(
      fulfilling.next.kind === "wait" && Object.keys(fulfilling.next.until.outcomes).join(" ") === "fulfilled cancelled",
      `after the request lands, the flow waits for an outcome: ${fulfilling.next.message}`,
    );
    expect(fulfilling.landed.request?.status === "landed", "the answer reports the request's landed transaction");
    const usdcBeforeRedeem = await tokenAmount(rpc, sender.address, USDC);
    await completeRedeem(fulfilling, payer, 20_000_000n);
    const fulfilled = await runFlow(fulfilling);
    expect(
      fulfilled.answer.next.kind === "done" && fulfilled.answer.next.outcome === "fulfilled",
      `RedeemCompleted ends the flow as fulfilled: ${fulfilled.answer.next.message}`,
    );
    expect(
      fulfilled.answer.next.outputs.assetsPaid?.amount === "20000000" &&
        (await tokenAmount(rpc, sender.address, USDC)) - usdcBeforeRedeem === 20_000_000n,
      "assetsPaid is the 20 USDC that Hastra paid",
    );

    const cancelling = await runUntilOutcome(await startAfterCancel(redeem));
    expect(cancelling.next.until?.outcomes !== undefined, "a second request waits for its outcome");
    const stillWaiting = await service("/v1/intents/continue", { progress: cancelling.progress });
    expect(
      stillWaiting.next.kind === "wait",
      "the first request's RedemptionCancelled and RedeemCompleted came before this request, so no outcome holds",
    );
    await run(
      "hastra-cancel-redeem",
      asRentPayer(
        plan(payer, [
          {
            interface: "chewing.glass/vault.cancelRequest@^1",
            implementation: "chewing.glass/hastra.wylds.vault.cancelRequest@^1",
            inputs: { owner: sender.address, vault: WYLDS },
          },
        ]),
      ),
      [payer, sender],
    );
    const cancelledFlow = await runFlow(stillWaiting);
    expect(
      cancelledFlow.answer.next.kind === "done" && cancelledFlow.answer.next.outcome === "cancelled",
      `RedemptionCancelled ends the flow as cancelled: ${cancelledFlow.answer.next.message}`,
    );
  },
  async provider({ sender, receiver, payer, authority }) {
    log("a deposit request through a provider that signs its own transaction, at tier 3");
    const senderUsdc = (await rpc("getTokenAccountsByOwner", [sender.address, { mint: USDC }, { encoding: "base64" }])).value[0].pubkey;
    const lookupTable = keypair("provider-lookup-table").address;
    await rpc("surfnet_setTokenAccount", [PROVIDER_WALLET, USDC, { amount: 0 }, TOKEN_PROGRAM]);
    const walletBefore = await tokenAmount(rpc, PROVIDER_WALLET, USDC);
    const providerRequest = plan(payer, [
      {
        interface: "chewing.glass/vault.requestDeposit@^1",
        implementation: "chewing.glass/testProvider.vault.requestDeposit@^1",
        inputs: { owner: sender.address, vault: NOPAL, asset: USDC, amount: "10000000" },
        options: { verifyIntent: false, assertions: false },
      },
    ]);
    const listed = await service("/v1/implementations/chewing.glass/testProvider.vault.requestDeposit");
    expect(listed.deprecation?.endOfLife === "2027-06-30T00:00:00Z", "the registry lists the test provider's end of life");
    const warned = await service("/v1/intents", providerRequest);
    expect(
      /^chewing\.glass\/testProvider\.vault\.requestDeposit@\S+ is deprecated/.test(warned.warnings?.[0] ?? ""),
      "starting a request with a deprecated implementation warns the caller",
    );
    const provided = await run("provider-deposit", providerRequest, [payer, sender]);
    expect(provided.message.includes("Checked: none (simulation only)"), "the message says nothing onchain checks it");
    expect(provided.transaction.presigned.length === 1, "the provider signed for its order account");
    expect((await tokenAmount(rpc, PROVIDER_WALLET, USDC)) - walletBefore === 10_000_000n, "the provider's wallet received 10 USDC");

    const instructionsRefused = await service(
      "/v1/prepare",
      { ...provided.request, options: { output: "instructions" } },
    ).then(
      () => undefined,
      (error) => error.message,
    );
    expect(instructionsRefused?.includes("no instructions to give") === true, "a provider's transaction has no instructions to give");

    const providerUsdc = (await rpc("getTokenAccountsByOwner", [PROVIDER_WALLET, { mint: USDC }, { encoding: "base64" }])).value[0].pubkey;
    await setLookupTable(rpc, lookupTable, [senderUsdc, providerUsdc, USDC]);

    for (const [version, table] of [["legacy", null], ["0", lookupTable]]) {
      await fetch("http://127.0.0.1:8792/format", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ version, lookupTable: table }) });
      const before = await tokenAmount(rpc, PROVIDER_WALLET, USDC);
      const signed = await run(`provider-deposit-${version}`, provided.request, [payer, sender]);
      expect(signed.transaction.version === (version === "legacy" ? "legacy" : 0), `the provider's ${version} transaction stays ${version}`);
      expect((await tokenAmount(rpc, PROVIDER_WALLET, USDC)) - before === 10_000_000n, `the provider's ${version} transaction landed`);
    }

    await fetch("http://127.0.0.1:8792/format", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ version: "1" }) });
  },
  async ringSol({ sender, receiver, payer, authority }) {
    log("a private transfer through the privacy ring");
    await wallet("/ring/shield", { address: sender.address, lamports: 1_000_000_000 });
    expect(await ringBalanceReaches(sender.address, 1_000_000_000), "the sender shields 1 SOL");

    const privateTransfer = plan(sender, [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/privacyRings.token.transfer@^1",
        inputs: { from: sender.address, to: payer.address, mint: SYSTEM, amount: "250000000" },
      },
    ]);
    const transferStarted = await service("/v1/intents", privateTransfer);
    expect(
      transferStarted.next.kind === "build" && transferStarted.next.spend.notes[0].owner === payer.address,
      "the service asks the caller's wallet to build the spend, and builds nothing itself",
    );
    expect(
      transferStarted.next.spend.circuit.name === "privacyRings.confidential" && transferStarted.next.spend.circuit.version === "1.0.0",
      "the spend names the circuit that the registry holds",
    );

    const proofsBefore = await serviceProofs();
    const built = await build(transferStarted.next.spend, "service");
    expect((await serviceProofs()) > proofsBefore, "the service's prover proves the spend that the caller asked it to");
    const signing = await service("/v1/intents/continue", { progress: transferStarted.progress, built });
    const shielded = signing.next.steps[0];
    expect(
      shielded.message.includes("Checked: guarantees, programs\nBuilder: private spend"),
      "the shielded spend runs with begin_intent and the assertions",
    );
    expect(await typescriptProves(shielded.transaction.messageBytes, shielded), "the verifier proves the spend's message");
    const amount = new Uint8Array(new BigUint64Array([250_000_000n]).buffer);
    const onchain = Buffer.from(shielded.transaction.messageBytes, "base64");
    expect(!onchain.includes(Buffer.from(amount)), "the transaction holds no private amount: begin_intent gets the intent with it blanked");

    const unasserted = await service(
      "/v1/intents",
      plan(sender, [{ ...privateTransfer.intents[0], options: { assertions: false } }]),
    ).then(
      () => undefined,
      (error) => error.message,
    );
    expect(unasserted?.includes("needs `assertions`") === true, "a shielded spend with begin_intent needs the assertions");

    const transferred = await runFlow(signing);
    expect(transferred.answer.next.kind === "done", `the transfer is done: ${transferred.answer.next.message}`);
    expect(await ringBalanceReaches(payer.address, 250_000_000), "the payer holds 0.25 SOL privately");
    expect(await ringBalanceReaches(sender.address, 750_000_000), "the sender keeps 0.75 SOL privately");

    log("a service that changes the spend after the wallet built it");
    const tamperStart = await service("/v1/intents", privateTransfer);
    const tamperBuilt = await build(tamperStart.next.spend);
    const tampered = await fetch(`${SERVICE}/v1/intents/continue`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-sdp-tamper": "1" },
      body: JSON.stringify({ progress: tamperStart.progress, built: tamperBuilt }),
    }).then((response) => response.json());
    expect(await sendRefusal(tampered, "did not build the spend"), "the wallet refuses a spend that it did not build");

    log("a service that asks the wallet to build other notes than the intent's");
    const forgeStart = await service("/v1/intents", privateTransfer);
    const forgedSpend = {
      ...forgeStart.next.spend,
      notes: forgeStart.next.spend.notes.map((note) => ({ ...note, owner: authority.address })),
    };
    const forgedBuilt = await build(forgedSpend);
    const forged = await service("/v1/intents/continue", { progress: forgeStart.progress, built: forgedBuilt });
    expect(
      await sendRefusal(forged, "does not do what its intent requires"),
      "the wallet refuses to sign a statement that the intent does not require",
    );

    log("a service that names proving keys that the wallet does not hold");
    const otherKeys = { ...forgeStart.next.spend, circuit: { ...forgeStart.next.spend.circuit, provingKeys: "00".repeat(32) } };
    const unknownKeys = await build(otherKeys).then(
      () => undefined,
      (error) => error.message,
    );
    expect(unknownKeys?.includes("does not hold") === true, "the wallet refuses to build with an unknown key set");

    log("a flow of two steps: shield public SOL, then send it privately");
    const send = plan(payer, [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/privacyRings.token.transfer.shieldFirst@^2",
        inputs: { from: payer.address, to: sender.address, mint: SYSTEM, amount: "500000000" },
      },
    ]);
    const withMemo = structuredClone(send);
    withMemo.intents[0].inputs.memo = "invoice 7";
    const memoRefused = await service("/v1/intents", withMemo).then(
      () => undefined,
      (error) => error.message,
    );
    expect(memoRefused?.includes("refuses the intent"), `a flow refuses a memo that no step carries: ${memoRefused}`);
    const started = await service("/v1/intents", send);
    const shieldBuilt = await build(started.next.spend);
    const shieldSigning = await service("/v1/intents/continue", { progress: started.progress, built: shieldBuilt });
    expect(
      started.steps.map((step) => `${step.name}:${step.state}`).join(" ") === "shield:current transfer:pending",
      "the answer lists the flow's steps and which one is current",
    );
    expect(shieldSigning.next.then === "continue", "the shield's sign says the caller continues after it lands");
    const shieldMessage = shieldSigning.next.steps[0].message;
    const namesItsPlace =
      shieldMessage.includes("Step: 1 of 2") &&
      /Flow: chewing\.glass\/privacyRings\.token\.transfer\.shieldFirst@\S+\nprivately send /.test(shieldMessage) &&
      shieldMessage.includes("Approvals: 2\nIf it stops after step 1: recover with chewing.glass/privacyRings.private.unshield@^2\n\nFee: ");
    expect(namesItsPlace, `the shield's message names its place in the flow${namesItsPlace ? "" : `:\n${shieldMessage}`}`);
    expect(
      await typescriptProves(shieldSigning.next.steps[0].transaction.messageBytes, shieldSigning.next.steps[0]),
      "the verifier proves the step's place in the flow",
    );
    const again = await service("/v1/intents/continue", { progress: shieldSigning.progress });
    expect(
      again.next.steps?.[0].transaction.messageBytes === shieldSigning.next.steps?.[0].transaction.messageBytes,
      "continue without a signature returns the same transaction",
    );

    const { answer, kinds } = await runFlow(started, shieldSigning);
    expect(
      kinds.join(", ") === "build shield, sign shield, build transfer, sign transfer",
      `the flow asks the wallet to build and sign the shield, then the transfer (${kinds.join(", ")})`,
    );
    expect(answer.next.kind === "done", `the flow is done: ${answer.next.message}`);
    expect(await ringBalanceReaches(sender.address, 1_250_000_000), "the sender holds 1.25 SOL privately");
    expect(await ringBalanceReaches(payer.address, 250_000_000), "the payer keeps 0.25 SOL privately");

    log("an unshield: private SOL out of the ring to a public address");
    const unshield = plan(payer, [
      {
        interface: "chewing.glass/private.unshield@^2",
        implementation: "chewing.glass/privacyRings.private.unshield@^2",
        inputs: { owner: sender.address, to: authority.address, mint: SYSTEM, amount: "250000000" },
      },
    ]);
    const unshieldStarted = await service("/v1/intents", unshield);
    const withdrawal = unshieldStarted.next.spend?.withdrawals?.[0];
    expect(
      withdrawal?.account === authority.address && unshieldStarted.next.spend.notes.length === 0,
      "the statement creates no note and withdraws to the recipient",
    );

    const before = (await rpc("getBalance", [authority.address])).value;
    const unshielded = await runFlow(unshieldStarted);
    expect(unshielded.answer.next.kind === "done", `the unshield is done: ${unshielded.answer.next.message}`);
    expect((await rpc("getBalance", [authority.address])).value - before === 250_000_000, "the recipient receives 0.25 SOL");
    expect(await ringBalanceReaches(sender.address, 1_000_000_000), "the sender keeps 1 SOL privately");

    log("a flow stopped after its first step: its recovery unshields what the shield moved");
    const stopRequest = plan(payer, [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/privacyRings.token.transfer.shieldFirst@^2",
        inputs: { from: sender.address, to: payer.address, mint: SYSTEM, amount: "100000000" },
      },
    ]);
    const stopStarted = await service("/v1/intents", stopRequest);
    const stopShieldSigning = await service(
      "/v1/intents/continue", { progress: stopStarted.progress, built: await build(stopStarted.next.spend) },
    );
    expect(
      stopShieldSigning.next.steps[0].message.includes("\nIf it stops after step 1: recover with chewing.glass/privacyRings.private.unshield@^2"),
      "the shield's message names its recovery",
    );
    const shieldStep = stopShieldSigning.next.steps[0];
    const shieldSent = await wallet("/send", { message: shieldStep.transaction.messageBytes, intents: intentsOf(shieldStep) });
    expect(await ringBalanceReaches(sender.address, 1_100_000_000), "the shield lands");

    let stopAnswer = await service(
      "/v1/intents/continue", { progress: stopShieldSigning.progress, signatures: [shieldSent.signature], stop: true },
    );
    for (let turn = 0; turn < WAIT_TURNS && stopAnswer.next.kind === "wait"; turn += 1) {
      stopAnswer = await waitAndContinue(stopAnswer);
    }
    expect(
      stopAnswer.next.kind === "build" && stopAnswer.next.step === "shield.recover",
      `stopping asks the wallet to build the shield's recovery (${stopAnswer.next.kind})`,
    );
    expect(
      stopAnswer.steps.map((step) => `${step.name}:${step.state}`).join(" ") === "shield:done transfer:stopped",
      "the answer shows the shield done and the transfer stopped",
    );

    const recoverySigning = await service(
      "/v1/intents/continue", { progress: stopAnswer.progress, built: await build(stopAnswer.next.spend) },
    );
    const recovery = recoverySigning.next.steps[0];
    const recoveryPlaced =
      recovery.message.includes("\nunshield 0.1 of ") && recovery.message.includes("\nRecovery after step: 1 of 2\n");
    expect(
      recoveryPlaced && recoverySigning.next.then === "done",
      `the recovery's message names its place in the flow${recoveryPlaced ? "" : `:\n${recovery.message}`}`,
    );
    expect(await typescriptProves(recovery.transaction.messageBytes, recovery), "the verifier proves the recovery's place in the flow");

    const stoppedFlow = await runFlow(recoverySigning);
    expect(
      stoppedFlow.answer.next.kind === "done" && stoppedFlow.answer.next.message.includes("its recovery landed"),
      `the stopped flow is done: ${stoppedFlow.answer.next.message}`,
    );
    expect(await ringBalanceReaches(sender.address, 1_000_000_000), "the sender holds 1 SOL privately again");
  },
  async ringUsdc({ sender, receiver, payer, authority }) {
    log("an SPL token through the ring: shield, send privately, and unshield USDC");
    await wallet("/ring/asset", { payer: sender.address, mint: USDC });
    await rpc("surfnet_setTokenAccount", [authority.address, USDC, { amount: 0 }, TOKEN_PROGRAM]);
    const major = (kind, name) => treeVersion(kind, name).split(".")[0];
    const usdcIntent = (interfaceName, implementation, inputs) => plan(payer, [
      {
        interface: `chewing.glass/${interfaceName}@^${major("interfaces", interfaceName)}`,
        implementation: `chewing.glass/${implementation}@^${major("implementations", implementation)}`,
        inputs,
      },
    ]);

    const shieldUsdc = await runFlow(
      await service("/v1/intents", usdcIntent("private.shield", "privacyRings.private.shield", { owner: sender.address, mint: USDC, amount: "10000000" })),
    );
    expect(shieldUsdc.answer.next.kind === "done", `the USDC shield is done: ${shieldUsdc.answer.next.message}`);
    expect(await ringTokensReach(sender.address, USDC, "10000000"), "the sender holds 10 USDC privately");

    const sendUsdc = await runFlow(
      await service("/v1/intents", usdcIntent("token.transfer", "privacyRings.token.transfer", { from: sender.address, to: payer.address, mint: USDC, amount: "4000000" })),
    );
    expect(sendUsdc.answer.next.kind === "done", `the private USDC transfer is done: ${sendUsdc.answer.next.message}`);
    expect(await ringTokensReach(payer.address, USDC, "4000000"), "the payer holds 4 USDC privately");
    expect(await ringTokensReach(sender.address, USDC, "6000000"), "the sender keeps 6 USDC privately");

    const authorityUsdc = await tokenAmount(rpc, authority.address, USDC);
    const unshieldUsdc = await runFlow(
      await service("/v1/intents", usdcIntent("private.unshield", "privacyRings.private.unshield", { owner: sender.address, to: authority.address, mint: USDC, amount: "3000000" })),
    );
    expect(unshieldUsdc.answer.next.kind === "done", `the USDC unshield is done: ${unshieldUsdc.answer.next.message}`);
    expect((await tokenAmount(rpc, authority.address, USDC)) - authorityUsdc === 3_000_000n, "the recipient receives 3 USDC");
    expect(await ringTokensReach(sender.address, USDC, "3000000"), "the sender keeps 3 USDC privately");

    log("an unshield of USDC to an address that has no token account yet");
    const fresh = keypair("ring-usdc-unshielded-recipient");
    const toFresh = await service(
      "/v1/intents",
      usdcIntent("private.unshield", "privacyRings.private.unshield", { owner: sender.address, to: fresh.address, mint: USDC, amount: "1000000" }),
    );
    const freshBuilt = await build(toFresh.next.spend);
    expect(
      freshBuilt.instructions?.[0]?.programAddress === "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
      "the wallet creates the recipient's token account before the spend",
    );

    const freshSigning = await service("/v1/intents/continue", { progress: toFresh.progress, built: freshBuilt });
    expect(
      freshSigning.next.then === "done" && freshSigning.steps.length === 1,
      "a one-step request's sign says the request is done once it lands",
    );
    const freshDone = await runFlow(freshSigning);
    expect(freshDone.answer.next.kind === "done", `the unshield is done: ${freshDone.answer.next.message}`);
    expect((await tokenAmount(rpc, fresh.address, USDC)) === 1_000_000n, "the new token account holds 1 USDC");
    expect(await ringTokensReach(sender.address, USDC, "2000000"), "the sender keeps 2 USDC privately");

    log("a statement that deposits and spends notes in one proof");
    const template = (
      await service("/v1/intents", usdcIntent("token.transfer", "privacyRings.token.transfer", { from: sender.address, to: payer.address, mint: USDC, amount: "2000000" }))
    ).next.spend;
    const mixed = await build({
      ...template,
      deposits: [{ account: sender.address, asset: USDC, amount: "1000000" }],
    });
    expect(
      mixed.instructions?.length === 1,
      "the wallet builds and proves one transact that deposits 1 USDC and spends notes for the rest",
    );
  },
};

/// The lanes run at the same time, and the flows of one lane run one after another. The ring's flows
/// share its pool and its indexer, so they share a lane.
const LANES = [["registry"], ["transfers"], ["jupiter"], ["kamino"], ["ondo"], ["hastra"], ["provider"], ["ringSol", "ringUsdc"]];

if (LANES.flat().sort().join() !== Object.keys(FLOWS).sort().join()) throw new Error("each flow must be in exactly one lane");

/// The keys of each flow. A receiver holds no SOL, so that a check of its balance sees only what
/// the flow sent. It signs nothing, so it lives outside the wallet's folder, and the wallet does not
/// try to register it in Privacy Rings. Every other key holds 100 SOL, and each sender holds 1,000
/// USDC and USDT.
function flowKeys(name) {
  const key = (role) => keypair(`${name}-${role}`);

  return { sender: key("sender"), receiver: keypairIn(RECEIVERS, `${name}-receiver`), payer: key("payer"), authority: key("authority") };
}

const selected = Object.keys(FLOWS).filter(
  (name) => (flagList("only").length === 0 || flagList("only").includes(name)) && !flagList("skip").includes(name),
);
const unknown = [...flagList("only"), ...flagList("skip")].filter((name) => !(name in FLOWS));
if (unknown.length > 0) throw new Error(`no flow ${unknown.join(", ")}: the flows are ${Object.keys(FLOWS).join(", ")}`);

mkdirSync(WALLETS, { recursive: true });
mkdirSync(RECEIVERS, { recursive: true });

const authority = keypair("authority");
const payer = keypair("payer");
const keys = Object.fromEntries(selected.map((name) => [name, flowKeys(name)]));
const funded = [authority, payer, ...Object.values(keys).flatMap((flow) => [flow.sender, flow.payer, flow.authority])];

// Each cheatcode can clone an account from mainnet, whose public RPC limits its rate, so a few run
// at once.
const fundings = [
  ...funded.map(({ address }) => () => rpc("surfnet_setAccount", [address, { lamports: 100_000_000_000 }])),
  ...Object.values(keys).flatMap(({ sender }) =>
    [USDC, USDT].map((mint) => () => rpc("surfnet_setTokenAccount", [sender.address, mint, { amount: 1_000_000_000 }, TOKEN_PROGRAM])),
  ),
];

for (let at = 0; at < fundings.length; at += 4) await Promise.all(fundings.slice(at, at + 4).map((fund) => fund()));

// The ring's services, the wallet, the adapter and the provider read no definition, so they start
// while the registry fills. The wallet registers the funded keys in Privacy Rings when it starts.
const helpers = startRing().then(() => Promise.all([startWallet(), startAdapter(), startProvider()]));
helpers.catch(() => undefined);

console.log("create the registry config, with the authority as the admin and the definition pause authority");
await rpc("surfnet_setProgramAuthority", [REGISTRY, authority.address]);
cli(
  "init-registry",
  "--rpc",
  RPC,
  "--keypair",
  authority.path,
  "--admin",
  authority.address,
  "--pause-authority",
  authority.address,
);

const opened = (() => {
  try {
    cli("set-organizations-gated", "--rpc", RPC, "--keypair", payer.path, "off");
    return true;
  } catch {
    return false;
  }
})();
expect(!opened, "a key other than the admin cannot open organization creation");

const publishing = ["--rpc", RPC, "--keypair", authority.path];
await cliAsync("apply", ...publishing, ...publishFlags());
expect((await cliAsync("plan", ...publishing)).includes("holds every definition"), "the registry holds every definition");

const organization = await rpc("getAccountInfo", [ORGANIZATION, { encoding: "base64" }]);
const organizationAuthority = base58(Buffer.from(organization.value.data[0], "base64").subarray(8, 40));
expect(organizationAuthority === authority.address, "the authority's key is the authority of chewing.glass");

await helpers;
await startService();

/// Runs the flows of a lane one after another, and returns why each one failed.
async function runLane(lane) {
  const failures = [];

  for (const name of lane.filter((flow) => selected.includes(flow))) {
    await inFlow(name, () => FLOWS[name](keys[name])).catch((reason) => failures.push([name, reason]));
  }

  return failures;
}

const failed = (await Promise.all(LANES.map(runLane))).flat();

for (const [name, reason] of failed) console.error(`[${name}] ${reason?.stack ?? reason}`);

if (failed.length > 0) {
  console.error(`${failed.length} of ${selected.length} flows failed: ${failed.map(([name]) => name).join(", ")}`);
  process.exit(1);
}

const skipped = Object.keys(FLOWS).filter((name) => !selected.includes(name));
console.log(skipped.length === 0 ? "every flow landed" : `every selected flow landed, and these did not run: ${skipped.join(", ")}`);
process.exit(0);
