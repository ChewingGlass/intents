// @vitest-environment jsdom

import { type Fit, routeBase } from "@sdp/intents-command/fill/fit";
import { parse } from "@sdp/intents-command/parse";
import { testContext } from "@sdp/intents-command/test/definitions";
import { wordsOf } from "@sdp/intents-command/words";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { RouteList } from "@/RouteList";

const FIT: Extract<Fit, { kind: "route" }> = {
  kind: "route",
  values: { pool: "Orca SOL/USDC" },
  bound: "minOut",
  rule: "Ranked by the guaranteed amount that you receive.",
  options: [
    {
      values: { pool: "Orca SOL/USDC" },
      quote: "0.101",
      quotedBy: "quoted by orca whirlpools, pool Orca SOL/USDC (75cF…HwpE), 1% slippage",
      implementation: "orca whirlpools to sol",
      tier: 1,
    },
    {
      values: { pool: "Orca SOL/devUSDC" },
      quote: "0.044",
      quotedBy: "quoted by orca whirlpools, pool Orca SOL/devUSDC (3KBZ…HvPt), 1% slippage",
      implementation: "orca whirlpools to sol",
      tier: 1,
    },
  ],
};

afterEach(cleanup);

describe("the route list", () => {
  it("states the rule, shows each quote and who quoted it, and writes the route that a click picks", () => {
    const context = testContext();
    const typed = parse(wordsOf("swap 1 usdc for sol"), context);
    const parsed = parse(wordsOf("swap 1 usdc for sol pool orca sol/usdc min out 0.101"), context);
    const onPlace = vi.fn();
    render(
      <RouteList
        route={{ base: routeBase(typed, FIT), fit: FIT }}
        parsed={parsed}
        context={context}
        onPlace={onPlace}
      />
    );

    expect(screen.getByText("Ranked by the guaranteed amount that you receive.")).toBeTruthy();
    const best = screen.getByRole("button", { name: /min out 0.101, quoted by orca whirlpools/ });
    expect(best.getAttribute("aria-current")).toBe("true");

    fireEvent.click(screen.getByRole("button", { name: /min out 0.044/ }));
    expect(onPlace.mock.calls[0]?.[0]?.text).toBe(
      "swap 1 usdc for sol min out 0.044 pool orca sol/devusdc"
    );
  });

  it("hides the routes once the command changes what they were quoted for", () => {
    const context = testContext();
    const typed = parse(wordsOf("swap 1 usdc for sol"), context);
    render(
      <RouteList
        route={{ base: routeBase(typed, FIT), fit: FIT }}
        parsed={parse(wordsOf("swap 2 usdc for sol"), context)}
        context={context}
        onPlace={vi.fn()}
      />
    );

    expect(screen.queryByRole("button")).toBeNull();
  });
});
