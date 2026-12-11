import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Verifier, VerifyError } from "#/index";
import {
  parseBunker,
  parseBunkerRelay,
  parseLanded,
  parseOwnedBunkers,
  parseOwnerMessages,
  parseOwnerSignatureStep,
  parseRpcResponse,
  parseStep,
} from "#/responses";
import { getMultipleAccounts } from "#/rpc";

test("the rebuilt module preserves its exports and the public verifier API", async () => {
  const bytes = await readFile(new URL("../wasm/verifier.wasm", import.meta.url));
  const module = await WebAssembly.compile(bytes);
  const exports = WebAssembly.Module.exports(module).map((entry) => entry.name);
  const required = [
    "memory",
    "input",
    "verify",
    "landed",
    "bunker",
    "owned_bunkers",
    "bunker_relay",
    "owner_review",
    "owner_messages",
    "signed_message",
    "owner_signature",
    "program_address",
    "registry_interface",
    "intent_amounts",
    "output",
  ];
  assert.ok(required.every((name) => exports.includes(name)));

  const verifier = await Verifier.load(bytes);
  const owner = "11111111111111111111111111111111";
  const addresses = verifier.bunker({ createKey: owner });
  assert.notEqual(addresses.bunker, addresses.vault);
  assert.equal(addresses.vaultIndex, 0);
  assert.deepEqual(verifier.bunker({ bunker: addresses.bunker }), addresses);
  const second = verifier.bunker({ bunker: addresses.bunker, vaultIndex: 1 });
  assert.notEqual(second.vault, addresses.vault);
  assert.ok(verifier.ownerMessages(owner).derivation.length > 0);
  await assert.rejects(
    verifier.registryInterfaces(["test/interface@^1"], [], "https://rpc.example"),
    (error: unknown) => error instanceof VerifyError && error.code === "registryInterface"
  );
  await assert.rejects(
    verifier.resolveIntentAmounts(
      { interface: "test/interface@^1", implementation: "test/implementation@1.0.0", inputs: {} },
      owner,
      "https://rpc.example"
    ),
    (error: unknown) => error instanceof VerifyError && error.code === "intentAmounts"
  );
});

test("typed responses accept valid values and preserve verifier errors", () => {
  const verified = { message: "transfer", intents: [], unverified: [0] };
  assert.deepEqual(parseStep({ verified }), { verified });
  assert.deepEqual(parseStep({ fetch: ["account"] }), { fetch: ["account"] });
  assert.deepEqual(parseLanded({ intents: [{ outputs: { amount: "1" }, absent: {} }] }), [
    { outputs: { amount: "1" }, absent: {} },
  ]);
  assert.deepEqual(parseBunker({ bunker: "bunker", vaultIndex: 2, vault: "vault" }), {
    bunker: "bunker",
    vaultIndex: 2,
    vault: "vault",
  });
  const owned = { bunker: "bunker", vaultIndex: 0, vault: "vault", createKey: "key" };
  assert.deepEqual(parseOwnedBunkers({ bunkers: [owned] }), { bunkers: [owned] });
  assert.deepEqual(parseOwnedBunkers({ fetch: ["key account"] }), { fetch: ["key account"] });
  assert.deepEqual(parseOwnerMessages({ derivation: "bytes" }), { derivation: "bytes" });
  assert.deepEqual(parseOwnerSignatureStep({ verified: { ownerKind: 1 } }), {
    check: { kind: "verified", ownerKind: 1 },
  });
  assert.deepEqual(parseOwnerSignatureStep({ fetch: ["bunker"] }), { fetch: ["bunker"] });
  assert.deepEqual(
    parseOwnerSignatureStep({ error: { code: "unknownOwnerKind", message: "kind 9" } }),
    { check: { kind: "unknownOwnerKind", message: "kind 9" } }
  );
  assert.throws(
    () => parseStep({ error: { code: "doesNotVerify", message: "refused" } }),
    (error: unknown) => error instanceof VerifyError && error.code === "doesNotVerify"
  );

  assert.throws(() => parseStep({ verified: { ...verified, unverified: [-1] } }), VerifyError);
  assert.throws(
    () => parseStep({ verified: { ...verified, intents: [{ verify: 0 }] } }),
    VerifyError
  );
  assert.throws(() => parseLanded({ intents: [{ outputs: [], absent: {} }] }), VerifyError);
  assert.throws(() => parseBunker({ bunker: "bunker", vault: 1 }), VerifyError);
  assert.throws(
    () => parseBunker({ bunker: "bunker", vaultIndex: 256, vault: "vault" }),
    VerifyError
  );
  assert.throws(() => parseOwnedBunkers({ bunkers: [{ ...owned, createKey: 1 }] }), VerifyError);
  assert.throws(() => parseOwnerMessages({ derivation: "bytes", spend: false }), VerifyError);
  assert.throws(() => parseOwnerSignatureStep({ verified: true }), VerifyError);
  assert.throws(() => parseOwnerSignatureStep({ verified: { ownerKind: 256 } }), VerifyError);
});

test("a relay answer is an execute or a lone open", () => {
  const addresses = { bunker: "bunker", vaultIndex: 0, vault: "vault", feePayer: "payer" };
  const open = {
    ...addresses,
    kind: "open",
    openOwner: "owner",
    openCreateKey: "key",
    coSigners: ["key"],
    signature: "signature",
  };
  const execute = {
    ...addresses,
    kind: "execute",
    openOwner: null,
    openCreateKey: null,
    coSigners: [],
    signature: "signature",
    signatureBuffer: null,
    commitment: "commitment",
  };

  assert.deepEqual(parseBunkerRelay({ relay: open }), { relay: open });
  assert.deepEqual(parseBunkerRelay({ relay: execute }), { relay: execute });
  assert.deepEqual(parseBunkerRelay({ relay: null }), { relay: null });
  assert.throws(() => parseBunkerRelay({ relay: { ...open, signature: null } }), VerifyError);
  assert.throws(() => parseBunkerRelay({ relay: { ...execute, commitment: null } }), VerifyError);
  assert.throws(() => parseBunkerRelay({ relay: { ...execute, kind: "cancel" } }), VerifyError);
});

test("RPC parsing refuses malformed account data", () => {
  const account = { owner: "owner", lamports: 1, data: ["AA==", "base64"] };
  assert.deepEqual(parseRpcResponse({ result: { value: [account, null] } }, 200), {
    kind: "accounts",
    accounts: [account, null],
  });

  assert.throws(
    () => parseRpcResponse({ result: { value: [{ ...account, lamports: "1" }] } }, 200),
    VerifyError
  );
  assert.throws(
    () => parseRpcResponse({ result: { value: [{ ...account, lamports: 2 ** 53 }] } }, 200),
    VerifyError
  );
  assert.throws(
    () => parseRpcResponse({ result: { value: [{ ...account, data: ["AA==", "base58"] }] } }, 200),
    VerifyError
  );
  assert.throws(() => parseRpcResponse({ result: { value: [{}] } }, 200), VerifyError);
});

test("RPC batches preserve the account order across the 100-address limit", async () => {
  const originalFetch = globalThis.fetch;
  const batches: string[][] = [];
  globalThis.fetch = async (_input, init) => {
    assert.equal(typeof init?.body, "string");
    const body: unknown = JSON.parse(String(init?.body));
    assert.ok(typeof body === "object" && body !== null && "params" in body);
    assert.ok(Array.isArray(body.params) && Array.isArray(body.params[0]));
    const addresses: string[] = body.params[0].map((entry: unknown) => {
      assert.equal(typeof entry, "string");

      return String(entry);
    });
    batches.push(addresses);

    return Response.json({
      result: {
        value: addresses.map((owner) => ({ owner, lamports: 1, data: ["AA==", "base64"] })),
      },
    });
  };

  try {
    const addresses = Array.from({ length: 101 }, (_, index) => `account-${index}`);
    const accounts = await getMultipleAccounts("http://rpc.invalid", addresses);
    assert.deepEqual(
      batches.map((batch) => batch.length),
      [100, 1]
    );
    assert.deepEqual(
      accounts.map((account) => account?.owner),
      addresses
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});
