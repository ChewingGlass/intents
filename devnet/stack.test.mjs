import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { koraArguments, pollUntil, relayKeys, serviceArguments, STACK } from "./stack.mjs";

test("Kora starts on the given port with the repository's configs", () => {
  assert.deepEqual(koraArguments("/repo", 18093), [
    "--config",
    "/repo/devnet/kora.toml",
    "rpc",
    "start",
    "--port",
    "18093",
    "--signers-config",
    "/repo/devnet/kora-signers.toml",
  ]);
});

test("the service sends through Kora and charges the relay fee in SOL", () => {
  assert.deepEqual(serviceArguments("127.0.0.1:8790", "http://127.0.0.1:18093"), [
    "--cluster",
    "devnet",
    "--listen",
    "127.0.0.1:8790",
    "--kora",
    "http://127.0.0.1:18093",
    "--relay-fee",
    "5000",
    "--relay-mint",
    "11111111111111111111111111111111",
    "--organization-profiles",
    "devnet/organization-profiles.json",
  ]);
  assert.equal(STACK.relayFee, "5000");
});

test("the relay keys come from the keypair file and the API key file", () => {
  const dir = mkdtempSync(join(tmpdir(), "stack-"));
  assert.throws(() => relayKeys(dir), /Make a devnet fee payer/);

  writeFileSync(join(dir, "fee-payer.json"), JSON.stringify([...new Array(32).fill(1), ...new Array(32).fill(0)]));
  assert.throws(() => relayKeys(dir), /api-key/);

  const keys = relayKeys(dir, { createApiKey: true });
  assert.equal(keys.apiKey, readFileSync(join(dir, "api-key"), "utf8").trim());
  assert.equal(keys.apiKey.length, 64);
  assert.equal(keys.payer, "11111111111111111111111111111111");
});

test("a poll ends when the check holds, fails, or the caller gives up", async () => {
  let asked = 0;
  assert.equal(await pollUntil(() => ++asked === 3, { timeoutMs: 1000, intervalMs: 1 }), true);
  assert.equal(await pollUntil(() => { throw new Error("down"); }, { timeoutMs: 20, intervalMs: 1 }), false);
  assert.equal(await pollUntil(() => false, { timeoutMs: 1000, intervalMs: 1, giveUp: () => true }), false);
});
