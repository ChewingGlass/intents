import assert from "node:assert/strict";
import { test } from "node:test";

// biome-ignore lint/style/noRestrictedImports: The standalone devnet checks share the base58 codec.
import { base58, fromBase58 } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone devnet checks share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
import { BUNKER_PROGRAM, BUNKER_V1, isBunker } from "./bunker-accounts.mjs";

test("accepts a Bunker with a pending owner proposal and checks reserved bytes", () => {
  const createKey = Buffer.alloc(32, 7);
  const address = base58(
    findProgramAddress([Buffer.from("bunker"), createKey], fromBase58(BUNKER_PROGRAM))
  );
  const data = Buffer.alloc(8 + 431 + 4);
  BUNKER_V1.copy(data);
  data[8 + 32] = 1;
  data.writeUInt32LE(300, 8 + 324);
  createKey.copy(data, 8 + 328);
  data.fill(42, 8 + 392, 8 + 424);

  assert.equal(isBunker(address, data), true);
  data[8 + 424] = 42;
  assert.equal(isBunker(address, data), false);
});
