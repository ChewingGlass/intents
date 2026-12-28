// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";

import { moved, savedOrganizations, saveOrganizations } from "./organizations";

describe("organizations", () => {
  beforeEach(() => localStorage.clear());

  it("offers solana.org and chewing.glass until the owner chooses", () => {
    expect(savedOrganizations("owner-a")).toEqual(["solana.org", "chewing.glass"]);
  });

  it("keeps each owner's ranked choice apart", () => {
    saveOrganizations("owner-a", ["team.test", "solana.org", "chewing.glass"]);
    expect(savedOrganizations("owner-a")).toEqual(["team.test", "solana.org", "chewing.glass"]);
    expect(savedOrganizations("owner-b")).toEqual(["solana.org", "chewing.glass"]);
  });

  it("adds solana.org at the end of a list saved before the core actions moved", () => {
    saveOrganizations("owner-a", ["team.test", "chewing.glass"]);
    expect(savedOrganizations("owner-a")).toEqual(["team.test", "chewing.glass", "solana.org"]);
  });

  it("moves an organization one rank, and no further than the ends", () => {
    expect(moved(["a", "b", "c"], "c", -1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b", "c"], "a", -1)).toEqual(["a", "b", "c"]);
  });
});
