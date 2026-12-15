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

  it("puts the relay fee before the network, as the verifier renders it", () => {
    const nonce = new Uint8Array(32).fill(2);
    // biome-ignore lint/security/noSecrets: a public address.
    const recipient = "4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi";
    // biome-ignore lint/security/noSecrets: a public nonce.
    const suffix = "\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR";
    const paid = (lamports: bigint) => cancelText("devnet", nonce, null, { lamports, recipient });

    expect(paid(5_000n)).toBe(
      `cancel every unsent text\nRelay: 0.000005 SOL to ${recipient}${suffix}`
    );
    expect(paid(1_500_000_000n)).toContain("Relay: 1.5 SOL to");
    expect(paid(2_000_000_000n)).toContain("Relay: 2 SOL to");
  });
});
