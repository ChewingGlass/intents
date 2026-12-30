import type { Registry } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { actionNoun, type CatalogAction, catalogOf } from "@/model/publisher-catalog";

describe("actionNoun", () => {
  it.each([
    ["Send … to …", "send"],
    ["Swap … for …", "swap"],
    ["Label … as …", "label"],
  ])("writes %s as %s", (title, noun) => {
    const action = { title, family: "Other" } as CatalogAction;

    expect(actionNoun(action)).toBe(noun);
  });
});

describe("catalogOf", () => {
  const entry = (version: string, removed = false) => ({
    version,
    publishSlot: "1",
    approved: true,
    removed,
    tier: 0,
  });
  const index = { address: "a", updateAuthority: "a", deprecation: null, paused: false };
  const listing: Registry = {
    config: null,
    scopeDefaults: null,
    organizations: [],
    circuits: [],
    interfaces: [
      {
        ...index,
        id: "solana.org/token.transfer",
        organization: "solana.org",
        name: "token.transfer",
        head: "2.1.0",
        shown: "2.1.0",
        versions: [entry("0.9.0", true), entry("1.0.0"), entry("2.1.0"), entry("3.0.0")],
        approveNewVersions: false,
        approveAuthority: "a",
      },
    ],
    implementations: [
      {
        ...index,
        id: "solana.org/system.token.transfer",
        organization: "solana.org",
        name: "system.token.transfer",
        head: "1.0.0",
        shown: "1.0.0",
        versions: [entry("1.0.0")],
        interface: "solana.org/token.transfer",
        approved: true,
        programName: "system",
        restrictions: "notStated",
      },
    ],
  };

  it("lists each major that a kept version has, the head's first", () => {
    const documents = { interfaces: new Map(), implementations: new Map() };

    expect(catalogOf(listing, documents).actions.map((action) => action.majors)).toEqual([
      [2, 3, 1],
    ]);
  });
});
