// A bunker owner's private spends on the playground's surfnet, as the playground drives them. An
// Ed25519 key that signs text only stands in for the browser wallet, the browser's WASM prover
// (`just build-prover`) proves in this process, and a local wallet pays. Run it after
// `just playground`:
//
//   node e2e/bunker-private.mjs
//
// The owner registers, shields 5 USDC from alice, and sends 2 of it privately to bob. Treasury pays
// each fee. A relayer's key pays only the fee, so alice deposits and co-signs the shield with her
// keypair file, and the local wallet takes her signature as `presigned`.

import { readFileSync } from "node:fs";

import { USDC, base58, call, expect, keypairFileSigner, poll, textSigner } from "./surfnet.mjs";

const SERVICE = "http://127.0.0.1:8787";
const WALLET = "http://127.0.0.1:8794";
const PROVER = new URL("../../apps/intents-playground/public/prover/", import.meta.url).pathname;
const WALLETS = new URL("../target/playground/wallets/", import.meta.url).pathname;
const SHIELDED = 5_000_000n;
const SENT = 2_000_000n;

const fromBase64 = (text) => new Uint8Array(Buffer.from(text, "base64"));
const toBase64 = (bytes) => Buffer.from(bytes).toString("base64");

const xark = await import(`${PROVER}xark_wasm.js`);
await xark.default({ module_or_path: readFileSync(`${PROVER}xark_wasm_bg.wasm`) });

/// The page's proof: the circuit's files from the service, then xark-wasm, on one thread here.
async function prove(circuit, inputs) {
  const file = async (name) =>
    new Uint8Array(await (await fetch(`${SERVICE}/v1/bunker/private/circuits/${circuit}/${name}`)).arrayBuffer());
  const [build, provingKey] = [await file("circuit.xbc"), await file("pk.bin")];
  const schema = new TextDecoder().decode(await file("schema.json"));

  const started = performance.now();
  const bundle = xark.proveStreaming(build, provingKey, xark.encodeInputs(schema, JSON.stringify(inputs)), {});
  console.log(`  proved ${circuit} in ${((performance.now() - started) / 1000).toFixed(1)} s on one thread`);

  return xark.solanaProof(bundle.proof);
}

/// `coSigners` holds the signer of each key beside the fee payer that the message may need, by
/// address. Each co-signer's signature goes to the wallet as `presigned`.
async function send(callToSend, proof, feePayer, coSigners = new Map()) {
  const built = await call(SERVICE, "/v1/bunker/private/transaction", { call: callToSend, proof: toBase64(proof), feePayer });
  const { transaction } = built;
  const message = fromBase64(transaction.messageBytes);
  const presigned = await Promise.all(
    built.coSigners.map(async (address) => {
      const signer = coSigners.get(address);
      if (signer === undefined) throw new Error(`FAILED: the transaction needs a signature of ${address}`);

      return { address, signature: base58(await signer.sign(message)) };
    }),
  );

  // The wallet reads the relay's shape itself, so the caller lists nothing unverified.
  return (await call(WALLET, "/send", { message: transaction.messageBytes, presigned: [...transaction.presigned, ...presigned] })).signature;
}

const { address: owner, sign } = await textSigner();
const { wallets } = await call(WALLET, "/wallets");
const treasury = wallets.find((wallet) => wallet.name === "treasury").address;
const alice = wallets.find((wallet) => wallet.name === "alice").address;
const bob = wallets.find((wallet) => wallet.name === "bob").address;
const aliceSigner = await keypairFileSigner(`${WALLETS}alice.json`);
expect(aliceSigner.address === alice, "alice's keypair file is the wallet's alice");

console.log(`owner ${owner}`);
const info = await call(SERVICE, `/v1/bunker/private/${owner}`);
const derivation = base58(await sign(fromBase64(info.derivationMessage)));
const notesOf = () => call(SERVICE, "/v1/bunker/private/notes", { owner, derivation });

async function until(read, done, text) {
  const value = await poll(read, done, { attempts: 60, intervalMs: 1000 });

  if (value === undefined) throw new Error(`FAILED: ${text}`);

  return value;
}

const held = (notes) => notes.notes.reduce((total, note) => total + BigInt(note.amount), 0n);

console.log("register");
expect(!(await notesOf()).registered, "a new owner is not registered");
// The fee payer also pays the rent of the registration's record, which makes a proof register once.
const registration = await call(SERVICE, "/v1/bunker/private/register", { owner, derivation, feePayer: treasury });
await send(registration.call, await prove(registration.circuit, registration.inputs), treasury);
await until(notesOf, (notes) => notes.registered, "the owner's leaf is in the user tree");
console.log("  ok: the owner's leaf is in the user tree, and it hides the owner");

/// Prepares `action`, signs its text as the wallet does, proves, and sends.
async function spend(action) {
  const prepared = await call(SERVICE, "/v1/bunker/private/prepare", { owner, derivation, feePayer: treasury, action });
  console.log(`  the wallet shows: ${prepared.text}`);
  const signature = await sign(fromBase64(prepared.message));
  const reordered = [...signature.slice(0, 32), ...signature.slice(32).reverse()];
  const hex = `0x${reordered.map((byte) => byte.toString(16).padStart(2, "0")).join("")}`;

  const proof = await prove(prepared.circuit, { ...prepared.inputs, signature: hex });

  return send(prepared.call, proof, treasury, new Map([[alice, aliceSigner]]));
}

console.log(`shield ${SHIELDED} base units of USDC from alice`);
const refused = await call(SERVICE, "/v1/bunker/private/prepare", {
  owner,
  derivation,
  feePayer: treasury,
  action: { kind: "shield", mint: USDC, amount: SHIELDED.toString(), depositor: treasury },
}).then(() => null, (error) => error);
expect(refused?.message?.includes("`action.depositor` is the fee payer"), "a shield from the fee payer is refused");
await spend({ kind: "shield", mint: USDC, amount: SHIELDED.toString(), depositor: alice });
await until(notesOf, (notes) => held(notes) === SHIELDED, "the owner holds the shielded USDC privately");
console.log("  ok: the owner's note comes back from the chain alone");

const ringOf = async () => BigInt((await call(WALLET, "/ring")).wallets.find((wallet) => wallet.address === bob)?.tokens?.[USDC] ?? "0");
const bobBefore = await ringOf();
console.log(`send ${SENT} base units of USDC to bob privately`);
await spend({ kind: "transfer", mint: USDC, amount: SENT.toString(), recipient: bob });
await until(notesOf, (notes) => held(notes) === SHIELDED - SENT, "the owner keeps the change as a note");
await until(ringOf, (amount) => amount === bobBefore + SENT, "bob holds the transfer privately");
console.log("  ok: bob finds the note with his own keys, and the owner keeps the change");
