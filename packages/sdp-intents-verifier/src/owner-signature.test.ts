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
    account: { kind: OWNER_ED25519, address: base58(publicKey), storedKey: null },
    publicKey,
    sign,
  };
}

const verifier = Verifier.load(await readFile(new URL("../wasm/verifier.wasm", import.meta.url)));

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
  const result = await (await verifier).ownerSignature(signer.account, TEXT, signed);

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
    (await (await verifier).ownerSignature(signer.account, TEXT, v0Signed)).signedForm,
    {
      kind: "offchainV0",
      applicationDomain: base58(DOMAIN),
      format: 1,
      signers: [base58(other), signer.account.address],
    }
  );

  const v1Signed = await signedBy(signer, v1([first, second], TEXT));
  assert.deepEqual(
    (await (await verifier).ownerSignature(signer.account, TEXT, v1Signed)).signedForm,
    {
      kind: "offchainV1",
      signers: [signer.account.address, base58(other)],
    }
  );
});

test("v0 format 0 holds ASCII and line feeds, as the Ledger app checks it", async () => {
  const signer = await owner();
  const module = await verifier;
  const signed = await signedBy(signer, v0([signer.publicKey], TEXT, 0));
  const read = await module.ownerSignature(signer.account, TEXT, signed);
  assert.equal(read.signedForm.kind === "offchainV0" && read.signedForm.format, 0);

  for (const text of ["tab\there", "carriage\rreturn", "caf\u00e9"]) {
    await assert.rejects(
      module.ownerSignature(
        signer.account,
        text,
        await signedBy(signer, v0([signer.publicKey], text, 0))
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
    (await (await verifier).ownerSignature(signer.account, text, signed)).hardwareReadable,
    false
  );
});

test("an envelope of another text, or one that does not name the owner, is refused", async () => {
  const signer = await owner();
  const module = await verifier;
  const other = new Uint8Array(32).fill(255);

  await assert.rejects(
    module.ownerSignature(
      signer.account,
      TEXT,
      await signedBy(signer, v0([signer.publicKey], "send 2"))
    ),
    refusal("an off-chain message of another text")
  );
  await assert.rejects(
    module.ownerSignature(signer.account, TEXT, await signedBy(signer, v1([other], TEXT))),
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
    module.ownerSignature(signer.account, TEXT, await sign(version2)),
    refusal("an off-chain message of version 2")
  );
  await assert.rejects(
    module.ownerSignature(signer.account, TEXT, await sign(v0([signer.publicKey], TEXT, 3))),
    refusal("an off-chain message v0 in format 3")
  );
  await assert.rejects(
    module.ownerSignature(signer.account, TEXT, await sign(badLength)),
    refusal("an off-chain message whose length is not its text's")
  );
  await assert.rejects(
    module.ownerSignature(signer.account, TEXT, await sign(utf8("other bytes"))),
    refusal("bytes that are neither the text nor an off-chain message")
  );
});

test("a signature that does not verify over the signed bytes is refused", async () => {
  const signer = await owner();
  const signed = await signedBy(signer, utf8(TEXT));
  const swapped = { ...signed, signedMessage: v0([signer.publicKey], TEXT) };

  await assert.rejects(
    (await verifier).ownerSignature(signer.account, TEXT, swapped),
    refusal("a signature that does not verify over the bytes it signed")
  );
});

test("the module checks an Ed25519 signature with the scheme of its kind", async () => {
  const signer = await owner();
  const module = await verifier;
  const message = utf8(TEXT);
  const signature = await signer.sign(message);

  assert.deepEqual(module.checkOwnerSignature(signer.account, message, signature), {
    kind: "verified",
  });
  assert.deepEqual(module.checkOwnerSignature(signer.account, utf8("send 2"), signature), {
    kind: "wrongOwnerSignature",
    message: "a signature that does not verify over the bytes it signed",
  });
  assert.equal(
    module.checkOwnerSignature(signer.account, message, signature.subarray(0, 63)).kind,
    "wrongOwnerSignature"
  );
});

test("a kind that the module does not check is refused with its own code", async () => {
  const signer = await owner();
  const module = await verifier;
  const unknown = { ...signer.account, kind: 2 };
  const signed = await signedBy(signer, utf8(TEXT));

  assert.deepEqual(module.checkOwnerSignature(unknown, signed.signedMessage, signed.signature), {
    kind: "unknownOwnerKind",
    message: "a signature of owner kind 2, which the verifier does not check",
  });
  await assert.rejects(
    module.ownerSignature(unknown, TEXT, signed),
    (error: unknown) => error instanceof VerifyError && error.code === "unknownOwnerKind"
  );
});

test("an Ed25519 owner with a stored key is refused", async () => {
  const signer = await owner();
  const module = await verifier;
  const stored = { ...signer.account, storedKey: { publicKey: new Uint8Array(1312) } };
  const signed = await signedBy(signer, utf8(TEXT));

  assert.throws(
    () => module.checkOwnerSignature(stored, signed.signedMessage, signed.signature),
    (error: unknown) => error instanceof VerifyError && error.code === "badInput"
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

  return {
    account: { kind: OWNER_ML_DSA_44, address: vector.owner, storedKey: { publicKey } },
    text: vector.text,
    signature: hex(vector.signature),
  };
}

test("the module checks an ML-DSA-44 signature with the key that the owner's hash names", async () => {
  const signer = await mlDsa44Owner();
  const module = await verifier;

  assert.deepEqual(
    module.checkOwnerSignature(signer.account, utf8(signer.text), signer.signature),
    {
      kind: "verified",
    }
  );
  assert.deepEqual(module.checkOwnerSignature(signer.account, utf8("send 2"), signer.signature), {
    kind: "wrongOwnerSignature",
    message: "a signature that does not verify over the bytes it signed",
  });
  const otherKey = { ...signer.account, storedKey: { publicKey: new Uint8Array(1312) } };
  assert.deepEqual(module.checkOwnerSignature(otherKey, utf8(signer.text), signer.signature), {
    kind: "wrongOwnerSignature",
    message: "a stored key that is not the key of the identity",
  });
  assert.throws(
    () =>
      module.checkOwnerSignature(
        { ...signer.account, storedKey: null },
        utf8(signer.text),
        signer.signature
      ),
    (error: unknown) => error instanceof VerifyError && error.code === "badInput"
  );
});
