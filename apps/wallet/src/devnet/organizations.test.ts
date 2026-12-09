// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";

import { moved, savedOrganizations, saveOrganizations } from "./organizations";

describe("organizations", () => {
  beforeEach(() => localStorage.clear());

  it("offers chewing.glass and bunker until the owner chooses", () => {
    expect(savedOrganizations("owner-a")).toEqual(["chewing.glass", "bunker"]);
  });

  it("keeps each owner's ranked choice apart", () => {
    saveOrganizations("owner-a", ["team.test", "chewing.glass"]);
    expect(savedOrganizations("owner-a")).toEqual(["team.test", "chewing.glass"]);
    expect(savedOrganizations("owner-b")).toEqual(["chewing.glass", "bunker"]);
  });

  it("adds bunker to a list kept before the choice was per owner", () => {
    localStorage.setItem("bunker:organizations", JSON.stringify(["chewing.glass"]));
    expect(savedOrganizations("owner-a")).toEqual(["chewing.glass", "bunker"]);
  });

  it("moves an organization one rank, and no further than the ends", () => {
    expect(moved(["a", "b", "c"], "c", -1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b", "c"], "a", -1)).toEqual(["a", "b", "c"]);
  });
});
