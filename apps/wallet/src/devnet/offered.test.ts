import { describe, expect, it, vi } from "vitest";

import { LISTING, STAKE, SWAP, TRANSFER } from "@/test/catalog";
import { blockedOffer, discover } from "./offered";

vi.mock("@/devnet/documents", async () => {
  const { LISTING } = await import("@/test/catalog");
  const shownOf = new Map(LISTING.interfaces.map((one) => [one.id, one.shown]));
  const interfaceOf = new Map(LISTING.implementations.map((one) => [one.id, one.interface]));

  return {
    registryListing: async () => LISTING,
    implementationDocument: async (id: string) => ({
      implements: `${interfaceOf.get(id)}@^${(shownOf.get(interfaceOf.get(id) ?? "") ?? "1").split(".")[0]}`,
    }),
    interfaceDocuments: async (references: string[]) =>
      references.map((reference) => ({
        id: reference.split("@")[0],
        version: "1.0.0",
        inputs: [],
        outputs: [],
        display: "Do it",
        postConditions: [],
      })),
  };
});
vi.mock("@/devnet/registry-labels", () => ({ readLabelList: async () => [] }));

const VAULT = "Vau1t11111111111111111111111111111111111111";
const allowing = (...allows: string[]) => ({ allows, denies: [] });

describe("what the command bar offers", () => {
  it("offers exactly what the governing scope permits", async () => {
    const offered = await discover(allowing(`interface:${SWAP}@^1`, "org:ore.com"), VAULT, []);

    expect([...offered.implementations.keys()].sort()).toEqual([SWAP, STAKE]);
  });

  it("offers a publisher's actions only once the scope allows it", async () => {
    const before = await discover(allowing("org:solana.org"), VAULT, []);
    const after = await discover(allowing("org:solana.org", "org:ore.com"), VAULT, []);

    expect(before.implementations.has(STAKE)).toBe(false);
    expect(after.implementations.has(STAKE)).toBe(true);
    expect(after.implementations.has(TRANSFER)).toBe(true);
  });

  it("names the publisher of each action that the scope lacks", async () => {
    const blocked = await blockedOffer(new Set([TRANSFER]), [], VAULT);

    expect(blocked.publishers.get(STAKE)).toEqual(["ore.com"]);
    expect(blocked.publishers.has(TRANSFER)).toBe(false);
    expect(LISTING.organizations.length).toBe(3);
    expect(blocked.denied.size).toBe(0);
  });

  it("does not offer an action that a deny names, and says that the scope blocks it", async () => {
    const scope = { allows: ["org:solana.org", "org:ore.com"], denies: [`interface:${STAKE}@^1`] };
    const offered = await discover(scope, VAULT, []);
    expect(offered.implementations.has(STAKE)).toBe(false);
    expect(offered.implementations.has(TRANSFER)).toBe(true);

    const blocked = await blockedOffer(
      new Set(offered.implementations.keys()),
      scope.denies,
      VAULT
    );
    expect([...blocked.denied]).toEqual([STAKE]);
  });
});
