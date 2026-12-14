import { describe, expect, it } from "vitest";

import { cancelText } from "@/devnet/cancel";

describe("cancelText", () => {
  it("renders the verifier's cancel text for the main nonce and for one lane", () => {
    const nonce = new Uint8Array(32).fill(2);
    // biome-ignore lint/security/noSecrets: a public address.
    const lane = "4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi";
    // biome-ignore lint/security/noSecrets: a public nonce.
    const suffix = "\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR";

    expect(cancelText("devnet", nonce)).toBe(`cancel every unsent text${suffix}`);
    expect(cancelText("devnet", nonce, lane)).toBe(
      `cancel every unsent text in lane ${lane}${suffix}`
    );
  });
});
