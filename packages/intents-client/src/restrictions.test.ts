import { describe, expect, it } from "vitest";

import { stricterRestrictions } from "./restrictions";
import type { StatedRestrictions } from "./service";

const planned: StatedRestrictions = {
  prohibited: ["CA", "US"],
  qualifiedOnly: ["GB"],
  requiresKyc: false,
  requiresKyb: null,
  geographicallyRestricted: true,
  protocolScreens: null,
  termsUrl: "https://example.com/terms",
  reviewedAt: "2026-11-30",
};

const nothingKnown: StatedRestrictions = {
  prohibited: [],
  qualifiedOnly: [],
  requiresKyc: null,
  requiresKyb: null,
  geographicallyRestricted: null,
  protocolScreens: null,
};

describe("stricterRestrictions", () => {
  it("takes the union of the country lists, sorted", () => {
    const newest = { ...planned, prohibited: ["FR", "US"], qualifiedOnly: ["CH"] };

    expect(stricterRestrictions(planned, newest)).toMatchObject({
      prohibited: ["CA", "FR", "US"],
      qualifiedOnly: ["CH", "GB"],
    });
  });

  it("keeps a country that the newest version drops", () => {
    const newest = { ...planned, prohibited: [] };

    expect(stricterRestrictions(planned, newest)).toMatchObject({ prohibited: ["CA", "US"] });
  });

  it("lets a restrictive answer win over a permissive or an unknown one", () => {
    const newest = {
      ...planned,
      requiresKyc: true,
      requiresKyb: false,
      geographicallyRestricted: false,
      protocolScreens: false,
    };

    expect(stricterRestrictions(planned, newest)).toMatchObject({
      requiresKyc: true,
      requiresKyb: null,
      geographicallyRestricted: true,
      protocolScreens: null,
    });
  });

  it("keeps an unknown answer over a permissive one", () => {
    const permissive = { ...nothingKnown, requiresKyc: false };

    expect(stricterRestrictions(permissive, nothingKnown)).toMatchObject({ requiresKyc: null });
    expect(stricterRestrictions(nothingKnown, permissive)).toMatchObject({ requiresKyc: null });
  });

  it("keeps the stated restrictions when the other version states nothing", () => {
    expect(stricterRestrictions("notStated", planned)).toEqual(planned);
    expect(stricterRestrictions(planned, "notStated")).toEqual(planned);
    expect(stricterRestrictions("notStated", "notStated")).toBe("notStated");
  });

  it("never turns a version that states nothing into no restrictions", () => {
    const combined = stricterRestrictions("notStated", nothingKnown);

    expect(combined).toEqual(nothingKnown);
    expect(combined).not.toBe("notStated");
  });

  it("keeps the later review day", () => {
    const newest = { ...planned, reviewedAt: "2026-12-11" };

    expect(stricterRestrictions(planned, newest)).toMatchObject({ reviewedAt: "2026-12-11" });
    expect(stricterRestrictions(newest, planned)).toMatchObject({ reviewedAt: "2026-12-11" });
  });
});
