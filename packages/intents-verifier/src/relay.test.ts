import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Verifier, VerifyError } from "#/index";
import { parseVectorRelay } from "#/responses";

const relay = {
  feePayer: "payer",
  coSigners: ["mint"],
  signature: "owner",
  signatureBuffer: null,
  commitment: "reviewed",
};

test("a Vector relay answer parses only with every field", () => {
  assert.deepEqual(parseVectorRelay({ relay }), { relay });
  assert.deepEqual(parseVectorRelay({ fetch: ["table"] }), { fetch: ["table"] });
  assert.deepEqual(parseVectorRelay({ relay: { ...relay, signatureBuffer: "buffer" } }), {
    relay: { ...relay, signatureBuffer: "buffer" },
  });
  assert.throws(() => parseVectorRelay({ relay: { ...relay, commitment: null } }), VerifyError);
  assert.throws(
    () => parseVectorRelay({ relay: { ...relay, signatureBuffer: undefined } }),
    VerifyError
  );
  assert.throws(
    () => parseVectorRelay({ error: { code: "vectorRelay", message: "refused" } }),
    (error: unknown) => error instanceof VerifyError && error.code === "vectorRelay"
  );
});

/// A legacy message of one instruction with two accounts and `data`, which the fee payer signs.
function message(data: Uint8Array): Uint8Array {
  const keys = [new Uint8Array(32).fill(1), new Uint8Array(32).fill(2), new Uint8Array(32).fill(3)];
  const instruction = [2, 2, 0, 1, data.length, ...data];

  return Uint8Array.from([
    1,
    0,
    2,
    3,
    ...keys.flatMap((key) => [...key]),
    ...new Uint8Array(32),
    1,
    ...instruction,
  ]);
}

test("a generated key's transaction is refused without the approved commitment or signature", async () => {
  const verifier = await Verifier.load(
    await readFile(new URL("../wasm/verifier.wasm", import.meta.url))
  );
  const refused = (error: unknown) => error instanceof VerifyError && error.code === "vectorRelay";
  const signed = message(new Uint8Array(65).fill(4));

  await assert.rejects(
    verifier.approveVectorRelay(signed, "http://127.0.0.1:1", {
      cluster: "localnet",
      wallet: "11111111111111111111111111111111",
      commitment: "other",
      signature: "",
    }),
    refused
  );
  await assert.rejects(
    verifier.approveVectorRelay(message(new Uint8Array(1)), "http://127.0.0.1:1", {
      cluster: "localnet",
      wallet: "11111111111111111111111111111111",
      commitment: "other",
      signature: "",
    }),
    refused
  );
});
