import { describe, expect, it } from "vitest";

import type { Scope } from "#/context";
import type { Multisig } from "#/model/wallet";
import { parse } from "#/parse";
import { sentUnits, vaultCommand } from "#/sends";
import { testContext } from "#/test/definitions";
import { BOB, SOL } from "#/test/wallet";
import { wordsOf } from "#/words";

const TEAM: Multisig = {
  name: "team",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  threshold: 2,
  holdings: [{ ...SOL, amount: 2, units: "2000000000" }],
  proposals: [],
};
const IN_TEAM: Scope = { kind: "multisig", name: "team" };

function proposal(text: string) {
  const context = testContext({ multisigs: [TEAM] }, IN_TEAM);
  return { parsed: parse(wordsOf(text), context), context };
}

describe("sentUnits", () => {
  it("counts the SOL that a proposal's transaction sends from the multisig's vault", () => {
    const { parsed, context } = proposal("propose transaction send 1.5 sol to bob");
    const command = vaultCommand(parsed);

    expect(command?.acting.address).toBe(TEAM.vault);
    expect(command === null ? null : sentUnits(command, context, SOL.mint)).toBe(1_500_000_000n);
  });

  it("counts all of the vault's SOL for an amount of all", () => {
    const { parsed, context } = proposal("propose transaction send 1 sol to bob");
    const command = vaultCommand(parsed);
    const all =
      command === null ? null : { ...command, values: { ...command.values, amount: "all" } };

    expect(all === null ? null : sentUnits(all, context, SOL.mint)).toBe(2_000_000_000n);
  });

  it("counts no SOL for a token send", () => {
    const { parsed, context } = proposal("propose transaction send 1 usdc to bob");
    const command = vaultCommand(parsed);

    expect(command?.values).toMatchObject({ amount: "1" });
    expect(command === null ? null : sentUnits(command, context, SOL.mint)).toBe(0n);
  });

  it("counts no SOL for the proposal itself, which the member's vault signs", () => {
    const { parsed, context } = proposal("propose transaction send 1 sol to bob");

    expect(sentUnits(parsed, context, SOL.mint)).toBe(0n);
  });

  it("finds no vault command outside a multisig", () => {
    const context = testContext();
    const parsed = parse(wordsOf("send 1 sol to bob"), context);

    expect(vaultCommand(parsed)).toBeNull();
    expect(sentUnits(parsed, context, SOL.mint)).toBe(1_000_000_000n);
  });
});
