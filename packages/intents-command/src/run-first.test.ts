import { describe, expect, it } from "vitest";

import { testContext } from "#/test/definitions";
import { runFirstPlacement } from "./run-first";

const context = testContext();
// biome-ignore lint/security/noSecrets: a public stake pool address.
const JITO = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
const update = (pool: string) => ({
  interface: "solana.org/stake.liquid.update@^1",
  inputs: { pool },
  times: 1,
});

describe("runFirstPlacement", () => {
  it("writes the update of a labeled pool with its label", () => {
    expect(runFirstPlacement(update(JITO), context)?.text.trim()).toBe("update stake pool jito");
  });

  it("writes an address that no label names as the address", () => {
    const pool = "PooL111111111111111111111111111111111111111";

    expect(runFirstPlacement(update(pool), context)?.text.trim()).toBe(`update stake pool ${pool}`);
  });

  it("names no command for an action that the scope does not offer", () => {
    const unknown = { ...update(JITO), interface: "example.com/pool.crank@^1" };

    expect(runFirstPlacement(unknown, context)).toBeNull();
  });
});
