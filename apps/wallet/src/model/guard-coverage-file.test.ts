import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { measuredPrograms } from "@/model/guard-coverage";

const FILE = new URL("../../../../crates/core/guards/measured-programs.txt", import.meta.url);

/// The addresses that the guard crate names, `kind` and `idle` lines alike.
const guardPrograms = (): string[] =>
  readFileSync(FILE, "utf8")
    .split("\n")
    .flatMap((line) => (/^(kind|idle) \S+$/.test(line) ? [line.split(" ")[1] ?? ""] : []));

describe("the programs that the page counts as measured", () => {
  it("are the programs that the guard crate names, and the cluster's own programs", () => {
    const cluster = ["Vector", "Registry", "ScopeGuard"];

    expect([...measuredPrograms(cluster)].sort()).toEqual([...guardPrograms(), ...cluster].sort());
  });
});
