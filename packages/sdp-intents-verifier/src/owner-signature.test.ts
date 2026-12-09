import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Verifier, VerifyError } from "#/index";

const TEXT = "send 1 USDC to bob\nNonce: 0-abc";
const DOMAIN = new Uint8Array(32).fill(3);
const OWNER_ED25519 = 0;
const OWNER_ML_DSA_44 = 1;
// biome-ignore lint/security/noSecrets: the base58 alphabet.
const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

function base58(bytes: Uint8Array): string {
  const value = bytes.reduce((total, byte) => total * 256n + BigInt(byte), 0n);
  const digits = (rest: bigint): string =>
    rest === 0n ? "" : digits(rest / 58n) + ALPHABET.charAt(Number(rest % 58n));
  const zeros = bytes.findIndex((byte) => byte !== 0);

  return "1".repeat(zeros < 0 ? bytes.length : zeros) + digits(value);
}

/// The 32 bytes of a base58 address.
function fromBase58(text: string): Uint8Array {
  const value = [...text].reduce(
    (total, digit) => total * 58n + BigInt(ALPHABET.indexOf(digit)),
    0n
  );

  return Uint8Array.from({ length: 32 }, (_, index) =>
    Number((value >> BigInt(8 * (31 - index))) & 0xffn)
  );
}

function concat(parts: Uint8Array[]): Uint8Array {
  return Uint8Array.from(parts.flatMap((part) => [...part]));
}

const utf8 = (text: string) => new TextEncoder().encode(text);
const prefix = concat([Uint8Array.of(0xff), utf8("solana offchain")]);

/// A v0 message in `format`, built here byte for byte from the spec, not by the module.
function v0(signers: Uint8Array[], text: string, format = 1): Uint8Array {
  const content = utf8(text);

  return concat([
    prefix,
    Uint8Array.of(0),
    DOMAIN,
    Uint8Array.of(format, signers.length),
    ...signers,
    Uint8Array.of(content.length & 0xff, content.length >> 8),
    content,
  ]);
}

function v1(signers: Uint8Array[], text: string): Uint8Array {
  return concat([prefix, Uint8Array.of(1, signers.length), ...signers, utf8(text)]);
}

async function owner() {
  const keys = (await crypto.subtle.generateKey("Ed25519", true, [
    "sign",
    "verify",
  ])) as CryptoKeyPair;
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));
  const sign = async (message: Uint8Array) =>
    new Uint8Array(await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message)));

  return {
    address: base58(publicKey),
    publicKey,
    sign,
  };
}

const verifier = Verifier.load(await readFile(new URL("../wasm/verifier.wasm", import.meta.url)));
const RPC = "http://rpc.invalid";
// biome-ignore lint/security/noSecrets: the bunker program's address.
const BUNKER_PROGRAM = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";

/// The accounts that the stub RPC holds. Every other address holds no account.
const chain = new Map<string, { owner: string; data: Uint8Array }>();

globalThis.fetch = async (_input, init) => {
  const body: unknown = JSON.parse(String(init?.body));
  const params: unknown = typeof body === "object" && body !== null && Reflect.get(body, "params");
  const addresses: unknown = Array.isArray(params) ? params[0] : [];
  const value = (Array.isArray(addresses) ? addresses : []).map((address: unknown) => {
    const account = chain.get(String(address));

    return account === undefined
      ? null
      : {
          owner: account.owner,
          lamports: 1,
          data: [Buffer.from(account.data).toString("base64"), "base64"],
        };
  });

  return Response.json({ result: { value } });
};

async function sha256(bytes: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", Uint8Array.from(bytes)));
}

/// An open bunker of `owner` whose account records `kind`, as `BunkerV1` lays it out: version 1,
/// the default message age of 300 seconds, and a create key. It answers the bunker's address.
async function openBunker(
  owner: Uint8Array,
  kind: number,
  createKey = new Uint8Array(32).fill(kind + 1)
): Promise<string> {
  const data = new Uint8Array(443);
  data.set((await sha256(utf8("account:BunkerV1"))).subarray(0, 8));
  data.set(owner, 8);
  data[40] = 1;
  data[41] = kind;
  new DataView(data.buffer).setUint32(332, 300, true);
  data.set(createKey, 336);
  const { bunker } = (await verifier).bunker({ createKey: base58(createKey) });
  chain.set(bunker, { owner: BUNKER_PROGRAM, data });

  return bunker;
}

/// What the wallet returns when it signs `signedMessage` with `signer`'s key.
async function signedBy(signer: Awaited<ReturnType<typeof owner>>, signedMessage: Uint8Array) {
  return { signature: await signer.sign(signedMessage), signedMessage };
}

function refusal(message: string) {
  return (error: unknown) =>
    error instanceof VerifyError && error.code === "signedMessage" && error.message === message;
}

test("a signature of the raw text reads back as the text", async () => {
  const signer = await owner();
  const signed = await signedBy(signer, utf8(TEXT));
  const result = await (await verifier).ownerSignature(signer.address, TEXT, signed, RPC);

  assert.deepEqual(result.signedForm, { kind: "text" });
  assert.equal(result.hardwareReadable, true);
  assert.deepEqual(result.signature, signed.signature);
});

test("a v0 or v1 envelope of the text reads back its header", async () => {
  const signer = await owner();
  const other = new Uint8Array(32).fill(255);
  const [first, second] = [signer.publicKey, other];

  const v0Signed = await signedBy(signer, v0([other, signer.publicKey], TEXT));
  assert.deepEqual(
    (await (await verifier).ownerSignature(signer.address, TEXT, v0Signed, RPC)).signedForm,
    {
      kind: "offchainV0",
      applicationDomain: base58(DOMAIN),
      format: 1,
      signers: [base58(other), signer.address],
    }
  );

  const v1Signed = await signedBy(signer, v1([first, second], TEXT));
  assert.deepEqual(
    (await (await verifier).ownerSignature(signer.address, TEXT, v1Signed, RPC)).signedForm,
    {
      kind: "offchainV1",
      signers: [signer.address, base58(other)],
    }
  );
});

test("v0 format 0 holds ASCII and line feeds, as the Ledger app checks it", async () => {
  const signer = await owner();
  const module = await verifier;
  const signed = await signedBy(signer, v0([signer.publicKey], TEXT, 0));
  const read = await module.ownerSignature(signer.address, TEXT, signed, RPC);
  assert.equal(read.signedForm.kind === "offchainV0" && read.signedForm.format, 0);

  for (const text of ["tab\there", "carriage\rreturn", "caf\u00e9"]) {
    await assert.rejects(
      module.ownerSignature(
        signer.address,
        text,
        await signedBy(signer, v0([signer.publicKey], text, 0)),
        RPC
      ),
      refusal("an off-chain message v0 in format 0 (restricted ASCII) that its text does not fit")
    );
  }
});

test("a text beyond ASCII and line feeds is not hardware readable", async () => {
  const signer = await owner();
  const text = "send 1 café";
  const signed = await signedBy(signer, v0([signer.publicKey], text));

  assert.equal(
    (await (await verifier).ownerSignature(signer.address, text, signed, RPC)).hardwareReadable,
    false
  );
});

test("an envelope of another text, or one that does not name the owner, is refused", async () => {
  const signer = await owner();
  const module = await verifier;
  const other = new Uint8Array(32).fill(255);

  await assert.rejects(
    module.ownerSignature(
      signer.address,
      TEXT,
      await signedBy(signer, v0([signer.publicKey], "send 2")),
      RPC
    ),
    refusal("an off-chain message of another text")
  );
  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, await signedBy(signer, v1([other], TEXT)), RPC),
    refusal("an off-chain message that does not name the owner")
  );
});

test("a version, format or layout that the spec does not define is refused", async () => {
  const signer = await owner();
  const module = await verifier;
  const version2 = v1([signer.publicKey], TEXT);
  version2[16] = 2;
  const badLength = v0([signer.publicKey], TEXT);
  badLength[0x53] = (badLength[0x53] ?? 0) + 1;
  const sign = (message: Uint8Array) => signedBy(signer, message);

  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, await sign(version2), RPC),
    refusal("an off-chain message of version 2")
  );
  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, await sign(v0([signer.publicKey], TEXT, 3)), RPC),
    refusal("an off-chain message v0 in format 3")
  );
  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, await sign(badLength), RPC),
    refusal("an off-chain message whose length is not its text's")
  );
  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, await sign(utf8("other bytes")), RPC),
    refusal("bytes that are neither the text nor an off-chain message")
  );
});

test("a signature that does not verify over the signed bytes is refused", async () => {
  const signer = await owner();
  const signed = await signedBy(signer, utf8(TEXT));
  const swapped = { ...signed, signedMessage: v0([signer.publicKey], TEXT) };

  await assert.rejects(
    (await verifier).ownerSignature(signer.address, TEXT, swapped, RPC),
    refusal("a signature that does not verify over the bytes it signed")
  );
});

test("the module checks an Ed25519 signature with the scheme of its kind", async () => {
  const signer = await owner();
  const module = await verifier;
  const message = utf8(TEXT);
  const signature = await signer.sign(message);
  const check = (bytes: Uint8Array, signed: Uint8Array, bunker: string | null = null) =>
    module.checkOwnerSignature(signer.address, bytes, signed, RPC, bunker);

  assert.deepEqual(await check(message, signature), { kind: "verified", ownerKind: OWNER_ED25519 });
  assert.deepEqual(await check(utf8("send 2"), signature), {
    kind: "wrongOwnerSignature",
    message: "a signature that does not verify over the bytes it signed",
  });
  assert.equal((await check(message, signature.subarray(0, 63))).kind, "wrongOwnerSignature");

  const bunker = await openBunker(signer.publicKey, OWNER_ED25519);
  assert.deepEqual(await check(message, signature, bunker), {
    kind: "verified",
    ownerKind: OWNER_ED25519,
  });
});

test("the kind comes from the bunker account, and one the module does not check is refused", async () => {
  const signer = await owner();
  const module = await verifier;
  const signed = await signedBy(signer, utf8(TEXT));
  const unknown = await openBunker(signer.publicKey, 2);
  const check = (bunker: string) =>
    module.checkOwnerSignature(signer.address, signed.signedMessage, signed.signature, RPC, bunker);

  assert.deepEqual(await check(unknown), {
    kind: "unknownOwnerKind",
    message: "the bunker names an owner kind that the verifier does not check",
  });
  await assert.rejects(
    module.ownerSignature(signer.address, TEXT, signed, RPC, unknown),
    (error: unknown) => error instanceof VerifyError && error.code === "unknownOwnerKind"
  );

  const mlDsa = await openBunker(signer.publicKey, OWNER_ML_DSA_44);
  await assert.rejects(
    check(mlDsa),
    (error: unknown) => error instanceof VerifyError && error.code === "ownerAccount"
  );
});

const hex = (text: string) =>
  Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

/// An ML-DSA-44 key from a fixed seed and its signature of a text, made with the Rust `fips204`
/// crate. The owner is the SHA-256 of the key, as the bunker records it.
async function mlDsa44Owner() {
  const vector = JSON.parse(
    await readFile(new URL("./fixtures/ml-dsa-44-owner.json", import.meta.url), "utf8")
  ) as { text: string; owner: string; publicKey: string; signature: string };
  const publicKey = hex(vector.publicKey);
  const identity = await sha256(publicKey);
  const keyAccount = (await verifier).programAddress(BUNKER_PROGRAM, [
    utf8("owner-key"),
    Uint8Array.of(OWNER_ML_DSA_44),
    identity,
  ]);

  return {
    address: vector.owner,
    identity,
    keyAccount,
    publicKey,
    text: vector.text,
    signature: hex(vector.signature),
  };
}

/// The key account as `register_key` leaves it: the header, the key, then its prepared form, which
/// the module prepares again in memory.
function storeKey(
  signer: Awaited<ReturnType<typeof mlDsa44Owner>>,
  publicKey: Uint8Array,
  length = 21_864
) {
  const data = new Uint8Array(21_864);
  data.set([1, OWNER_ML_DSA_44]);
  data.set(publicKey, 8);
  chain.set(signer.keyAccount, { owner: BUNKER_PROGRAM, data: data.subarray(0, length) });
}

test("the module checks an ML-DSA-44 signature with the key that its key account holds", async () => {
  const signer = await mlDsa44Owner();
  const module = await verifier;
  const check = (bytes: Uint8Array, bunker: string | null = null) =>
    module.checkOwnerSignature(signer.address, bytes, signer.signature, RPC, bunker);
  storeKey(signer, signer.publicKey);

  assert.deepEqual(await check(utf8(signer.text)), {
    kind: "verified",
    ownerKind: OWNER_ML_DSA_44,
  });
  assert.deepEqual(await check(utf8("send 2")), {
    kind: "wrongOwnerSignature",
    message: "a signature that does not verify over the bytes it signed",
  });

  storeKey(signer, new Uint8Array(1312));
  assert.deepEqual(await check(utf8(signer.text)), {
    kind: "wrongOwnerSignature",
    message: "a stored key that is not the key of the identity",
  });

  const bunker = await openBunker(signer.identity, OWNER_ML_DSA_44);
  storeKey(signer, signer.publicKey, 10_240);
  await assert.rejects(
    check(utf8(signer.text), bunker),
    (error: unknown) => error instanceof VerifyError && error.code === "ownerAccount"
  );

  storeKey(signer, signer.publicKey);
  assert.deepEqual(await check(utf8(signer.text), bunker), {
    kind: "verified",
    ownerKind: OWNER_ML_DSA_44,
  });
});

test("an owner's bunkers are the listed bunkers that still name the owner", async () => {
  const [signer, other] = [await owner(), await owner()];
  const module = await verifier;
  const keys = [new Uint8Array(32).fill(7), new Uint8Array(32).fill(8)];
  const owned = await openBunker(signer.publicKey, OWNER_ED25519, keys[0]);
  const moved = await openBunker(other.publicKey, OWNER_ED25519, keys[1]);
  const keyAccount = module.programAddress(BUNKER_PROGRAM, [
    utf8("owner-key"),
    Uint8Array.of(OWNER_ED25519),
    signer.publicKey,
  ]);

  assert.deepEqual(await module.ownedBunkers(signer.address, OWNER_ED25519, RPC), []);

  const header = Uint8Array.of(1, OWNER_ED25519, 0, 0, 0, 0, 0, 0);
  chain.set(keyAccount, {
    owner: BUNKER_PROGRAM,
    data: concat([header, fromBase58(owned), fromBase58(moved)]),
  });

  const createKey = base58(keys[0] ?? new Uint8Array());
  assert.deepEqual(await module.ownedBunkers(signer.address, OWNER_ED25519, RPC), [
    { ...module.bunker({ createKey }), createKey },
  ]);
});
