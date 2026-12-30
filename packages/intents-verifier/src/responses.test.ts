import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Verifier, VerifyError } from "#/index";
import { parseLanded, parseRpcResponse, parseSignedVectorText, parseStep } from "#/responses";
import { getMultipleAccounts } from "#/rpc";

test("the module reads the raw text and an off-chain message of it, and refuses other bytes", async () => {
  const verifier = await Verifier.load(
    await readFile(new URL("../wasm/verifier.wasm", import.meta.url))
  );
  const owner = "11111111111111111111111111111112";
  const key = [0, ...new Array<number>(30).fill(0), 1];
  const text = "send 1 SOL";
  const encoded = new TextEncoder().encode(text);
  const wire = [1, 1, ...key];
  const enveloped = Uint8Array.from([
    0xff,
    ...new TextEncoder().encode("solana offchain"),
    ...wire,
    ...encoded,
  ]);

  assert.deepEqual(verifier.vectorSignedMessage(owner, text, encoded), {
    signedForm: { kind: "text" },
    hardwareReadable: true,
  });
  assert.deepEqual(verifier.vectorSignedMessage(owner, text, enveloped).signedForm, {
    kind: "offchainV1",
    signers: [owner],
  });
  assert.throws(
    () => verifier.vectorSignedMessage(owner, "send 2 SOL", enveloped),
    (error: unknown) => error instanceof VerifyError && error.code === "signedMessage"
  );
});

test("a signed form answer parses only with a known form", () => {
  assert.deepEqual(
    parseSignedVectorText({
      signedForm: { kind: "offchainV1", signers: ["a"] },
      hardwareReadable: false,
    }),
    { signedForm: { kind: "offchainV1", signers: ["a"] }, hardwareReadable: false }
  );
  assert.throws(
    () => parseSignedVectorText({ signedForm: { kind: "offchainV2" }, hardwareReadable: true }),
    (error: unknown) => error instanceof VerifyError && error.code === "badOutput"
  );
});

test("the rebuilt module preserves its exports and the public verifier API", async () => {
  const bytes = await readFile(new URL("../wasm/verifier.wasm", import.meta.url));
  const module = await WebAssembly.compile(bytes);
  const exports = WebAssembly.Module.exports(module).map((entry) => entry.name);
  const required = [
    "memory",
    "input",
    "verify",
    "landed",
    "signing_review",
    "program_address",
    "registry_interface",
    "intent_amounts",
    "guard_steps",
    "interface_key",
    "stated_action",
    "vector_signed_message",
    "vector_wallet",
    "output",
  ];
  assert.ok(required.every((name) => exports.includes(name)));

  const verifier = await Verifier.load(bytes);
  const owner = "11111111111111111111111111111111";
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
  await assert.rejects(
    verifier.guardSteps(
      {
        intents: [
          {
            interface: "test/interface@^1",
            implementation: "test/implementation@1.0.0",
            inputs: {},
          },
        ],
        feePayer: owner,
        rentPayer: owner,
      },
      "https://rpc.example"
    ),
    (error: unknown) => error instanceof VerifyError && error.code === "guardSteps"
  );
  assert.throws(
    () => verifier.interfaceKey("token.transfer"),
    (error: unknown) => error instanceof VerifyError && error.code === "interfaceKey"
  );
  assert.match(
    verifier.interfaceKey("solana.org/token.transfer@^1"),
    /^[1-9A-HJ-NP-Za-km-z]{32,44}$/
  );
});

test("typed responses accept valid values and preserve verifier errors", () => {
  const verified = { message: "transfer", intents: [], unverified: [0] };
  assert.deepEqual(parseStep({ verified }), { verified });
  assert.deepEqual(parseStep({ fetch: ["account"] }), { fetch: ["account"] });
  assert.deepEqual(parseLanded({ intents: [{ outputs: { amount: "1" }, absent: {} }] }), [
    { outputs: { amount: "1" }, absent: {} },
  ]);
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
