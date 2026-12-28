import { definition } from "@intents/command/test/definitions";
import { VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { SOL_MINT } from "@/tokens";
import { movementsOf, withPlannedMints } from "./movements";
import { netMovements } from "./plan-net";

// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
// biome-ignore lint/security/noSecrets: a public devnet address.
const SHARES = "EgnW7FZoiiRcZDEkRweBf3NPz3HkVDQ7TBLu4eiJ6s8a";

const FROM_SWAP = { intent: 0, output: "received" };

const swap = {
  guarantees: [],
  movements: movementsOf(
    definition("chewing.glass/token.swap"),
    { owner: VAULT, sell: SOL_MINT, buy: USDC, amount: { decimal: "0.001" }, minOut: "10158" },
    VAULT
  ),
};

const deposit = definition("chewing.glass/vault.deposit");
const depositAll = {
  guarantees: [],
  movements: withPlannedMints(
    movementsOf(
      deposit,
      { owner: VAULT, asset: USDC, amount: { from: FROM_SWAP }, minShares: "10056" },
      VAULT
    ),
    deposit,
    [{ output: "sharesMinted", mint: SHARES }]
  ),
};

const shown = (moved: ReturnType<typeof netMovements>) =>
  moved.map(({ step, movement }) => [step, movement.direction, movement.mint]);

describe("what a plan moves for the vault", () => {
  it("leaves out what a later step takes whole from an earlier one", () => {
    const chained = [
      [],
      [
        {
          input: "amount",
          from: FROM_SWAP,
          measurement: "increase" as const,
          spends: true,
          estimate: { amount: "10200", mint: USDC },
        },
      ],
    ];

    expect(shown(netMovements([swap, depositAll], chained))).toEqual([
      [0, "gives", SOL_MINT],
      [1, "gets", SHARES],
    ]);
  });

  it("keeps every movement of a step that reads a field of an earlier one", () => {
    const chained = [
      [],
      [
        {
          input: "amount",
          from: FROM_SWAP,
          measurement: "field" as const,
          spends: true,
          estimate: { amount: "10200", mint: USDC },
        },
      ],
    ];

    expect(shown(netMovements([swap, depositAll], chained))).toHaveLength(4);
  });

  it("keeps every movement of steps that read nothing from each other", () => {
    expect(shown(netMovements([swap, depositAll], [[], []]))).toEqual([
      [0, "gives", SOL_MINT],
      [0, "gets", USDC],
      [1, "gives", USDC],
      [1, "gets", SHARES],
    ]);
  });

  it("keeps the inflow of another mint than the chained input's", () => {
    const chained = [
      [],
      [
        {
          input: "amount",
          from: FROM_SWAP,
          measurement: "increase" as const,
          spends: true,
          estimate: { amount: "10200", mint: SHARES },
        },
      ],
    ];

    expect(shown(netMovements([swap, depositAll], chained))).toEqual([
      [0, "gives", SOL_MINT],
      [0, "gets", USDC],
      [1, "gets", SHARES],
    ]);
  });
});
