import { describe, expect, it } from "vitest";

import { relayFee, rentCap, validMinutes } from "./text-lines";

const TEXT = `chewing.glass/orca.whirlpools.swap.fromSol@1.0.3

swap 0.001 SOL from "my vault" for at least 0.022297 of devUSDC

Relay: 0.000005 SOL to A3oZgzSpuCm6sKnGWpURQc8vLdxrWGmWRVg4S9cVhWPx
Network: Devnet
Nonce: 0-3RnrHq5hpk5axjbJHv67U1EfaMtSzxcVHcpYNuEtL3Mp
Valid: 2026-12-05 07:39:37 to 07:44:37 UTC`;

describe("text lines", () => {
  it("reads the relay's fee and the minutes that the text stays valid", () => {
    expect(relayFee(TEXT)).toBe("0.000005 SOL");
    expect(validMinutes(TEXT)).toBe(5);
  });

  it("reads a window that crosses midnight, and nothing from a text without the lines", () => {
    expect(validMinutes("Valid: 2026-12-04 23:58:20 to 2026-12-05 00:01:40 UTC")).toBe(3);
    expect(relayFee("transfer 1 SOL")).toBeNull();
    expect(validMinutes("transfer 1 SOL")).toBeNull();
    expect(rentCap("transfer 1 SOL")).toBeNull();
  });

  it("reads the rent cap whether the text names the vault by its label or its address", () => {
    expect(rentCap('Rent: up to 0.00203928 SOL from "my vault"\nNetwork: Devnet')).toBe(
      "0.00203928 SOL"
    );
    expect(rentCap(`Rent: up to 0.002 SOL from ${"A".repeat(44)}`)).toBe("0.002 SOL");
  });
});
