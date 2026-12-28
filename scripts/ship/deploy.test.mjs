import assert from "node:assert/strict";
import { test } from "node:test";

import { checkGuardAccounts } from "./deploy.mjs";

const GUARD = { library: "scope_guard", address: "3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm" };

/// A door whose `getProgramAccounts` answers `held` accounts for each discriminator filter.
const doorWith = (held) => ({
  calls: [],
  async call(method, params) {
    this.calls.push({ method, params });
    return Array.from({ length: held }, () => ({}));
  },
});

test("a scope guard deploy stops while devnet holds guard accounts in the old layout", async () => {
  const door = doorWith(2);

  await assert.rejects(checkGuardAccounts(door, [{ program: GUARD }]), /2 ConfigV1 and 2 CounterV1/);
  assert.deepEqual(
    door.calls.map(({ method, params }) => [method, params[0]]),
    [
      ["getProgramAccounts", GUARD.address],
      ["getProgramAccounts", GUARD.address],
    ]
  );
});

test("a scope guard deploy goes on without old accounts, and another program asks nothing", async () => {
  await checkGuardAccounts(doorWith(0), [{ program: GUARD }]);

  const door = doorWith(5);
  await checkGuardAccounts(door, [{ program: { library: "registry", address: "Reg" } }]);
  assert.equal(door.calls.length, 0);
});
