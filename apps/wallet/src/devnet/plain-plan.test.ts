import { describe, expect, it } from "vitest";

import { plainRequest } from "@/devnet/plain-plan";

describe("plainRequest", () => {
  it("drops the bunker and the relay, and makes the acting address pay its fee", () => {
    const intents = [{ interface: "chewing.glass/token.transfer@^1", inputs: {} }];
    const bunkerRequest = {
      wallet: { type: "bunker", address: "vault", lane: 0 },
      spec: "sdp-intents@1.0",
      kind: "plan",
      cluster: "devnet",
      execution: { type: "relay", relay: "local-kora" },
      intents,
    };

    expect(plainRequest(bunkerRequest)).toEqual({
      spec: "sdp-intents@1.0",
      kind: "plan",
      cluster: "devnet",
      payers: { fee: "vault" },
      intents,
    });
  });
});
