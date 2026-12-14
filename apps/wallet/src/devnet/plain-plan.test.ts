import { describe, expect, it } from "vitest";

import { plainRequest } from "@/devnet/plain-plan";

describe("plainRequest", () => {
  it("drops the Vector account and the relay, and makes the acting address pay its fee", () => {
    const intents = [{ interface: "chewing.glass/token.transfer@^1", inputs: {} }];
    const prepared = {
      wallet: "vector",
      relay: true,
      plan: { spec: "sdp-intents@2", kind: "plan", intents },
    };

    expect(plainRequest(prepared, "vault")).toEqual({
      spec: "sdp-intents@2",
      kind: "plan",
      cluster: "devnet",
      payers: { fee: "vault" },
      intents,
    });
  });
});
