// A bunker on the playground's surfnet, as a browser wallet drives it: an Ed25519 key that signs
// text only, a vault that holds the funds, and a local wallet that pays the fees. Run it after
// `just playground`:
//
//   node e2e/bunker.mjs [rpc]
//
// It sends 1 USDC from the vault to bob, then shows the bunker refuse other text and a replay.

import { SYSTEM, TOKEN_PROGRAM, USDC, bookOf, call, expect, poll, rpcClient, textSigner, tokenAmount } from "./surfnet.mjs";

const RPC = process.argv[2] ?? "http://127.0.0.1:8899";
const SERVICE = "http://127.0.0.1:8787";
const WALLET = "http://127.0.0.1:8794";
const rpc = rpcClient(RPC);

const ownerKey = await textSigner();
const owner = ownerKey.address;

const wallets = (await call(WALLET, "/wallets")).wallets;
const payer = wallets.find((wallet) => wallet.name === "treasury").address;
const bob = wallets.find((wallet) => wallet.name === "bob").address;
const bunker = await call(SERVICE, `/v1/bunker/${owner}`);
const setup = await call(SERVICE, "/v1/wallets", {
  type: "bunker", owner, payers: { fee: payer },
});
if (setup.transaction) {
  await call(WALLET, "/send", { message: setup.transaction.messageBytes, presigned: [] });
}
const opened = await poll(() => call(SERVICE, `/v1/bunker/${owner}`), (wallet) => wallet.walletRegistered, { attempts: 40, intervalMs: 100 });

console.log(`owner ${owner}, vault ${bunker.vault}, lane 0 nonce ${opened.lanes[0].nonce}`);

await rpc("surfnet_setAccount", [bunker.vault, { lamports: 1_000_000_000 }]);
await rpc("surfnet_setTokenAccount", [bunker.vault, USDC, { amount: 10_000_000, state: "initialized" }, TOKEN_PROGRAM]);

const transfer = {
  spec: "sdp-intents@1.0",
  kind: "plan",
  payers: { fee: payer },
  options: { validForSeconds: 300 },
  intents: [
    {
      interface: "chewing.glass/token.transfer@^1",
      implementation: "chewing.glass/splToken.transfer@^1",
      inputs: { from: bunker.vault, to: bob, mint: USDC, amount: "1000000", memo: null },
    },
  ],
};

/// Plans `request` on `lane` with the bunker as its signer, and the owner signs the step's text. A
/// test changes what reaches the bunker by editing `progress`, as a lying service or caller could:
/// `edit` rewrites the call's text, `signer` signs in place of the owner, and `started` replays an
/// earlier answer. `envelope` signs the text in an off-chain message of that version, as a wallet
/// does for a Ledger.
async function sign({ request = transfer, lane = 0, edit = (call) => call, signer = ownerKey, started = null, envelope = null } = {}) {
  if (started === null) {
    started = await call(SERVICE, "/v1/intents", { ...request, wallet: { address: bunker.vault, type: "bunker", lane } });
    console.log(`  the plan's RPC calls: ${JSON.stringify(started.rpcCalls)}`);
  }

  const [step] = started.next.steps;
  const progress = structuredClone(started.progress);
  const text = progress.steps[step.name].attempt.value;
  text.call = edit(text.call);
  progress.signer = { bunker: signer.address };
  const signed = envelope === null
    ? { signature: await signer.signText(text.call.text), signedForm: { kind: "text" } }
    : await signer.signEnvelope(text.call.text, envelope);

  return { started, text: step.text, progress, signed };
}

/// The payer's wallet sends the transaction that carries the owner's signature of `text`.
async function deliver({ started, text, progress, signed }) {
  const answer = await call(SERVICE, "/v1/intents/continue", { progress, signatures: [signed.signature], signedForm: signed.signedForm });
  const [built] = answer.next.steps;
  const sent = await call(WALLET, "/send", { message: built.transaction.messageBytes, presigned: [] });

  return { started, text, sent };
}

async function send(options) {
  return deliver(await sign(options));
}

/// The bunker rejects a signature that does not match the text that the registry renders
/// (`BunkerError::WrongSignature`, 6002).
const WRONG_SIGNATURE = "0x1772";
/// The bunker refuses a text whose lane already moved past its nonce.
const STALE_NONCE = "0x1774";

console.log("the owner signs the text, and the payer sends it");
const bobBefore = await tokenAmount(rpc, bob, USDC);
const first = await send();
console.log(`  text: ${first.text}`);
console.log(`  landed: ${first.sent.signature}`);
expect((await tokenAmount(rpc, bob, USDC)) - bobBefore === 1_000_000n, "bob holds 1 USDC more");
expect((await tokenAmount(rpc, bunker.vault, USDC)) === 9_000_000n, "the vault holds 9 USDC");
const moved = await poll(() => call(SERVICE, `/v1/bunker/${owner}`), (read) => !first.text.includes(read.lanes[0].nonce), {
  attempts: 40,
  intervalMs: 250,
});
expect(moved !== undefined, "the text moves its lane");

console.log("the bunker refuses other text");
const other = await send({ edit: (call) => ({ ...call, text: call.text.replace("transfer 1 ", "transfer 2 ") }) }).then(
  () => "",
  (error) => error.message,
);
expect(other.includes(WRONG_SIGNATURE), "text that the registry did not render fails with WrongSignature");

console.log("the bunker refuses a replay");
const replayed = await send({ started: first.started, edit: (call) => ({ ...call, computeUnitLimit: call.computeUnitLimit + 1, instructions: call.instructions.slice(-1) }) }).then(
  () => "",
  (error) => error.message,
);
expect(replayed.includes(STALE_NONCE), "the first text, sent again, names a nonce that its lane left");
expect((await tokenAmount(rpc, bunker.vault, USDC)) === 9_000_000n, "the vault still holds 9 USDC");

console.log("the vault sends SOL, as a system account");
const solTransfer = {
  ...transfer,
  intents: [
    {
      interface: "chewing.glass/token.transfer@^1",
      implementation: "chewing.glass/system.token.transfer@^1",
      inputs: { from: bunker.vault, to: bob, mint: SYSTEM, amount: "100000000" },
    },
  ],
};
const bobLamports = (await rpc("getBalance", [bob])).value;
const sentSol = await send({ request: solTransfer });
console.log(`  text: ${sentSol.text}`);
expect((await rpc("getBalance", [bob])).value - bobLamports === 100_000_000, "bob holds 0.1 SOL more");

console.log("the bunker refuses another key's signature");
const intruded = await send({ signer: await textSigner() }).then(
  () => "",
  (error) => error.message,
);
expect(intruded.includes("the signature is not the owner's signature"), "the service rejects another key despite forged progress metadata");
expect((await tokenAmount(rpc, bunker.vault, USDC)) === 9_000_000n, "the vault still holds 9 USDC");

console.log("the owner's wallet signs the text in an off-chain message, as a wallet does for a Ledger");
for (const envelope of [0, 1]) {
  const bobBeforeEnvelope = await tokenAmount(rpc, bob, USDC);
  const enveloped = await send({ envelope });
  console.log(`  landed v${envelope}: ${enveloped.sent.signature}`);
  expect((await tokenAmount(rpc, bob, USDC)) - bobBeforeEnvelope === 1_000_000n, `the bunker runs a text that the owner signed in an off-chain message v${envelope}`);
}
const otherEnveloped = await send({ envelope: 0, edit: (call) => ({ ...call, text: call.text.replace("transfer 1 ", "transfer 2 ") }) }).then(
  () => "",
  (error) => error.message,
);
expect(otherEnveloped.includes(WRONG_SIGNATURE), "an off-chain message of other text fails with WrongSignature");

console.log("the vault labels USDC and bob by intent, and the next text prints the labels");
const waiting = await sign({ lane: 1 });
const lanesBeforeLabels = (await call(SERVICE, `/v1/bunker/${owner}`)).lanes;
const addLabels = {
  ...transfer,
  intents: [
    {
      interface: "chewing.glass/labels.add@^1",
      implementation: "chewing.glass/sdp.labels.add@^1",
      inputs: { owner: bunker.vault, addresses: [USDC, bob], labels: ["USDC", "Bob"], kinds: ["mint", "wallet"] },
    },
  ],
};
const labelsAdded = await send({ request: addLabels });
console.log(`  text: ${labelsAdded.text}`);
expect(labelsAdded.text.includes(`label ${USDC}, ${bob} as USDC, Bob of kinds mint, wallet`), "the text of labels.add shows each address in full");
const book = await bookOf(SERVICE, bunker.vault, 3);
expect(book.address === bunker.book && book.entries.length === 3, "the vault's book holds my vault from open and its 2 labels");

console.log("the label change moves every lane, so a text signed before it does not run");
const everyLaneMoved = await poll(
  () => call(SERVICE, `/v1/bunker/${owner}`),
  (read) => read.lanes.every((lane, index) => lane.nonce !== lanesBeforeLabels[index].nonce),
  { attempts: 40, intervalMs: 250 },
);
expect(everyLaneMoved !== undefined, "a change to the vault's book moves every lane");
const expired = await deliver(waiting).then(
  () => "",
  (error) => error.message,
);
expect(expired.includes(STALE_NONCE), "a text signed on lane 1 before the label change names a nonce that its lane left");

const bobBeforeLabels = await tokenAmount(rpc, bob, USDC);
const labeledSend = await send();
console.log(`  text: ${labeledSend.text}`);
expect(
  labeledSend.text.includes(`transfer 1 USDC from "my vault" to Bob\n\n`),
  "the owner's text names USDC and bob by the vault's own labels, and the bunker checks the same text",
);
expect((await tokenAmount(rpc, bob, USDC)) - bobBeforeLabels === 1_000_000n, "bob holds 1 USDC more");
