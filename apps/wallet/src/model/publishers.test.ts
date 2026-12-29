import type { Restrictions } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { CATALOG, STAKE } from "@/test/catalog";
import { allowOptions } from "./allow-search";
import { publisherStatus, statusText } from "./publisher-status";
import { restrictionsSummary } from "./restrictions-summary";

const publisher = (name: string) => {
  const found = CATALOG.publishers.find((one) => one.name === name);
  if (found === undefined) throw new Error(`no publisher ${name}`);

  return found;
};

const allowing = (...allows: string[]) => ({ allows, denies: [] });

describe("a publisher's status", () => {
  it("is allowed in full, in part, after the wait, or not", () => {
    const ore = publisher("ore.com");

    expect(statusText(publisherStatus(ore, allowing("org:ore.com"), null))).toBe("Allowed");
    expect(statusText(publisherStatus(ore, allowing(`interface:${STAKE}@^1`), null))).toBe(
      "1 action allowed"
    );
    expect(publisherStatus(ore, allowing(), { added: ["org:ore.com"] })).toEqual({
      kind: "waiting",
    });
    expect(statusText(publisherStatus(ore, allowing("org:solana.org"), null))).toBe("Not allowed");
  });

  it("is not allowed in full when a deny cuts one of its actions", () => {
    const ore = publisher("ore.com");
    const scope = { allows: ["org:ore.com"], denies: [`interface:${STAKE}@^1`] };

    expect(statusText(publisherStatus(ore, scope, null))).toBe("Not allowed");
  });

  it("sums up only the restrictions that its providers state", () => {
    expect(restrictionsSummary(publisher("ore.com").providers)).toEqual([
      { text: "Some actions are not available in United States.", countedCountries: [] },
      { text: "Some need an identity check.", countedCountries: [] },
    ]);
    expect(restrictionsSummary(publisher("chewing.glass").providers)).toBeNull();
  });

  it("counts a long list of countries and keeps their names for the disclosure", () => {
    const [provider] = publisher("ore.com").providers;
    if (provider === undefined) throw new Error("no provider");
    const restrictions: Restrictions = {
      prohibited: ["BY", "CU", "KP", "IR"],
      qualifiedOnly: ["GB", "XX"],
      requiresKyc: false,
      requiresKyb: false,
      geographicallyRestricted: true,
      protocolScreens: null,
    };

    expect(restrictionsSummary([{ ...provider, restrictions }])).toEqual([
      {
        text: "Some actions are not available in 4 countries.",
        countedCountries: ["Belarus", "Cuba", "Iran", "North Korea"],
      },
      {
        text: "Some are only for qualified investors in United Kingdom and XX.",
        countedCountries: [],
      },
    ]);
  });
});

describe("the search of Allow more", () => {
  it("finds a publisher, an action and a provider by plain words, with the rule of each", () => {
    expect(allowOptions(CATALOG, allowing(), "ore").map((option) => option.rule)).toEqual([
      "org:ore.com",
      `interface:${STAKE}@^1`,
      "impl:ore.com/stakeProgram.delegate@1.2.0",
    ]);
    expect(
      allowOptions(CATALOG, allowing(), "orca").map((option) => [option.kind, option.title])
    ).toEqual([["provider", "Swap … for …, with Orca whirlpools"]]);
  });

  it("marks what the scope allows already", () => {
    const [swap] = allowOptions(CATALOG, allowing("org:chewing.glass"), "swap");
    expect(swap).toMatchObject({ kind: "action", allowed: true });

    const denied = { allows: ["org:chewing.glass"], denies: ["org:chewing.glass"] };
    const [blocked] = allowOptions(CATALOG, denied, "swap");
    expect(blocked).toMatchObject({ kind: "action", allowed: false });
  });
});
