// A Vector wallet as a member of a Squads v4 multisig on a surfnet that forks mainnet, through the
// service: the owner signs the text of a proposal, an approval, and an execution of a SOL transfer
// from the multisig's vault, and the treasury pays. The proposal states the transfer as an intent.
// The vote sends no stored `execute`: the service reads it from the stored transaction. The text of
// the execution names the transaction and not the transfer. The wallet's system address is the member. Then the wallet proposes, approves, and
// executes a release of a program whose upgrade authority is the vault: one intent that upgrades
// the program and sets its IDL. At the same time, a keypair authority releases a program through
// `POST /v1/intents` in one transaction. Run it with
// `e2e/run-all.sh squads.mjs`, or on a surfnet with the programs placed:
//
//   just surfnet
//   node programs/tools/deploy-surfnet.mjs
//   node e2e/squads.mjs [rpc]
//
// `SERVICE_PORT` and `WALLET_PORT` move the service and the wallet that it starts, beside a running
// playground.

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";

import { currentFlow, inFlow, positional, timed } from "./profile.mjs";
import { SYSTEM, call, cli, createVectorWallet, expect, fromBase58, intentsOf, keypair, keypairFileSigner, pause, poll, publishDefinitions, rpcClient, sendMessage, signVectorText, textSigner } from "./surfnet.mjs";

const RPC = positional()[0] ?? "http://127.0.0.1:8899";
const SERVICE_PORT = process.env.SERVICE_PORT ?? "8787";
const WALLET_PORT = process.env.WALLET_PORT ?? "8794";
const SERVICE = `http://127.0.0.1:${SERVICE_PORT}`;
const WALLET = `http://127.0.0.1:${WALLET_PORT}`;
const SOL = 1_000_000_000n;
const WALLETS = process.env.E2E_OUT ? `${process.env.E2E_OUT}/wallets/` : new URL("../target/squads-e2e/wallets/", import.meta.url).pathname;
const rpc = rpcClient(RPC);

/// A line of the current flow's output, under the flow's name.
const log = (text) => console.log(currentFlow() ? `[${currentFlow()}] ${text}` : text);

/// Surfpool serves its WebSocket on the port after its RPC port.
const WS = (() => {
  const url = new URL(RPC);
  url.protocol = "ws:";
  url.port = String(Number(url.port) + 1);

  return url.toString();
})();

async function waitFor(url) {
  const up = await poll(() => fetch(url).then(() => true, () => false), (answered) => answered, { attempts: 1200, intervalMs: 50 });

  if (up === undefined) throw new Error(`${url} did not start`);
}

async function lamports(address) {
  return BigInt((await rpc("getAccountInfo", [address, { encoding: "base64" }])).value?.lamports ?? 0);
}

/// The multisig's last transaction index, after its discriminator, create key, config authority,
/// threshold, and time lock.
async function lastIndex(multisig) {
  const account = await rpc("getAccountInfo", [multisig, { encoding: "base64" }]);

  return Buffer.from(account.value.data[0], "base64").readBigUInt64LE(8 + 32 + 32 + 2 + 4);
}

mkdirSync(WALLETS, { recursive: true });
const authority = keypair(WALLETS, "authority", { keep: true });
const [treasury, proposer, bob] = ["treasury", "proposer", "bob"].map((name) => keypair(WALLETS, name, { keep: true }));

for (const { address } of [authority, treasury, proposer]) {
  await rpc("surfnet_setAccount", [address, { lamports: 100_000_000_000 }]);
}

await publishDefinitions(rpc, RPC, authority);

const children = [
  spawn(new URL("../target/debug/intents-service", import.meta.url).pathname, ["--rpc", RPC, "--ws", WS, "--listen", `127.0.0.1:${SERVICE_PORT}`, "--cluster", "localnet"], {
    stdio: "inherit",
  }),
  spawn(
    new URL("../target/debug/intents-local-wallet", import.meta.url).pathname,
    ["--rpc", RPC, "--wallets", WALLETS, "--listen", `127.0.0.1:${WALLET_PORT}`, "--service", SERVICE],
    { stdio: "inherit" },
  ),
];
process.on("exit", () => children.forEach((child) => child.kill()));
await timed("start a service", async () => {
  await waitFor(`${SERVICE}/health`);
  await waitFor(`${WALLET}/wallets`);
});

const owner = await textSigner();
const treasurySigner = await keypairFileSigner(treasury.path);
const member = await createVectorWallet({ service: SERVICE, rpc, owner, payer: treasurySigner });
await confirmed(member.signature);
await rpc("surfnet_setAccount", [member.systemWallet, { lamports: 1_000_000_000 }]);

const created = cli("multisig-create", "--rpc", RPC, "--keypair", proposer.path, "--member", member.systemWallet);
const multisig = created.match(/multisig (\S+)/)[1];
const vault = created.match(/vault (\S+)/)[1];
await rpc("surfnet_setAccount", [vault, { lamports: 5_000_000_000 }]);
log(`multisig ${multisig}, its vault ${vault}, the member ${member.systemWallet}`);

const transfer = {
  interface: "chewing.glass/token.transfer@^1",
  implementation: "chewing.glass/system.token.transfer@^1",
  inputs: { from: vault, to: bob.address, mint: SYSTEM, amount: (SOL / 10n).toString(), memo: null },
};

/// A plan of one intent that the Vector wallet signs and the treasury pays for.
const plan = (intent) => ({
  spec: "intents@1",
  kind: "plan",
  payers: { fee: treasury.address },
  intents: [intent],
});

/// The owner signs the text of `request`, and the treasury sends the message that carries the
/// signature.
async function send(request) {
  const signed = await signVectorText({ service: SERVICE, wallet: member, plan: request, owner });
  const signature = await sendMessage(rpc, signed.messageBytes, treasurySigner);
  await confirmed(signature);

  return { text: signed.text, signature };
}

/// Waits until the cluster confirms `signature`, so that the next step plans on its result. The
/// service serves an account that it read as absent for 400 ms more (`DEFAULT_MAX_AGE`), so the wait
/// lasts past that too.
async function confirmed(signature) {
  const status = await poll(
    async () => (await rpc("getSignatureStatuses", [[signature]])).value[0],
    (seen) => Boolean(seen?.err) || seen?.confirmationStatus === "confirmed" || seen?.confirmationStatus === "finalized",
    { attempts: 600, intervalMs: 50 },
  );

  if (status === undefined) throw new Error(`${signature} did not confirm`);
  if (status.err) throw new Error(`${signature} failed: ${JSON.stringify(status.err)}`);

  await pause(500);
}

const LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
const PROGRAM_METADATA = "ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S";
const IDL_SEED = Buffer.from("idl".padEnd(16, "\0"));
const DEPLOY = new URL("../programs/target/deploy/", import.meta.url).pathname;
const OLD_EXECUTABLE = readFileSync(`${DEPLOY}test_builder.so`);
const NEW_EXECUTABLE = readFileSync(`${DEPLOY}test_transfer_hook.so`);
const NEW_IDL = Buffer.from('{"name":"example","version":"0.2.0","instructions":[]}');

/// The address of `seeds` under `program`, from the Solana CLI.
function programAddress(program, ...seeds) {
  return JSON.parse(execFileSync("solana", ["find-program-derived-address", program, ...seeds, "--output", "json"], { encoding: "utf8" })).address;
}

/// The program metadata program's header for the program: a buffer or a metadata account, its
/// authority, mutable and canonical, the IDL seed, JSON in UTF-8, and the data's length.
function metadataData(discriminator, program, authority, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32LE(data.length);

  return Buffer.concat([Buffer.from([discriminator]), program, authority, Buffer.from([1, 1]), IDL_SEED, Buffer.from([1, 0, 1, 0]), length, Buffer.alloc(5), data]);
}

/// A program whose upgrade authority is `authority`, a buffer of a new build, and the program's
/// canonical IDL with a buffer of a new IDL. `authority` holds both buffers.
async function placeRelease(authority) {
  const [program, buffer, idlBuffer] = ["program", "buffer", "idl-buffer"].map((name) => keypair(WALLETS, `release-${currentFlow()}-${name}`).address);
  const padded = Buffer.concat([OLD_EXECUTABLE, Buffer.alloc(Math.max(0, NEW_EXECUTABLE.length - OLD_EXECUTABLE.length))]);
  await rpc("surfnet_writeProgram", [program, padded.toString("hex"), 0]);
  await rpc("surfnet_setProgramAuthority", [program, authority]);

  const key = (address) => Buffer.from(fromBase58(address));
  const bufferData = Buffer.concat([Buffer.from([1, 0, 0, 0, 1]), key(authority), NEW_EXECUTABLE]);
  await rpc("surfnet_setAccount", [buffer, { lamports: 20 * Number(SOL), data: bufferData.toString("hex"), owner: LOADER }]);

  const metadata = programAddress(PROGRAM_METADATA, `pubkey:${program}`, `hex:${IDL_SEED.toString("hex")}`);
  const oldIdl = metadataData(2, key(program), Buffer.alloc(32), Buffer.from('{"name":"example","version":"0.1.0"}'));
  await rpc("surfnet_setAccount", [metadata, { lamports: Number(SOL), data: oldIdl.toString("hex"), owner: PROGRAM_METADATA }]);
  const newIdl = metadataData(1, key(program), key(authority), NEW_IDL);
  await rpc("surfnet_setAccount", [idlBuffer, { lamports: Number(SOL), data: newIdl.toString("hex"), owner: PROGRAM_METADATA }]);

  // The loader refuses to upgrade a program in the slot that placed it. The service simulates with
  // the clock from its cache, which holds an account for 400 ms, so the wait lasts past that too.
  const placed = await rpc("getSlot", []);
  while ((await rpc("getSlot", [])) <= placed) await pause(20);
  await pause(500);

  return { program, buffer, idlBuffer, metadata, programData: programAddress(LOADER, `pubkey:${program}`) };
}

/// The program runs the new build, and its IDL is the new IDL.
async function released({ programData, metadata }) {
  const data = async (address) => Buffer.from((await rpc("getAccountInfo", [address, { encoding: "base64" }])).value.data[0], "base64");
  const installed = (await data(programData)).subarray(45, 45 + NEW_EXECUTABLE.length);

  return installed.equals(NEW_EXECUTABLE) && (await data(metadata)).subarray(96).equals(NEW_IDL);
}

const releaseIntent = (release, authority) => ({
  interface: "chewing.glass/program.release@^2",
  implementation: "chewing.glass/bpf.program.release@^2",
  inputs: { authority, program: release.program, buffer: release.buffer, idlBuffer: release.idlBuffer },
});

/// The Vector wallet's proposals of a transfer, then of a release, on one multisig. Each proposal
/// takes the multisig's next index, so they run in order.
async function proposals() {
  const index = ((await lastIndex(multisig)) + 1n).toString();
  const voter = { member: member.systemWallet, multisig, transactionIndex: index };

  log("the wallet proposes the transfer, which the stored execute refuses after an hour");
  const expiresAt = Math.floor(Date.now() / 1000) + 3600;
  const proposed = await send(
    plan({
      interface: "chewing.glass/multisig.propose@^1",
      implementation: "chewing.glass/squads.v4.propose@^1",
      inputs: { ...voter, transaction: transfer, expiresAt: String(expiresAt) },
    }),
  );
  log(`  text: ${proposed.text}`);
  const expiry = `expiry ${expiresAt}`;
  const transferText = `transfer 0.1 SOL from ${vault}`;
  const checkedLine = `to ${bob.address}\n  Checked: guarantees, instructions\n`;
  expect(proposed.text.includes(`propose tx ${index} of ${multisig}`), "the text names the transaction and the multisig");
  expect(proposed.text.includes(expiry) && proposed.text.includes("chewing.glass/system.token.transfer@"), "the text names the expiry and the transfer's implementation");
  expect(proposed.text.includes(transferText) && proposed.text.includes(`to ${bob.address}`), "the text shows the transfer");
  expect(proposed.text.includes(checkedLine), "the text shows the transfer's checks");

  const read = await call(SERVICE, "/v1/read", {
    interface: "chewing.glass/multisig.storedIntent@^3",
    implementation: "chewing.glass/squads.v4.storedIntent@^3",
    inputs: { multisig, transactionIndex: String(index) },
  });
  const stored = read.outputs.intent;
  expect(stored.implementation.startsWith("chewing.glass/system.token.transfer@") && stored.inputs.to === bob.address, "the storedIntent read gives the transfer that the stored execute runs");

  /// A vote names the stored transaction only. The service reads its stored execute.
  const majors = { approve: 2, execute: 3 };
  const vote = (verb, inputs = voter) => ({
    interface: `chewing.glass/multisig.${verb}@^${majors[verb]}`,
    implementation: `chewing.glass/squads.v4.${verb}@^${majors[verb]}`,
    inputs,
  });

  const previewed = await call(SERVICE, "/v1/prepare", plan(vote("approve")));
  const found = previewed.intents[0].foundStoredExecutes?.[0];
  expect(found?.data === read.outputs.execute && found?.intent.inputs.to === bob.address, "the service finds the transfer in the stored execute");
  expect(previewed.message.includes(transferText), "the vote's message shows the transfer");

  log("the wallet approves it");
  const approved = await send(plan(vote("approve")));
  log(`  text: ${approved.text}`);
  expect(approved.text.includes(`approve tx ${index} of ${multisig}`), "the text names the transaction");
  expect(approved.text.includes(expiry), "the approval names the expiry of the stored execute");
  expect(approved.text.includes(transferText), "the approval shows the transfer");
  expect(approved.text.includes(checkedLine), "the approval shows the transfer's checks");

  log("the wallet executes it");
  const bobBefore = await lamports(bob.address);
  const executed = await send(plan(vote("execute")));
  log(`  text: ${executed.text}`);
  expect(executed.text.includes(`execute tx ${index} of ${multisig}`), "the text names the transaction");
  expect(!executed.text.includes(transferText), "the text of the execution leaves out the transfer");
  expect((await lamports(bob.address)) - bobBefore === SOL / 10n, "bob holds 0.1 SOL more");

  log("the wallet proposes a release whose upgrade authority is the multisig's vault");
  const throughVault = await placeRelease(vault);
  const releaseIndex = ((await lastIndex(multisig)) + 1n).toString();
  const releaseVoter = { ...voter, transactionIndex: releaseIndex };
  const proposedRelease = await send(
    plan({
      interface: "chewing.glass/multisig.propose@^1",
      implementation: "chewing.glass/squads.v4.propose@^1",
      inputs: { ...releaseVoter, transaction: releaseIntent(throughVault, vault) },
    }),
  );
  log(`  text: ${proposedRelease.text}`);
  expect(proposedRelease.text.includes("\n  chewing.glass/bpf.program.release@"), "the text names the release's implementation");
  expect(proposedRelease.text.includes(`\n  upgrade program ${throughVault.program}`), "the text shows the release under it");
  expect(proposedRelease.text.includes("; its upgrade authority's verify record names "), "the text names the verify record of the program's upgrade authority");
  expect(proposedRelease.text.length <= 1212, `the text fits a Ledger's 1,212 bytes: ${proposedRelease.text.length}`);

  log("the wallet approves and executes the release");
  const approvedRelease = await send(plan(vote("approve", releaseVoter)));
  log(`  text: ${approvedRelease.text}`);
  expect(approvedRelease.text.includes("; set its IDL to "), "the approval shows the upgrade and the IDL set");
  await send(plan(vote("execute", releaseVoter)));
  expect(await released(throughVault), "the vault's program runs the new build, with the new IDL");
}

/// A release that the treasury signs alone. It shares no account with the multisig's proposals.
async function directRelease() {
  log("the treasury releases a program through POST /v1/intents");
  const direct = await placeRelease(treasury.address);
  let answer = await call(SERVICE, "/v1/intents", plan(releaseIntent(direct, treasury.address)));
  expect(answer.next.kind === "sign" && answer.next.steps.length === 1, "one transaction holds the release");
  log(`  message: ${answer.next.steps[0].message}`);

  for (let turn = 0; turn < 10 && answer.next.kind !== "done"; turn += 1) {
    const signatures = [];

    for (const step of answer.next.steps ?? []) {
      const sent = await call(WALLET, "/send", { message: step.transaction.messageBytes, intents: intentsOf(step) });
      await confirmed(sent.signature);
      signatures.push(sent.signature);
    }

    answer = await call(SERVICE, "/v1/intents/continue", { progress: answer.progress, signatures });
  }

  expect(answer.next.kind === "done", "the release is done after one transaction");
  expect(await released(direct), "the program runs the new build, with the new IDL");
}

await Promise.all([inFlow("multisig", proposals), inFlow("release", directRelease)]);

log("done");
process.exit(0);
