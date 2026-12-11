// Owner rotation on the playground's surfnet, in two steps. Ed25519 owner A opens a bunker, and the
// treasury pays. A proposes Ed25519 owner B with a `bunker/owner.propose` intent, and B accepts with
// a transaction that it signs and pays. B proposes the ML-DSA-44 key C, which signs the accept text,
// and Kora sponsors that accept. C proposes A again, and A accepts. Run it with
// `e2e/run-all.sh bunker-rotation.mjs`, or after `just playground-kora`:
//
//   node e2e/bunker-rotation.mjs [rpc]
//
// A proposal lists nothing. Each accept moves every lane, so a text that the old owner signed before
// it does not run. The vault's history checks each text against the owner of its time.

import { createHash } from "node:crypto";
import {
  LOCAL_WALLET,
  OWNER_ED25519,
  OWNER_ML_DSA_44,
  SYSTEM,
  TOKEN_PROGRAM,
  USDC,
  allowPlaygroundIntents,
  base58,
  bunkerPlan,
  call,
  expect,
  fromBase58,
  landBunkerText,
  mlDsa44Signer,
  openBunkerWithLocalPayer,
  rpcClient,
  signBunkerText,
  textSigner,
  tokenAmount,
} from "./surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the tools' PDA derivation.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";

const RPC = process.argv[2] ?? "http://127.0.0.1:8899";
const SERVICE = "http://127.0.0.1:8787";
const BUNKER_PROGRAM = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";
/// The bunker refuses a text whose lane already moved past its nonce.
const STALE_NONCE = "0x1774";
/// The bunker's `NoOwnerProposal` (6026).
const NO_OWNER_PROPOSAL = "0x178a";
const NOT_THE_OWNER = "the signature is not the owner's signature";
const rpc = rpcClient(RPC);

const { wallets } = await call(LOCAL_WALLET, "/wallets");
const payer = wallets.find((wallet) => wallet.name === "treasury").address;
const bob = wallets.find((wallet) => wallet.name === "bob").address;
const ownerA = await textSigner();
const ownerB = await textSigner();
const ownerC = mlDsa44Signer();

const bunker = await openBunkerWithLocalPayer(SERVICE, ownerA);
const read = () => call(SERVICE, `/v1/bunkers/${bunker.bunker}`);
console.log(`bunker ${bunker.bunker}, vault ${bunker.vault}, owner A ${ownerA.address}`);
await rpc("surfnet_setAccount", [bunker.vault, { lamports: 1_000_000_000 }]);
await rpc("surfnet_setTokenAccount", [bunker.vault, USDC, { amount: 10_000_000, state: "initialized" }, TOKEN_PROGRAM]);
await allowPlaygroundIntents({ service: SERVICE, bunker, owner: ownerA, feePayer: payer });
for (const owner of [ownerA, ownerB]) await rpc("surfnet_setAccount", [owner.address, { lamports: 100_000_000 }]);

const transfer = (feePayer = payer) =>
  bunkerPlan(bunker.vault, [{
    interface: "chewing.glass/token.transfer@^1",
    implementation: "chewing.glass/splToken.transfer@^1",
    inputs: { from: bunker.vault, to: bob, mint: USDC, amount: "1000000", memo: null },
  }], { feePayer });

/// The proposal of `owner` as the bunker's owner, for one hour.
function proposalOf(owner) {
  return { owner: owner.address, kind: owner.kind, expiresAt: String(Math.floor(Date.now() / 1000) + 3_600) };
}

/// The `bunker/owner.propose` intent of `proposal`.
const propose = (proposal) =>
  bunkerPlan(bunker.vault, [{
    interface: "bunker/owner.propose@^1",
    implementation: "bunker/bunker.owner.propose@^1",
    inputs: { vault: bunker.vault, owner: proposal.owner, ownerKind: String(proposal.kind), expiresAt: proposal.expiresAt },
  }], { feePayer: payer });

/// Whether the service finds the bunker for `owner`. The service finds the bunkers that the key
/// account lists and that the owner still owns.
const serviceFinds = async (owner) =>
  (await call(SERVICE, `/v1/owners/${owner.address}/bunkers?kind=${owner.kind}`)).bunkers.some((owned) => owned.bunker === bunker.bunker);

const keyAccountAddress = (owner) =>
  base58(findProgramAddress([Buffer.from("owner-key"), Buffer.from([owner.kind]), fromBase58(owner.address)], fromBase58(BUNKER_PROGRAM)));

/// Whether the key account of `owner` holds the bunker's address in its list.
async function keyAccountLists(owner) {
  const { value } = await rpc("getAccountInfo", [keyAccountAddress(owner), { encoding: "base64" }]);

  return value !== null && Buffer.from(value.data[0], "base64").includes(fromBase58(bunker.bunker));
}

/// The Ed25519 key `owner` accepts `proposal` in a legacy transaction that it signs and pays. The
/// accept names the payer, the old and the new key account, and the new owner as a signer.
async function acceptAsEd25519(owner, previous, proposal) {
  const expiresAt = Buffer.alloc(8);
  expiresAt.writeBigUInt64LE(BigInt(proposal.expiresAt));
  const discriminator = createHash("sha256").update("global:accept_owner").digest().subarray(0, 8);
  const data = Buffer.concat([discriminator, fromBase58(owner.address), Buffer.from([OWNER_ED25519]), expiresAt, Buffer.from([0])]);
  // The payer, the three writable accounts, then the two programs, as a legacy message orders them.
  const keys = [owner.address, bunker.bunker, keyAccountAddress(previous), keyAccountAddress(owner), SYSTEM, BUNKER_PROGRAM];
  const accounts = [1, 0, 2, 3, 4, 0, 5];
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
  const message = Buffer.concat([
    Buffer.from([1, 0, 2, keys.length]),
    ...keys.map((key) => Buffer.from(fromBase58(key))),
    Buffer.from(fromBase58(value.blockhash)),
    Buffer.from([1, keys.indexOf(BUNKER_PROGRAM), accounts.length, ...accounts, data.length]),
    data,
  ]);
  const signed = Buffer.concat([Buffer.from([1]), await owner.sign(message), message]);
  const signature = await rpc("sendTransaction", [signed.toString("base64"), { encoding: "base64", preflightCommitment: "confirmed" }]);
  for (let waits = 0; waits < 60; waits += 1) {
    const { value: [status] } = await rpc("getSignatureStatuses", [[signature]]);
    if (status?.err) throw new Error(`the accept failed: ${JSON.stringify(status.err)}`);
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized") return signature;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }

  throw new Error("the accept did not confirm");
}

/// The ML-DSA-44 key `owner` signs the accept text that the service prepares, and Kora sponsors it.
async function acceptAsMlDsa44(owner, proposal) {
  const path = `/v1/wallets/${bunker.vault}/accept-owner`;
  const prepared = await call(SERVICE, path, { kind: "prepare", owner: owner.address, expiresAt: proposal.expiresAt });
  expect(prepared.text.startsWith(`accept ownership of bunker ${bunker.bunker}\n\nNetwork: `), "the accept text names the bunker");
  const signature = await owner.signText(prepared.text);

  return call(SERVICE, path, { kind: "submit", owner: owner.address, expiresAt: proposal.expiresAt, signature });
}

async function sends(signer, request = transfer()) {
  const before = await tokenAmount(rpc, bob, USDC);
  const signed = await signBunkerText(SERVICE, request, signer);
  await landBunkerText(SERVICE, signed);

  return (await tokenAmount(rpc, bob, USDC)) - before;
}

const refusal = (work) => work.then(() => "", (error) => error.message);

console.log("A owns the bunker that it opened");
expect(bunker.owner === ownerA.address && bunker.ownerKind === OWNER_ED25519, "the bunker names A as its Ed25519 owner");
expect(await keyAccountLists(ownerA), "open writes the bunker into A's key account");
expect((await sends(ownerA)) === 1_000_000n, "A's text runs");

console.log("A signs a text and holds it, then proposes B");
const held = await signBunkerText(SERVICE, transfer(), ownerA);
const heldAnswer = await call(SERVICE, "/v1/intents/continue", { progress: held.started.progress, signatures: [held.signature] });
const heldTransaction = heldAnswer.next.steps[0].transaction;
const toB = proposalOf(ownerB);
const proposal = await signBunkerText(SERVICE, propose(toB), ownerA);
console.log(`  text: ${proposal.text}`);
expect(proposal.text.includes(`propose key ${ownerB.address} of owner kind 0`), "A's text names the proposed owner B");
await landBunkerText(SERVICE, proposal);
expect((await read()).owner === ownerA.address && !(await keyAccountLists(ownerB)), "the proposal lists nothing under B");

console.log("B accepts with its own transaction");
const lanesBefore = (await read()).lanes;
const otherExpiry = await refusal(acceptAsEd25519(ownerB, ownerA, { ...toB, expiresAt: String(BigInt(toB.expiresAt) + 1n) }));
expect(otherExpiry.includes(NO_OWNER_PROPOSAL), `an accept of another expiry finds no proposal (${otherExpiry})`);
await acceptAsEd25519(ownerB, ownerA, toB);
const rotated = await read();
expect(rotated.owner === ownerB.address && rotated.ownerKind === OWNER_ED25519, "the bunker names B as its Ed25519 owner");
expect(rotated.lanes.every((lane, index) => lane.nonce !== lanesBefore[index].nonce), "the accept moves every lane");

console.log("the bunker refuses A's texts");
const stale = await refusal(call(LOCAL_WALLET, "/send", { message: heldTransaction.messageBytes, presigned: [] }));
expect(stale.includes(STALE_NONCE), "the text that A signed before the accept names a nonce that its lane left");
const late = await refusal(sends(ownerA));
expect(late.includes(NOT_THE_OWNER), "the service refuses a new text that A signs");

console.log("B's texts run, and the key accounts follow the owner");
expect((await sends(ownerB)) === 1_000_000n, "B's text runs");
expect(!(await keyAccountLists(ownerA)) && !(await serviceFinds(ownerA)), "the accept takes the bunker out of A's key account");
expect(await keyAccountLists(ownerB) && (await serviceFinds(ownerB)), "the accept writes the bunker into B's key account");

console.log("B proposes the ML-DSA-44 key C, which accepts through the relay");
await call(SERVICE, "/v1/owner-keys", { ownerKind: OWNER_ML_DSA_44, owner: ownerC.address, publicKey: Buffer.from(ownerC.publicKey).toString("base64") });
const toC = proposalOf(ownerC);
await landBunkerText(SERVICE, await signBunkerText(SERVICE, propose(toC), ownerB));
await acceptAsMlDsa44(ownerC, toC);
const toPostQuantum = await read();
expect(toPostQuantum.owner === ownerC.address && toPostQuantum.ownerKind === OWNER_ML_DSA_44, "the bunker names C as its ML-DSA-44 owner");
expect(await keyAccountLists(ownerC) && !(await keyAccountLists(ownerB)), "the bunker moves from B's key account to C's");

console.log("C proposes A again, and A accepts");
const back = proposalOf(ownerA);
await landBunkerText(SERVICE, await signBunkerText(SERVICE, propose(back), ownerC));
await acceptAsEd25519(ownerA, ownerC, back);
expect((await read()).owner === ownerA.address, "the bunker names A again");
expect(await keyAccountLists(ownerA) && (await serviceFinds(ownerA)), "A's key account lists the bunker again");
expect(!(await keyAccountLists(ownerC)) && !(await serviceFinds(ownerC)), "the accept takes the bunker out of C's key account");
expect((await sends(ownerA)) === 1_000_000n, "A's new text runs");

console.log("the vault's history checks each text against the owner of its time");
const history = await call(SERVICE, `/v1/wallets/${bunker.vault}/history?limit=25`);
const intents = history.transactions.flatMap((entry) => entry.intents ?? []);
for (const intent of intents) console.log(`  ${intent.message?.split("\n")[0] ?? intent.error}: signed ${intent.signed}`);
const proposals = intents.filter((intent) => intent.interface?.startsWith("bunker/owner.propose@"));
const grants = intents.filter((intent) => intent.interface?.startsWith("bunker/scope.widen@"));
expect(proposals.length === 3 && proposals.every((intent) => intent.signed === true), "each proposal renders and verifies with the owner that signed it");
expect(grants.length === 1 && grants.every((intent) => intent.signed === true), "history verifies the signed scope grant");
expect(intents.length === 7 && intents.every((intent) => intent.signed === true), "each text verifies with the owner of its time");
