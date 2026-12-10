// Legacy transactions for the devnet scripts: a message compiled from instructions, Ed25519
// signers from Solana CLI keypair files or new keys, and a send that waits for confirmation.

import { createPrivateKey, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync } from "node:fs";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58 } from "../e2e/surfnet.mjs";

const PKCS8_ED25519 = Buffer.from("302e020100300506032b657004220420", "hex");
// biome-ignore lint/security/noSecrets: The value is the compute budget program's public address.
const COMPUTE_BUDGET = "ComputeBudget111111111111111111111111111111";

function shortVec(length) {
  const bytes = [];
  for (let rest = length; ; rest >>= 7) {
    if (rest < 0x80) return Buffer.from([...bytes, rest]);
    bytes.push((rest & 0x7f) | 0x80);
  }
}

/// The signer of a Solana CLI keypair file: the 32-byte seed, then the public key.
export function keypairFile(path) {
  const bytes = Buffer.from(JSON.parse(readFileSync(path, "utf8")));
  const key = createPrivateKey({
    key: Buffer.concat([PKCS8_ED25519, bytes.subarray(0, 32)]),
    format: "der",
    type: "pkcs8",
  });

  return { address: base58(bytes.subarray(32, 64)), key };
}

/// A new Ed25519 signer, such as a create key that signs once and is then discarded.
export function newSigner() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const raw = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");

  return { address: base58(raw), key: privateKey };
}

export const meta = (address, { signer = false, writable = false } = {}) => ({
  address,
  signer,
  writable,
});

export function computeUnitLimit(units) {
  const data = Buffer.alloc(5);
  data[0] = 2;
  data.writeUInt32LE(units, 1);

  return { program: COMPUTE_BUDGET, accounts: [], data };
}

/// The keys of `instructions` in the order that a legacy message requires: the payer, the other
/// signers, the writable accounts, then the read-only ones. Each key takes the widest of its roles.
function orderedKeys(payer, instructions) {
  const roles = new Map([[payer, { signer: true, writable: true }]]);
  const note = ({ address, signer, writable }) => {
    const known = roles.get(address) ?? { signer: false, writable: false };
    roles.set(address, { signer: known.signer || signer, writable: known.writable || writable });
  };
  for (const instruction of instructions) {
    instruction.accounts.forEach(note);
    note(meta(instruction.program));
  }

  const rank = ({ signer, writable }) => (signer ? 0 : 2) + (writable ? 0 : 1);
  const keys = [...roles].sort(([a, x], [b, y]) =>
    a === payer ? -1 : b === payer ? 1 : rank(x) - rank(y)
  );

  return keys.map(([address, role]) => ({ address, ...role }));
}

function message(payer, instructions, blockhash) {
  const keys = orderedKeys(payer, instructions);
  const index = new Map(keys.map(({ address }, at) => [address, at]));
  const count = (test) => keys.filter(test).length;
  const header = [
    count((key) => key.signer),
    count((key) => key.signer && !key.writable),
    count((key) => !key.signer && !key.writable),
  ];
  const compiled = instructions.map(({ program, accounts, data }) =>
    Buffer.concat([
      Buffer.from([index.get(program)]),
      shortVec(accounts.length),
      Buffer.from(accounts.map(({ address }) => index.get(address))),
      shortVec(data.length),
      data,
    ])
  );

  return {
    signers: keys.filter((key) => key.signer).map((key) => key.address),
    bytes: Buffer.concat([
      Buffer.from(header),
      shortVec(keys.length),
      ...keys.map(({ address }) => fromBase58(address)),
      fromBase58(blockhash),
      shortVec(compiled.length),
      ...compiled,
    ]),
  };
}

/// The bytes of the signed transaction of `instructions` that `payer` pays. A blockhash has a fixed
/// length, so any blockhash gives the same size.
export function transactionSize(payer, instructions) {
  const compiled = message(payer, instructions, base58(Buffer.alloc(32)));
  const signatures = compiled.signers.length;

  return shortVec(signatures).length + signatures * 64 + compiled.bytes.length;
}

/// Signs `instructions` with `signers`, the first of which pays, sends them, and waits up to a
/// minute for confirmation.
export async function send(rpc, signers, instructions) {
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
  const compiled = message(signers[0].address, instructions, value.blockhash);
  const signatures = compiled.signers.map((address) => {
    const signer = signers.find((each) => each.address === address);
    if (signer === undefined) throw new Error(`no key signs for ${address}`);
    return sign(null, compiled.bytes, signer.key);
  });
  const transaction = Buffer.concat([shortVec(signatures.length), ...signatures, compiled.bytes]);
  const sent = await rpc("sendTransaction", [
    transaction.toString("base64"),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);

  for (let attempt = 0; attempt < 60; attempt += 1) {
    const [status] = (await rpc("getSignatureStatuses", [[sent]])).value;
    if (status?.err) throw new Error(`${sent} failed: ${JSON.stringify(status.err)}`);
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized")
      return sent;
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }

  throw new Error(`${sent} did not confirm within a minute`);
}
