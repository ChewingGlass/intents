import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseStep } from "#/responses";
import { WasmModule } from "#/wasm";

const REVIEWER = "11111111111111111111111111111112";

test("the module reads a reviewer with no intents, and refuses a section after it", async () => {
  const module = await WasmModule.load(
    await readFile(new URL("../wasm/verifier.wasm", import.meta.url))
  );
  const code = (input: Uint8Array) => {
    try {
      parseStep(module.call(input, "verify"));
    } catch (error) {
      if (error instanceof VerifyError) return error.code;
      throw error;
    }

    return "verified";
  };
  // A message that does not parse fails after the input, so the code says which part failed.
  const input = encodeInput(Uint8Array.of(0xff), new Map(), [], [REVIEWER]);
  const twice = Uint8Array.from([...input, 1, 0, 0, 0, REVIEWER.length]);

  assert.equal(code(input), "badMessage");
  assert.equal(code(twice), "badInput");
});
