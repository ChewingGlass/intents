// Owner rotation on the playground's surfnet. Ed25519 owner A opens a bunker, and the treasury
// pays. A rotates the bunker to Ed25519 owner B with a `bunker/owner.set` intent that the vault
// signs. B then rotates it to an ML-DSA-44 owner, whose texts Kora relays. Run it with
// `e2e/run-all.sh bunker-rotation.mjs`, or after `just playground-kora`:
//
//   node e2e/bunker-rotation.mjs [rpc]
//
// The rotation moves every lane, so a text that the old owner signed before it does not run. Each
// owner's key account lists the bunkers that the owner holds. The vault's history checks each text
// against the owner that the bunker had when the text ran.

import {
  LOCAL_WALLET,
  OWNER_ED25519,
  OWNER_ML_DSA_44,
  TOKEN_PROGRAM,
  USDC,
  base58,
  bunkerPlan,
  call,
  expect,
  fromBase58,
  landBunkerText,
  openBunkerWithLocalPayer,
  rpcClient,
  signBunkerText,
  sponsoredOwners,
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
const NOT_THE_OWNER = "the signature is not the owner's signature";
const rpc = rpcClient(RPC);

const { wallets } = await call(LOCAL_WALLET, "/wallets");
const payer = wallets.find((wallet) => wallet.name === "treasury").address;
const bob = wallets.find((wallet) => wallet.name === "bob").address;
const ownerA = await textSigner();
const ownerB = await textSigner();
const ownerC = (await sponsoredOwners()).mlDsa44;

const bunker = await openBunkerWithLocalPayer(SERVICE, ownerA);
const read = () => call(SERVICE, `/v1/bunkers/${bunker.bunker}`);
console.log(`bunker ${bunker.bunker}, vault ${bunker.vault}, owner A ${ownerA.address}`);
await rpc("surfnet_setAccount", [bunker.vault, { lamports: 1_000_000_000 }]);
await rpc("surfnet_setTokenAccount", [bunker.vault, USDC, { amount: 10_000_000, state: "initialized" }, TOKEN_PROGRAM]);

const transfer = (feePayer = payer) =>
  bunkerPlan(bunker.vault, [{
    interface: "chewing.glass/token.transfer@^1",
    implementation: "chewing.glass/splToken.transfer@^1",
    inputs: { from: bunker.vault, to: bob, mint: USDC, amount: "1000000", memo: null },
  }], { feePayer });

/// The `bunker/owner.set` intent that makes `owner` the bunker's owner.
const setOwner = (owner, feePayer = payer) => {
  const implementation = owner.kind === OWNER_ED25519 ? "ed25519" : "mlDsa44";

  return bunkerPlan(bunker.vault, [{
    interface: "bunker/owner.set@^1",
    implementation: `bunker/bunker.owner.set.${implementation}@^1`,
    inputs: { vault: bunker.vault, owner: owner.address },
  }], { feePayer });
};

/// Whether the service finds the bunker for `owner`. The service finds the bunkers that the key
/// account lists and that the owner still owns.
const serviceFinds = async (owner) =>
  (await call(SERVICE, `/v1/owners/${owner.address}/bunkers?kind=${owner.kind}`)).bunkers.some((owned) => owned.bunker === bunker.bunker);

/// The data of the key account of `owner`, or `null` before it exists.
async function keyAccount(owner) {
  const seeds = [Buffer.from("owner-key"), Buffer.from([owner.kind]), fromBase58(owner.address)];
  const address = base58(findProgramAddress(seeds, fromBase58(BUNKER_PROGRAM)));
  const { value } = await rpc("getAccountInfo", [address, { encoding: "base64" }]);

  return value === null ? null : Buffer.from(value.data[0], "base64");
}

/// Whether the key account of `owner` holds the bunker's address in its list.
const keyAccountLists = async (owner) => (await keyAccount(owner))?.includes(fromBase58(bunker.bunker)) ?? false;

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
expect(await serviceFinds(ownerA), "the service finds the bunker from A's key");
expect((await sends(ownerA)) === 1_000_000n, "A's text runs");

console.log("A signs a text and holds it, then rotates the bunker to B");
const held = await signBunkerText(SERVICE, transfer(), ownerA);
const heldAnswer = await call(SERVICE, "/v1/intents/continue", { progress: held.started.progress, signatures: [held.signature] });
const heldTransaction = heldAnswer.next.steps[0].transaction;
const lanesBefore = (await read()).lanes;
const rotation = await signBunkerText(SERVICE, setOwner(ownerB), ownerA);
console.log(`  text: ${rotation.text}`);
expect(rotation.text.includes(`set owner of bunker of "Vault 0" to Ed25519 key ${ownerB.address}`), "A's text names the new owner B");
await landBunkerText(SERVICE, rotation);
const rotated = await read();
expect(rotated.owner === ownerB.address && rotated.ownerKind === OWNER_ED25519, "the bunker names B as its Ed25519 owner");
expect(rotated.lanes.every((lane, index) => lane.nonce !== lanesBefore[index].nonce), "the rotation moves every lane");

console.log("the bunker refuses A's texts");
const stale = await refusal(call(LOCAL_WALLET, "/send", { message: heldTransaction.messageBytes, presigned: [] }));
expect(stale.includes(STALE_NONCE), "the text that A signed before the rotation names a nonce that its lane left");
const late = await refusal(sends(ownerA));
expect(late.includes(NOT_THE_OWNER), "the service refuses a new text that A signs");

console.log("B's texts run, and the key accounts follow the owner");
expect((await sends(ownerB)) === 1_000_000n, "B's text runs");
expect(!(await keyAccountLists(ownerA)), "the rotation takes the bunker out of A's key account");
expect(await keyAccountLists(ownerB), "the rotation writes the bunker into B's key account");
expect(!(await serviceFinds(ownerA)), "the service no longer finds the bunker from A's key");
const ofB = await call(SERVICE, `/v1/owners/${ownerB.address}/bunkers?kind=${OWNER_ED25519}`);
expect(
  ofB.bunkers.some((owned) => owned.bunker === bunker.bunker && owned.vault === bunker.vault && owned.createKey === bunker.createKey),
  "the service finds the bunker, its default vault and its create key from B's key",
);

console.log("B rotates the bunker to an ML-DSA-44 key, which registers its key account first");
// The ML-DSA-44 key is the same on each run, so only the first run on a playground registers it.
if ((await keyAccount(ownerC)) === null) {
  const unregistered = await refusal(signBunkerText(SERVICE, setOwner(ownerC), ownerB).then((signed) => landBunkerText(SERVICE, signed)));
  expect(unregistered !== "", `an ML-DSA-44 owner without its key account cannot take the bunker: ${unregistered.split("\n")[0]}`);
}

const registered = await call(SERVICE, "/v1/owner-keys", {
  ownerKind: OWNER_ML_DSA_44,
  owner: ownerC.address,
  publicKey: Buffer.from(ownerC.publicKey).toString("base64"),
});
expect(registered.owner === ownerC.address, "Kora registers the ML-DSA-44 key account");
const toMlDsa44 = await signBunkerText(SERVICE, setOwner(ownerC), ownerB);
expect(toMlDsa44.text.includes(`to ML-DSA-44 key ${ownerC.address}`), "B's text names the ML-DSA-44 owner");
await landBunkerText(SERVICE, toMlDsa44);
const postQuantum = await read();
expect(postQuantum.owner === ownerC.address && postQuantum.ownerKind === OWNER_ML_DSA_44, "the bunker names the ML-DSA-44 owner");
expect((await sends(ownerC, transfer(null))) === 1_000_000n, "the ML-DSA-44 owner's text runs through Kora");
expect(await serviceFinds(ownerC), "the service finds the bunker from the ML-DSA-44 key");
expect(!(await keyAccountLists(ownerB)) && !(await serviceFinds(ownerB)), "the rotation takes the bunker out of B's key account");
const fromB = await refusal(sends(ownerB));
expect(fromB.includes(NOT_THE_OWNER), "the service refuses a new text that B signs");

console.log("the ML-DSA-44 owner rotates the bunker back to A");
await landBunkerText(SERVICE, await signBunkerText(SERVICE, setOwner(ownerA, null), ownerC));
expect((await read()).owner === ownerA.address, "the bunker names A again");
expect(await keyAccountLists(ownerA) && (await serviceFinds(ownerA)), "A's key account lists the bunker again");
expect((await sends(ownerA)) === 1_000_000n, "A's new text runs");

console.log("the vault's history checks each text against the owner of its time");
const history = await call(SERVICE, `/v1/wallets/${bunker.vault}/history?limit=25`);
const intents = history.transactions.flatMap((entry) => entry.intents ?? []);
for (const intent of intents) console.log(`  ${intent.message?.split("\n")[0] ?? intent.error}: signed ${intent.signed}`);
const admin = intents.filter((intent) => intent.interface?.startsWith("bunker/"));
expect(admin.length === 3 && admin.every((intent) => intent.signed === true), "each rotation renders and verifies with the owner that signed it");
expect(intents.length === 7 && intents.every((intent) => intent.signed === true), "each text verifies with the owner of its time");
