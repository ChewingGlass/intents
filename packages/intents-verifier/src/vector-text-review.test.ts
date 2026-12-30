import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Verifier, VerifyError } from "#/index";
import { parseVectorTextReview } from "#/responses";

const reviewed = {
  text: "transfer 1 SOL",
  display: "Transfer",
  guarantees: [[]],
  systemWallet: "system",
  feePayer: "payer",
  commitment: "reviewed",
  serviceChosen: { issuedAt: 1, expiresAt: 61, relayLamports: null },
  guardSteps: [{ digest: "digest", interfaceKey: "key" }],
};

test("a Vector text review answer parses only with every field", () => {
  assert.deepEqual(parseVectorTextReview({ reviewed }), { reviewed });
  assert.deepEqual(parseVectorTextReview({ fetch: ["wallet"] }), { fetch: ["wallet"] });
  assert.throws(
    () => parseVectorTextReview({ reviewed: { ...reviewed, serviceChosen: undefined } }),
    VerifyError
  );
  assert.throws(
    () => parseVectorTextReview({ reviewed: { ...reviewed, commitment: undefined } }),
    VerifyError
  );
  assert.throws(
    () => parseVectorTextReview({ reviewed: { ...reviewed, guardSteps: [{ digest: "digest" }] } }),
    VerifyError
  );
  assert.throws(
    () => parseVectorTextReview({ error: { code: "signingReview", message: "refused" } }),
    (error: unknown) => error instanceof VerifyError && error.code === "signingReview"
  );
});

test("the module refuses a Vector text without a prepared transaction", async () => {
  const verifier = await Verifier.load(
    await readFile(new URL("../wasm/verifier.wasm", import.meta.url))
  );
  const request = {
    cluster: "devnet",
    wallet: "11111111111111111111111111111111",
    signer: "11111111111111111111111111111111",
    plan: { payers: {}, intents: [] },
    relay: false,
    text: "transfer 1 SOL",
    message: "",
  };

  await assert.rejects(
    verifier.reviewVectorText(request, "http://127.0.0.1:1"),
    (error: unknown) => error instanceof VerifyError && error.code === "signingReview"
  );
});
