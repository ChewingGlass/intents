import { describe, expect, it } from "vitest";

import type { Catalog, CatalogAction } from "@/model/publisher-catalog";
import {
  INTERFACE_MAJOR_KIND,
  INTERFACE_NAME_KIND,
  PUBLISHER_KIND,
  registryValues,
} from "@/model/registry-values";

const action = (id: string, majors: number[]): CatalogAction => ({
  id,
  publisher: id.split("/")[0] ?? "",
  major: majors[0] ?? 0,
  majors,
  title: "Label … as …",
  family: "Labels",
  approveNewVersions: false,
  providers: [],
  definition: null,
});

describe("the values of a wait", () => {
  const catalog: Catalog = {
    publishers: [],
    defaults: null,
    actions: [action("solana.org/labels.add", [2, 1])],
  };
  const named = registryValues(catalog);

  it("names an interface by its title under its organization", () => {
    expect(named.get(INTERFACE_NAME_KIND)).toEqual([
      {
        name: "labels.add",
        label: "Label … as …",
        value: "labels.add",
        detail: "solana.org · Labels",
        requires: [{ kind: PUBLISHER_KIND, value: "solana.org" }],
      },
    ]);
  });

  it("offers each published major of the interface, the head's first", () => {
    const majors = named.get(INTERFACE_MAJOR_KIND) ?? [];

    expect(majors.map((major) => major.value)).toEqual(["2", "1"]);
    expect(majors[0]?.requires).toEqual([
      { kind: PUBLISHER_KIND, value: "solana.org" },
      { kind: INTERFACE_NAME_KIND, value: "labels.add" },
    ]);
  });
});
