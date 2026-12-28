import type { ListedImplementation, ListedInterface, Registry } from "@intents/client/service";
import { describe, expect, it } from "vitest";
import { treeState } from "@/registry-tree";

const index = (organization: string, name: string) => ({
  id: `${organization}/${name}`,
  organization,
  name,
  address: `${organization}/${name}`,
  head: "1.0.0",
  updateAuthority: "authority",
  versions: [],
  shown: "1.0.0",
  deprecation: null,
  paused: false,
});

const listedInterface = (organization: string, name: string): ListedInterface => ({
  ...index(organization, name),
  approveNewVersions: true,
  approveAuthority: "authority",
});

const implementation = (
  organization: string,
  name: string,
  approved: boolean
): ListedImplementation => ({
  ...index(organization, name),
  interface: "chewing.glass/token.transfer",
  approved,
  programName: name,
  restrictions: null,
});

const registry = (parts: Partial<Registry>): Registry => ({
  config: null,
  scopeDefaults: null,
  organizations: [
    { name: "chewing.glass", address: "a", authority: "a" },
    { name: "other.org", address: "b", authority: "b" },
  ],
  interfaces: [],
  implementations: [],
  circuits: [],
  ...parts,
});

describe("treeState", () => {
  it("says that an empty registry publishes nothing", () => {
    expect(treeState(registry({}), "", false)).toEqual({ kind: "empty" });
  });

  it("counts the unapproved implementations that the filter hides", () => {
    const hiddenOnly = registry({
      interfaces: [listedInterface("chewing.glass", "token.transfer")],
      implementations: [implementation("other.org", "token.transfer", false)],
    });

    expect(treeState(hiddenOnly, "other.org", false)).toEqual({ kind: "hidden", hidden: 1 });
    expect(treeState(hiddenOnly, "other.org", true).kind).toBe("tree");
  });

  it("quotes a search that matches nothing", () => {
    const listed = registry({ interfaces: [listedInterface("chewing.glass", "token.transfer")] });

    expect(treeState(listed, " swap ", false)).toEqual({ kind: "noMatch", query: "swap" });
    expect(treeState(listed, "transfer", false).kind).toBe("tree");
  });
});
