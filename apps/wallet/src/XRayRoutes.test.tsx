// @vitest-environment jsdom

import type { Candidate } from "@sdp/intents-client/service";
import type { MatchesCall } from "@sdp/intents-command/fill/prepare";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { Routes } from "@/XRayRoutes";

const candidate = (id: string, more: Partial<Candidate>): Candidate => ({
  id,
  version: "2.0.0",
  recipe: "static",
  approved: true,
  deprecation: null,
  status: "doesNotApply",
  reason: null,
  inputs: null,
  ...more,
});

const ORCA = candidate("chewing.glass/orca.whirlpools.swap", { status: "applies" });

const MATCHED: MatchesCall = {
  interfaceId: "chewing.glass/token.swap",
  version: "2.1.0",
  body: { inputs: {}, payers: { fee: "fee" } },
  candidates: [
    ORCA,
    candidate("chewing.glass/pumpFun.curve.swap.buy", {
      reason: 'the check "{inputs.buy} is owned by Tokenz…" does not hold',
      failed: { input: "buy", message: "the token is not a pump.fun coin" },
    }),
    candidate("chewing.glass/raydium.swap", { approved: false, status: "applies" }),
  ],
  chosen: ORCA,
};

afterEach(cleanup);

describe("the X-ray's routes", () => {
  it("says which route the intent names and why each other one does not apply", () => {
    render(<Routes matched={MATCHED} />);

    expect(screen.getByText("Chosen")).toBeDefined();
    expect(screen.getByText("the token is not a pump.fun coin")).toBeDefined();
    expect(screen.getByText("The interface does not approve it")).toBeDefined();
  });
});
