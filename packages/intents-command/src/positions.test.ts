import { ServiceError } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import type { AnsweredRead } from "#/fill/read-batch";
import { heldPosition, positionReads, probePositions } from "#/positions";
import { testContext } from "#/test/definitions";

const POSITION = "PosiTion1111111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a test address.
const USDC = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
const SOL = "11111111111111111111111111111111";

const [liquidity] = positionReads(testContext().offered);

const amount = (uiAmountString: string) => ({ amount: "0", uiAmountString });

describe("positionReads", () => {
  it("finds the read that takes a held mint and names it as the position", () => {
    expect(liquidity?.definition.id).toBe("chewing.glass/liquidity.position");
    expect(liquidity).toMatchObject({ input: "position", labelKind: "liquidity.position" });
  });
});

describe("probePositions", () => {
  it("reads every probe, and tells a mint that no read applies to from a failed read", async () => {
    if (liquidity === undefined) throw new Error("no position read");
    const sent: string[] = [];
    const read = (batched: { inputs: Record<string, unknown> }): Promise<AnsweredRead> => {
      const mint = String(batched.inputs.position);
      sent.push(mint);
      if (mint === POSITION) {
        const answer = { implementation: "chewing.glass/orca.whirlpools.liquidity.position@1.0.0" };
        return Promise.resolve({ ...answer, outputs: {} } as AnsweredRead);
      }

      const code = mint === USDC ? "noImplementation" : "rpc";
      return Promise.reject(new ServiceError(400, code, "", null));
    };

    const probed = await probePositions(
      [POSITION, USDC, SOL].map((mint) => ({ read: liquidity, mint })),
      { read }
    );

    expect(sent).toEqual([POSITION, USDC, SOL]);
    expect(probed.map((entry) => entry.kind)).toEqual(["position", "none", "failed"]);
  });
});

describe("heldPosition", () => {
  it("says each amount with its mint's symbol and each flag, and skips the mints", () => {
    if (liquidity === undefined) throw new Error("no position read");
    const outputs = {
      amountA: amount("0.5"),
      amountB: amount("12"),
      lowerPrice: amount("60"),
      upperPrice: amount("80"),
      inRange: true,
      tokenA: SOL,
      tokenB: USDC,
      token: POSITION,
      feesA: amount("0"),
      feesB: amount("0.01"),
    };
    const symbols: Record<string, string> = { [SOL]: "SOL", [USDC]: "devUSDC" };

    const held = heldPosition(liquidity, POSITION, outputs, (mint) => symbols[mint] ?? mint);

    expect(held).toEqual({
      mint: POSITION,
      labelKind: "liquidity.position",
      label: "Liquidity position",
      detail:
        "Amount a 0.5 SOL · Amount b 12 devUSDC · Lower price 60 devUSDC · Upper price 80 devUSDC · In range yes · Fees a 0 SOL · Fees b 0.01 devUSDC",
    });
  });
});
